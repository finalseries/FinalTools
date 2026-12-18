//! Desktop tests that drive the real binary and need no window of ours shown: a second start that cannot hand
//! over, the hotkey registered before the window can be found, a taken hotkey, the segment heap, a command hotkey
//! with the input window hidden (`command_hotkeys`), the brand icon (`desktop/brand.rs`) and the update
//! (`desktop/update.rs`). The tests of the old Win32 input, settings and clipboard history windows, and of the small
//! tools, the tray and the backup through the old input window, went with those windows: all three are drawn by
//! `ft-ui` now (GPUI), and no keyboard-and-mouse automation of the new windows has been built. The suite runs with
//! `cargo test --features desktop-tests --test desktop -- --test-threads=1`. Each test uses a temporary data folder,
//! injected source folders, the hotkey Ctrl+Alt+Shift+F9 and an editor probe, and puts the foreground window and
//! the pointer back. Input goes only to windows of processes the test started; see the kit.

#[path = "desktop/kit.rs"]
mod kit;
/// The brand icon in `desktop/brand.rs` and the update in `desktop/update.rs` (an inline module of the crate root,
/// so no path attribute).
mod desktop {
    pub mod brand;
    pub mod update;
}

use std::time::{Duration, Instant};

use ft_launcher_win::windows::core::HSTRING;
use ft_launcher_win::windows::Win32::Foundation::CloseHandle;
use ft_launcher_win::windows::Win32::System::Threading::CreateMutexW;
use ft_launcher_win::windows::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, UnregisterHotKey, MOD_ALT, MOD_CONTROL, MOD_SHIFT};
use kit::*;

/// A second start that cannot hand over says why and exits with a failure code.
#[test]
fn a_second_start_that_cannot_hand_over_fails_visibly() {
    let _one = serial();
    let _desk = Desk::new();
    let setup = Setup::new("handover");
    // The single-instance mutex held with no launcher window behind it.
    let name = HSTRING::from(ft_launcher_win::instance::mutex_name(&setup.data));
    // SAFETY: a named mutex of this test, closed below.
    let held = unsafe { CreateMutexW(None, false, &name) }.unwrap();
    let mut second = ChildGuard::spawn(std::process::Command::new(env!("CARGO_BIN_EXE_finaltools")).arg("--data-dir").arg(&setup.data).arg("--no-packaged"));
    let pid = second.0.id();
    let mut boxes = Vec::new();
    let shown = wait_until(Duration::from_secs(20), || {
        boxes = windows_of_process("#32770", pid).into_iter().filter(|h| is_shown(*h)).collect();
        !boxes.is_empty()
    });
    assert!(shown, "a visible reason");
    assert_eq!(title_of(boxes[0]), "FinalTools");
    assert_eq!(second.wait_for(Duration::from_millis(300)), None, "it waits for the reason to be read");
    close(boxes[0]);
    let code = second.wait_for(Duration::from_secs(5));
    // SAFETY: closing the mutex opened above.
    unsafe {
        let _ = CloseHandle(held);
    }
    assert_eq!(code, Some(4), "a failure exit code");
}

/// A launcher that another process can find can be summoned: when its window first appears under its name,
/// its hotkey is already registered (this test cannot register the same hotkey). Five starts.
#[test]
fn the_window_is_found_only_once_its_hotkey_is_registered() {
    let _one = serial();
    let _desk = Desk::new();
    for i in 0..5 {
        let setup = Setup::new(&format!("named{i}"));
        setup.write_settings();
        let child = ChildGuard::spawn(&mut setup.command());
        let title = ft_launcher_win::instance::window_title(&setup.data);
        let end = Instant::now() + WAIT;
        let mut found = None;
        while Instant::now() < end {
            if let Some(h) = find(ft_launcher_win::instance::CLASS, &title) {
                found = Some(h);
                break;
            }
        }
        let h = found.expect("the launcher window");
        // SAFETY: a thread hotkey of this test process, released at once if it was granted.
        let free = unsafe { RegisterHotKey(None, 0x3F01, MOD_CONTROL | MOD_ALT | MOD_SHIFT, 0x78) }.is_ok();
        if free {
            // SAFETY: releasing the hotkey taken above.
            unsafe {
                let _ = UnregisterHotKey(None, 0x3F01);
            }
        }
        assert!(!free, "start {i}: the window could be found before its hotkey was registered");
        close(h);
        let mut child = child;
        child.wait_for(Duration::from_secs(5));
    }
}

/// S-09: the hotkey is taken; the launcher starts and says so.
#[test]
fn s09_a_taken_hotkey_is_reported() {
    let _one = serial();
    let _desk = Desk::new();
    // SAFETY: a thread hotkey of this test process, released below.
    let taken = unsafe { RegisterHotKey(None, 0x3F00, MOD_CONTROL | MOD_ALT | MOD_SHIFT, 0x78) }.is_ok();
    assert!(taken, "the test could take the hotkey first");
    let setup = Setup::new("s09");
    let mut l = setup.start();
    let s = l.wait("S-09 notice", |s| s.notice.is_some());
    assert!(s.notice.unwrap().contains("Ctrl+Alt+Shift+F9"));
    assert!(wait_until(WAIT, || l.notice_shown()), "S-09: the notice is on screen");
    assert!(l.alive(), "S-09: the launcher keeps running");
    // SAFETY: releasing the hotkey taken above.
    unsafe {
        let _ = UnregisterHotKey(None, 0x3F00);
    }
}

