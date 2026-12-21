//! Exclusive desktop only. Exercise the real hotkey handler via command 504.
//! No keyboard injection or clipboard access. The matching helper and
//! shot-pattern.exe must be adjacent to the desktop-tests host.
use super::kit::*;
use ft_launcher_win::{
    app::{TEST_PIN_BUTTON, WM_TEST_SHOT},
    windows::Win32::{
        Foundation::{HWND, LPARAM, WPARAM},
        UI::{
            Input::KeyboardAndMouse::VK_ESCAPE,
            WindowsAndMessaging::{
                GetSystemMetrics, PostMessageW, SM_CXSCREEN, SM_CYSCREEN, SM_XVIRTUALSCREEN,
                SM_YVIRTUALSCREEN, WM_APP, WM_CLOSE, WM_KEYDOWN, WM_LBUTTONUP,
            },
        },
    },
};
use std::{
    io::{BufRead, BufReader},
    process::{Command, Stdio},
    thread::sleep,
    time::{Duration, Instant},
};

fn launch(fullscreen_dnd: bool) -> (Setup, Launcher) {
    let mut setup = Setup::new("shot-region");
    setup.recording_off = true;
    setup.settings.hotkey.virtual_key = 0x80;
    setup.history_hotkey.virtual_key = 0x81;
    // The fixture is a full-screen foreground window. Time delivery with
    // DND off, and exercise the default yield policy separately.
    if !fullscreen_dnd {
        std::fs::write(
            setup.data.join("preferences.json"),
            br#"{"v":1,"data":{"fullscreen_dnd":false}}"#,
        )
        .unwrap();
    }
    std::fs::write(setup.data.join("screenshot-enabled"), b"1").unwrap();
    std::fs::write(
        setup.data.join("screenshot.json"),
        br#"{"v":1,"data":{"capture_key":"Ctrl+Alt+Shift+F9"}}"#,
    )
    .unwrap();
    let app = setup.start_test_build();
    assert!(wait_until(WAIT, || app.command(WM_TEST_SHOT, 503) == 1));
    (setup, app)
}

fn pattern() -> ChildGuard {
    let mut guard = ChildGuard::spawn(
        Command::new(
            std::path::Path::new(env!("CARGO_BIN_EXE_finaltools"))
                .with_file_name("shot-pattern.exe"),
        )
        .arg("--fixture")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped()),
    );
    let reader = BufReader::new(guard.0.stdout.take().unwrap());
    let hwnd = HWND(
        reader
            .lines()
            .next()
            .unwrap()
            .unwrap()
            .parse::<usize>()
            .unwrap() as *mut _,
    );
    assert_eq!(pid_of(hwnd), guard.0.id());
    guard
}

fn capture(app: &Launcher) -> (HWND, f64) {
    let start = Instant::now();
    assert_eq!(app.command(WM_TEST_SHOT, 504), 1);
    let h = loop {
        let v = app.command(WM_TEST_SHOT, 11);
        if v != 0 {
            break HWND(v as *mut _);
        }
        assert!(start.elapsed() < WAIT, "no overlay");
        sleep(Duration::from_millis(2));
    };
    let elapsed = start.elapsed().as_secs_f64() * 1000.;
    assert_eq!(pid_of(h), app.command(WM_TEST_SHOT, 10) as u32);
    assert_eq!(class_of(h), "FinalTools.Screenshot.Region");
    assert!(is_shown(h));
    assert!(elapsed <= 500., "host capture {elapsed} ms");
    (h, elapsed)
}

fn cancel(app: &Launcher, h: HWND) {
    assert_eq!(pid_of(h), app.command(WM_TEST_SHOT, 10) as u32);
    unsafe { PostMessageW(Some(h), WM_KEYDOWN, WPARAM(VK_ESCAPE.0 as usize), LPARAM(0)) }.unwrap();
    assert!(wait_until(WAIT, || app.command(WM_TEST_SHOT, 11) == 0 && !is_shown(h)));
}

