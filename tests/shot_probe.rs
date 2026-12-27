//! One-off SC-REQ-118 desktop probe. Requires a matching shot-measure acceptance build.
#![cfg(feature = "desktop-tests")]

#[allow(dead_code)]
mod desktop {
    pub mod kit;
    pub mod region;
}

use desktop::kit::*;
use ft_launcher_win::windows::Win32::{
    Foundation::{HWND, LPARAM, WPARAM},
    UI::WindowsAndMessaging::{PostMessageW, WM_APP},
};
use std::{
    io::{BufRead, BufReader},
    process::{Command, Stdio},
    time::Duration,
};

#[test]
#[ignore = "requires exclusive idle desktop and FT_SHOT_MEASURE"]
fn launcher_above_hung_overlay() {
    let _one = serial();
    let desk = Desk::new();
    let mut setup = Setup::new("shot-probe");
    setup.recording_off = true;
    let launcher = setup.start_test_build();
    desk.focus_editor();
    let mut driver = ChildGuard::spawn(
        Command::new(std::env::var_os("FT_SHOT_MEASURE").unwrap())
            .arg("probe")
            .stdout(Stdio::piped()),
    );
    let mut line = String::new();
    BufReader::new(driver.0.stdout.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    let (child, handle) = line
        .trim()
        .strip_prefix("overlay pid=")
        .unwrap()
        .split_once(" hwnd=")
        .unwrap();
    let pid = child.parse().unwrap();
    let overlay = HWND(handle.parse::<usize>().unwrap() as *mut _);
    assert_eq!(pid_of(overlay), pid);
    assert_eq!(class_of(overlay), "FinalTools.Screenshot.Overlay");
    allow_process(pid);
    if foreground() == desk.editor {
        // The editor probe may grant the test overlay foreground when the driver cannot.
        unsafe {
            PostMessageW(
                Some(desk.editor),
                WM_APP + 1,
                WPARAM(overlay.0 as usize),
                LPARAM(0),
            )
            .unwrap();
        }
    }
    assert!(wait_until(Duration::from_secs(1), || foreground() == overlay));
    hotkey();
    let shown = wait_until(Duration::from_secs(2), || {
        pid_of(foreground()) == launcher.pid()
    });
    if shown {
        type_text("shotprobe");
    }
    let typed = shown
        && wait_until(Duration::from_secs(1), || {
            launcher.try_state().is_some_and(|s| s.text == "shotprobe")
        });
    println!(
        "probe overlay={pid} launcher={} foreground={shown} input={typed}",
        launcher.pid()
    );
    // The external desktop runner can record the synthetic overlay and launcher here.
    std::thread::sleep(Duration::from_secs(2));
    assert_eq!(driver.wait_for(Duration::from_secs(12)), Some(0));
    assert!(shown && typed);
}