/// PERF-07: the launcher executable carries a manifest asking for the segment heap, which gives freed memory
/// back to the system (without it the default heap kept up to 15 MB of freed memory committed after use).
#[test]
fn the_launcher_asks_for_the_segment_heap() {
    use ft_launcher_win::windows::core::{HSTRING, PCWSTR};
    use ft_launcher_win::windows::Win32::Foundation::FreeLibrary;
    use ft_launcher_win::windows::Win32::System::LibraryLoader::{
        FindResourceW, LoadLibraryExW, LoadResource, LockResource, SizeofResource, LOAD_LIBRARY_AS_DATAFILE, LOAD_LIBRARY_AS_IMAGE_RESOURCE,
    };
    let exe = env!("CARGO_BIN_EXE_finaltools");
    // SAFETY: the executable is mapped as resources only; the resource bytes are read while it stays loaded.
    let text = unsafe {
        let module = LoadLibraryExW(&HSTRING::from(exe), None, LOAD_LIBRARY_AS_DATAFILE | LOAD_LIBRARY_AS_IMAGE_RESOURCE).expect("the executable maps");
        // The application manifest: resource type 24, id 1.
        let res = FindResourceW(Some(module), PCWSTR(std::ptr::without_provenance(1)), PCWSTR(24 as *const u16));
        assert!(!res.is_invalid(), "the executable has no application manifest");
        let data = LoadResource(Some(module), res).expect("the manifest loads");
        let bytes = std::slice::from_raw_parts(LockResource(data) as *const u8, SizeofResource(Some(module), res) as usize);
        let text = String::from_utf8_lossy(bytes).into_owned();
        let _ = FreeLibrary(module);
        text
    };
    assert!(text.contains(">SegmentHeap</heapType>"), "the manifest does not ask for the segment heap: {text}");
}

/// 04-preferences, command hotkeys: what needs no settings window and no summon.
mod command_hotkeys {
    use super::*;
    use ft_launcher_win::app::WM_TEST_SETTINGS;
    use ft_launcher_win::windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY;
    use ft_prefs_core::groups::Group;
    use std::collections::BTreeMap;

    /// `TestCommand::Query`: the launcher writes its state.
    const QUERY: usize = 5;
    const F18: u16 = 0x81;
    const LOCK: &str = "action|lock";

    /// One complete state file (it ends with the `catalog` line), each line by its key.
    fn raw(setup: &Setup) -> Option<BTreeMap<String, String>> {
        let text = std::fs::read_to_string(setup.state_file()).ok()?;
        if !text.lines().any(|l| l.starts_with("catalog\t")) {
            return None;
        }
        Some(text.lines().filter_map(|l| l.split_once('\t')).map(|(k, v)| (k.to_string(), v.to_string())).collect())
    }

    /// Asks the launcher to write its state until one complete state passes `pred`; panics with the last seen.
    fn state(l: &Launcher, setup: &Setup, what: &str, pred: impl Fn(&BTreeMap<String, String>) -> bool) -> BTreeMap<String, String> {
        let mut last = None;
        let ok = wait_until(WAIT, || {
            assert_eq!(l.command(WM_TEST_SETTINGS, QUERY), 1, "the launcher answered the query");
            last = raw(setup);
            last.as_ref().is_some_and(&pred)
        });
        assert!(ok, "{what}: not reached; last state {last:?}\n{}", desk_report());
        last.unwrap()
    }

    /// The value of `key`; a missing line fails, so an empty value and an absent line are told apart.
    fn need<'a>(m: &'a BTreeMap<String, String>, key: &str) -> &'a str {
        m.get(key).map(String::as_str).unwrap_or_else(|| panic!("no {key} line in the state: {m:?}"))
    }

    fn count(m: &BTreeMap<String, String>, key: &str) -> u64 {
        need(m, key).parse().unwrap_or_else(|_| panic!("a count on the {key} line: {m:?}"))
    }

    /// `preferences.json` with one command row: Ctrl+Alt+Shift+`vk` runs `target`.
    fn one_command(setup: &Setup, vk: u16, target: &str) {
        let hotkey = format!(r#"{{"ctrl":true,"alt":true,"shift":true,"win":false,"virtual_key":{vk}}}"#);
        let data = format!(r#"{{"command_hotkeys":[{{"hotkey":{hotkey},"target":"{target}"}}]}}"#);
        std::fs::write(setup.data.join(Group::Preferences.file()), format!(r#"{{"v":1,"data":{data}}}"#)).unwrap();
    }

    /// The one command row's status starts with `status` and its target is `target_state`.
    fn command_is(m: &BTreeMap<String, String>, status: &str, target_state: &str) -> bool {
        m.get("command").is_some_and(|v| {
            let f: Vec<&str> = v.split('\t').collect();
            f.len() == 5 && f[3].starts_with(status) && f[4] == target_state
        })
    }

    /// K-409: the command hotkey for 锁屏 pressed with the input window hidden: the session is locked (the
    /// recorder logs `lock`), and the input window is never shown.
    #[test]
    fn k409_a_command_hotkey_locks_with_the_input_window_hidden() {
        let _one = serial();
        let _desk = Desk::new();
        let setup = Setup::new("pr8-k409");
        one_command(&setup, F18, LOCK);
        let l = setup.start_test_build();
        let before = state(&l, &setup, "the row registered", |m| command_is(m, "registered", "ready") && m.contains_key("shows"));
        front_editor_if_needed();
        hotkey_with(VIRTUAL_KEY(F18));
        let s = l.wait("K-409: locked", |s| !s.ran.is_empty());
        assert_eq!(s.ran, ["lock"]);
        let after = state(&l, &setup, "the counts after the lock", |m| m.contains_key("shows"));
        assert_eq!(count(&after, "shows"), count(&before, "shows"), "K-409: the input window was never shown");
        assert!(!l.shown(), "K-409: the input window stays hidden");
        assert_eq!(need(&after, "confirm_only"), "0");
        l.quit();
    }
}
