//! End-to-end checks against the release helper, without test-only messages.
use super::*;
use ft_screenshot::pin::BORDER_PX;

fn pin(host: &Host) -> HWND {
    own_window(host, w!("FinalTools.Screenshot.PinWindow"))
}

fn check_pin(h: HWND, [x, y]: [i32; 2], topmost: bool) {
    let mut r = RECT::default();
    unsafe {
        assert!(IsWindowVisible(h).as_bool());
        GetWindowRect(h, &mut r).unwrap();
        let style = GetWindowLongW(h, GWL_EXSTYLE) as u32;
        assert_eq!(style & WS_EX_TOPMOST.0 != 0, topmost);
    }
    assert_eq!(
        [
            r.left + BORDER_PX,
            r.top + BORDER_PX,
            r.right - BORDER_PX,
            r.bottom - BORDER_PX
        ],
        [x + 300, y + 100, x + 500, y + 250]
    );
}

fn pattern_color(x: i32, y: i32) -> u32 {
    let u = x.abs_diff(unsafe { GetSystemMetrics(SM_XVIRTUALSCREEN) });
    let v = y.abs_diff(unsafe { GetSystemMetrics(SM_YVIRTUALSCREEN) });
    u32::from_le_bytes([u as u8, v as u8, ((u >> 8) & 15 | (v >> 4) & 240) as u8, 0])
}

// Read only a known point belonging to the synthetic pin or overlay.
// https://learn.microsoft.com/windows/win32/api/wingdi/nf-wingdi-getpixel
fn sample(h: HWND, point: POINT) -> u32 {
    unsafe {
        assert_eq!(WindowFromPoint(point), h);
        let dc = GetDC(None);
        assert!(!dc.is_invalid());
        let value = GetPixel(dc, point.x, point.y).0;
        ReleaseDC(None, dc);
        assert!(value != u32::MAX);
        value
    }
}

// The pattern is itself topmost. Put the helper's pin above it for sampling.
// Check ownership and visibility at every point before reading the desktop.
fn check_pattern(host: &Host, h: HWND, [x, y]: [i32; 2]) {
    check_owner(h, host.child.id());
    unsafe {
        SetWindowPos(
            h,
            Some(HWND_TOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOACTIVATE | SWP_NOSIZE | SWP_NOMOVE,
        )
        .unwrap();
        DwmFlush().unwrap();
    }
    for (dx, dy) in [(300, 100), (499, 100), (400, 175), (300, 249), (499, 249)] {
        let p = POINT {
            x: x + dx,
            y: y + dy,
        };
        assert!(
            sample(h, p) == pattern_color(p.x, p.y),
            "pin content did not match the source"
        );
    }
}

fn select(h: HWND, action: Selection) -> Instant {
    mouse(h, WM_LBUTTONDOWN, 300, 100);
    let (x, y) = if action == Selection::Toolbar {
        mouse(h, WM_LBUTTONUP, 500, 250);
        let dpi = unsafe { GetDpiForWindow(h) } as i32;
        let px = |n: i32| (n * dpi + 48) / 96;
        let x = (500 - px(248)).max(0) + px(155);
        let y = 250 + px(25);
        mouse(h, WM_LBUTTONDOWN, x, y);
        (x, y)
    } else {
        (500, 250)
    };
    let start = Instant::now();
    mouse(h, WM_LBUTTONUP, x, y);
    start
}

fn timings(host: &mut Host, pattern: &Fixture, action: Selection, label: &str) {
    let mut times = Vec::new();
    for i in 0..20 {
        let topmost = i % 2 == 0;
        let h = capture_with(host, action, false, topmost);
        let pos = origin(h);
        let start = select(h, action);
        state(host, 1, 0, 0);
        let p = pin(host);
        unsafe {
            DwmFlush().unwrap();
            assert!(!IsWindow(Some(h)).as_bool());
            assert_eq!(GetForegroundWindow(), pattern.1);
        }
        check_pin(p, pos, topmost);
        times.push(ms(start));
        if i == 0 {
            check_pattern(host, p, pos);
        }
        check_owner(p, host.child.id());
        send(p, WM_CLOSE, 0, 0);
        state(host, 0, 0, 0);
        assert!(!unsafe { IsWindow(Some(p)) }.as_bool());
    }
    stats(label, times, 500.);
}

pub(super) fn verify(host: &mut Host, pattern: &Fixture) {
    timings(host, pattern, Selection::Toolbar, "toolbar pin");
    timings(host, pattern, Selection::Pin, "automatic pin");
    let h = capture(host, Selection::Pin, false);
    let pos = origin(h);
    select(h, Selection::Pin);
    state(host, 1, 0, 0);
    let first = pin(host);
    let edge = POINT {
        x: pos[0] + 299,
        y: pos[1] + 175,
    };
    for hide in [false, true] {
        check_pattern(host, first, pos);
        let border = sample(first, edge);
        let h = capture(host, Selection::Toolbar, hide);
        assert_eq!(unsafe { IsWindowVisible(first) }.as_bool(), !hide);
        // The inside of the selection shows unshaded frozen pixels. The
        // border distinguishes the pin from its identical background.
        mouse(h, WM_LBUTTONDOWN, 200, 50);
        mouse(h, WM_LBUTTONUP, 550, 300);
        let background = pattern_color(edge.x, edge.y);
        assert!(border != background);
        let expected = if hide { background } else { border };
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            unsafe { DwmFlush().unwrap() };
            if sample(h, edge) == expected {
                break;
            }
            assert!(Instant::now() < deadline, "frozen pin visibility mismatch");
        }
        host.run(Action::TogglePins);
        host.run(Action::ClosePins);
        // The heartbeat thread must have queued both actions before Esc.
        host.send(ToHelper::Ping {});
        assert_eq!(host.next(), FromHelper::Pong {});
        send(h, WM_KEYDOWN, VK_ESCAPE.0 as usize, 0);
        state(host, 1, 0, 0);
        check_pin(first, pos, true);
    }
    host.run(Action::TogglePins);
    state(host, 1, 1, 0);
    let h = capture_with(host, Selection::Pin, true, false);
    select(h, Selection::Pin);
    state(host, 2, 1, 0);
    assert!(!unsafe { IsWindowVisible(first) }.as_bool());
    host.run(Action::TogglePins);
    state(host, 2, 2, 0);
    host.run(Action::TogglePins);
    state(host, 2, 0, 0);
    check_pin(first, pos, true);
    let h = capture(host, Selection::Toolbar, true);
    assert!(!unsafe { IsWindowVisible(first) }.as_bool());
    select(h, Selection::Toolbar);
    state(host, 3, 0, 0);
    check_pin(first, pos, true);
    let newest = pin(host);
    assert_ne!(newest, first, "restoring older pins covered the new pin");
    check_pin(newest, pos, true);
    assert_eq!(unsafe { GetForegroundWindow() }, pattern.1);
    host.run(Action::ClosePins);
    assert_eq!(
        host.next(),
        FromHelper::State(State {
            pins: 3,
            dialog: true,
            ..State::default()
        })
    );
    let confirm = own_window(host, w!("FinalTools.Screenshot.PinConfirm"));
    send(confirm, WM_COMMAND, 101, 0);
    state(host, 0, 0, 0);
    assert!(!unsafe { IsWindow(Some(first)) }.as_bool());
    assert_eq!(unsafe { GetForegroundWindow() }, pattern.1);
}