#[test]
#[ignore = "requires desktop lock and adjacent acceptance binaries"]
fn hosted_region() {
    let _one = serial();
    let (_setup, app) = launch(false);
    let _pattern = pattern();
    let mut samples = Vec::new();
    for _ in 0..20 {
        let (h, ms) = capture(&app);
        samples.push(ms);
        assert!(send_to(h, WM_APP + 40, 10) > 0);
        assert_eq!(send_to(h, WM_APP + 40, 9), 0);
        cancel(&app, h);
    }
    samples.sort_by(f64::total_cmp);
    println!(
        "host n=20 median={:.2} p95={:.2} max={:.2} ms",
        (samples[9] + samples[10]) / 2.,
        samples[18],
        samples[19]
    );
    app.quit_clean();
}

#[test]
#[ignore = "requires desktop lock and adjacent acceptance binaries"]
fn hosted_dnd() {
    let _one = serial();
    let (_setup, app) = launch(true);
    let pattern = pattern();
    let shot = |cmd| app.command(WM_TEST_SHOT, cmd);
    assert!(
        wait_until(WAIT, || shot(503) == 2),
        "full-screen hotkey yielded"
    );
    assert_eq!(shot(504), 0);
    assert_eq!(shot(10), 0);
    assert_eq!(shot(11), 0);
    drop(pattern);
    assert!(wait_until(WAIT, || shot(503) == 1), "hotkey restored");
    app.quit_clean();
}

// Use 01's synthetic export action while the real pin adapter awaits P4.
fn add_test_pin(app: &Launcher, count: isize) {
    let shot = |cmd| app.command(WM_TEST_SHOT, cmd);
    assert_eq!(shot(1), 1);
    assert!(wait_until(WAIT, || shot(11) != 0));
    let h = HWND(shot(11) as *mut _);
    assert_eq!(pid_of(h), shot(10) as u32);
    assert_eq!(class_of(h), "FinalTools.Screenshot.Overlay");
    let (l, t, r, b) = TEST_PIN_BUTTON;
    unsafe {
        let x =
            GetSystemMetrics(SM_CXSCREEN) / 2 - GetSystemMetrics(SM_XVIRTUALSCREEN) + l.midpoint(r);
        let y =
            GetSystemMetrics(SM_CYSCREEN) / 2 - GetSystemMetrics(SM_YVIRTUALSCREEN) + t.midpoint(b);
        let point = LPARAM(((y as isize) << 16) | x as isize);
        PostMessageW(Some(h), WM_LBUTTONUP, WPARAM(0), point).unwrap();
    }
    assert!(wait_until(WAIT, || shot(11) == 0 && shot(12) == count));
}

#[test]
#[ignore = "sample private working set at the printed checkpoints under desktop lock"]
fn hosted_memory() {
    let _one = serial();
    let (_setup, app) = launch(false);
    let shot = |cmd| app.command(WM_TEST_SHOT, cmd);
    assert_eq!(shot(8), 1);
    assert!(wait_until(WAIT, || shot(503) == 0 && shot(10) == 0));
    sleep(Duration::from_secs(5));
    println!("sample disabled host={} helper=0", app.pid());
    sleep(Duration::from_secs(3));
    assert_eq!(shot(9), 1);
    assert!(wait_until(WAIT, || shot(503) == 1));
    let _pattern = pattern();
    for i in 0..5 {
        let (h, _) = capture(&app);
        if i == 4 {
            println!("sample open host={} helper={}", app.pid(), shot(10));
            sleep(Duration::from_secs(3));
        }
        cancel(&app, h);
        add_test_pin(&app, i + 1);
    }
    let pins = windows_of_process("FinalTools.Screenshot.Pin", shot(10) as u32);
    assert_eq!(pins.len(), 5);
    for h in pins {
        assert_eq!(pid_of(h), shot(10) as u32);
        unsafe { PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0)) }.unwrap();
    }
    assert!(wait_until(WAIT, || shot(12) == 0));
    sleep(Duration::from_secs(5));
    println!("sample after5 host={} helper={}", app.pid(), shot(10));
    sleep(Duration::from_secs(55));
    assert_eq!(shot(10), 0);
    println!("sample after60 host={} helper=0", app.pid());
    sleep(Duration::from_secs(3));
    let (h, ms) = capture(&app);
    println!("host cold after idle {ms:.2} ms");
    cancel(&app, h);
    app.quit_clean();
}
