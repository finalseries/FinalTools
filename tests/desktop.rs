//! Desktop tests that drive the real binary without working a window of ours by hand: a second start that cannot
//! hand over, the hotkey registered before the window can be found, a taken hotkey, the segment heap, a command
//! hotkey with the input window hidden (`command_hotkeys`), a hand edit of `preferences.json` while running
//! (`preferences`), K-427's refused backups through the test command (`backup`), two checks of the notice capture
//! with no window (`notice`), and the brand icon (`desktop/brand.rs`). The update (`desktop/update.rs`) is the one
//! exception: it summons the GPUI input window by its hotkey, types the pinyin of 设置 and presses Enter, then drives
//! the management centre through its test commands. The tests that typed into, clicked and read the old Win32
//! input, settings and clipboard history windows, the small tools and the tray went with those windows: all three
//! are drawn by `ft-ui` now (GPUI), and no further keyboard-and-mouse automation of the new windows has been built.
//! The suite runs with `cargo test --features desktop-tests --test desktop -- --test-threads=1`. Each test uses a
//! temporary data folder, injected source folders, the hotkey Ctrl+Alt+Shift+F9 and an editor probe, and puts the
//! foreground window and the pointer back. Input goes only to windows of processes the test started; see the kit.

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

/// 04-preferences, the settings files: what needs no window of ours shown.
mod preferences {
    use super::*;
    use ft_prefs_core::groups::{decode, Group, Value};

    const DARK: &str = r#"{"v":1,"data":{"theme":"dark"}}"#;

    fn name(g: Group) -> &'static str {
        match g {
            Group::Launcher => "launcher",
            Group::Clipboard => "clipboard",
            Group::Actions => "actions",
            Group::Preferences => "preferences",
        }
    }

    /// What group `g` runs, from its `settings` line.
    fn runs(s: &kit::State, g: Group) -> Value {
        let line = s.settings.get(name(g)).unwrap_or_else(|| panic!("no settings line for {}", name(g)));
        decode(g, line).unwrap_or_else(|e| panic!("the {} line does not decode: {e:?}", name(g)))
    }

    fn write(setup: &Setup, file: &str, text: &str) {
        std::fs::write(setup.data.join(file), text).unwrap();
    }

    /// A hand edit of `preferences.json` applies while the launcher runs; a broken edit is named in the log and the
    /// last good value stays.
    #[test]
    fn preferences_json_applies_while_running() {
        let _one = serial();
        let setup = Setup::new("prefs-live");
        let l = setup.start();
        assert_eq!(runs(&l.state(), Group::Preferences), Value::default_for(Group::Preferences));
        write(&setup, "preferences.json", DARK);
        let dark = decode(Group::Preferences, DARK).unwrap();
        l.wait("the hand edit applies", |s| s.settings.get("preferences").and_then(|t| decode(Group::Preferences, t).ok()) == Some(dark.clone()));
        write(&setup, "preferences.json", "{ broken");
        assert!(
            wait_until(WAIT, || l.log_text().contains("preferences file changed but could not be used")),
            "the log names the broken edit"
        );
        assert_eq!(runs(&l.state(), Group::Preferences), dark, "the last good value stays");
        l.quit();
    }
}

/// The checks the capture of the notice window used, with no window: whether a capture holds more than its frame,
/// and where the covering check looks.
mod notice {
    use ft_launcher_win::windows::Win32::Foundation::{POINT, RECT};

    /// Points of a window's rectangle, in screen coordinates: three across, on its top edge, a quarter down, its
    /// middle and its bottom row.
    fn probe_points(r: RECT) -> Vec<POINT> {
        let xs = [r.left, (r.left + r.right) / 2, r.right - 1];
        let ys = [r.top, r.top + (r.bottom - r.top) / 4, (r.top + r.bottom) / 2, r.bottom - 1];
        ys.iter().flat_map(|&y| xs.iter().map(move |&x| POINT { x, y })).collect()
    }

    /// Whether the area `inner` of a capture `width` pixels wide, 32 bits a pixel, holds more than one colour.
    fn painted(pixels: &[u8], width: i32, inner: RECT) -> bool {
        let at = |x: i32, y: i32| {
            let i = ((y * width + x) * 4) as usize;
            &pixels[i..i + 3]
        };
        let first = at(inner.left, inner.top);
        (inner.top..inner.bottom).any(|y| (inner.left..inner.right).any(|x| at(x, y) != first))
    }

    /// Codex 5, with no window: a blank notice inside a frame of another colour is not painted; one text pixel is.
    #[test]
    fn the_painted_check_needs_more_than_the_frame() {
        let (w, h) = (40, 20);
        let mut pixels = Vec::new();
        for y in 0..h {
            for x in 0..w {
                let frame = x == 0 || y == 0 || x == w - 1 || y == h - 1;
                pixels.extend_from_slice(if frame { &[0, 0, 0, 0] } else { &[255, 255, 255, 0] });
            }
        }
        let inner = RECT { left: 3, top: 3, right: w - 3, bottom: h - 3 };
        assert!(!painted(&pixels, w, inner), "a blank client area inside a frame");
        assert!(painted(&pixels, w, RECT { left: 0, top: 0, right: w, bottom: h }), "the old check, over the frame, passed it");
        let i = ((10 * w + 10) * 4) as usize;
        pixels[i..i + 3].copy_from_slice(&[0, 0, 0]);
        assert!(painted(&pixels, w, inner), "one text pixel");
    }

    /// With no window: the points the covering check looks at lie inside the rectangle, and its top edge is among them.
    #[test]
    fn the_covering_check_looks_at_the_top_edge() {
        let r = RECT { left: 100, top: 50, right: 820, bottom: 632 };
        let points = probe_points(r);
        assert_eq!(points.len(), 12);
        assert!(points.iter().all(|p| p.x >= r.left && p.x < r.right && p.y >= r.top && p.y < r.bottom), "inside: {points:?}");
        assert_eq!(points.iter().filter(|p| p.y == r.top).count(), 3, "three on the top edge: {points:?}");
        assert!(points.iter().any(|p| p.y == r.bottom - 1), "the bottom row: {points:?}");
    }
}

/// 04-preferences' PR 10: the backup through the test command `WM_TEST_BACKUP` (the plan's section 9: the backup's
/// path comes from a file in the data folder, and the confirm step answers at once). No window of ours is shown.
mod backup {
    use super::*;
    use ft_launcher_core::catalog::EntryKey;
    use ft_launcher_core::persist::{encode_user_data, USER_DATA_FILE};
    use ft_launcher_core::user::UserData;
    use ft_launcher_win::app::WM_TEST_BACKUP;
    use ft_prefs_core::groups::{decode, Group, Value};
    use ft_prefs_core::startup::{encode_fake, RawEntry};

    const ACTIONS: &str = r#"{"v":1,"data":{"bring_in_seconds":0,"disabled":["lock"],"engines":[{"name":"Example","template":"https://example.com/s?q={q}","enabled":true}]}}"#;
    const FAKE: &str = "startup-entry.json";

    fn name(g: Group) -> &'static str {
        match g {
            Group::Launcher => "launcher",
            Group::Clipboard => "clipboard",
            Group::Actions => "actions",
            Group::Preferences => "preferences",
        }
    }

    fn runs(s: &kit::State, g: Group) -> Value {
        let line = s.settings.get(name(g)).unwrap_or_else(|| panic!("no settings line for {}", name(g)));
        decode(g, line).unwrap_or_else(|e| panic!("the {} line does not decode: {e:?}", name(g)))
    }

    /// Runs `WM_TEST_BACKUP` with `wp`; the answer and the result line (`ok`, `refused` or `cancelled`, then the
    /// notice). The question the confirm step was asked is left out.
    fn backup(l: &Launcher, setup: &Setup, wp: usize) -> (isize, String) {
        let _ = std::fs::remove_file(setup.data.join("backup-result.txt"));
        let code = l.command(WM_TEST_BACKUP, wp);
        let line = std::fs::read_to_string(setup.data.join("backup-result.txt")).unwrap_or_default();
        let mut parts = line.splitn(3, '\t');
        (code, format!("{}\t{}", parts.next().unwrap_or_default(), parts.next().unwrap_or_default()))
    }

    fn use_path(setup: &Setup, path: &std::path::Path) {
        std::fs::write(setup.data.join("backup-path.txt"), path.to_string_lossy().as_bytes()).unwrap();
    }

    /// The settings files and the user data, byte for byte.
    fn snapshot(setup: &Setup) -> Vec<(String, Option<Vec<u8>>)> {
        Group::ALL.iter().map(|g| g.file()).chain([USER_DATA_FILE, FAKE]).map(|f| (f.to_string(), std::fs::read(setup.data.join(f)).ok())).collect()
    }

    fn user_data() -> UserData {
        let mut u = UserData::default();
        u.add_user_item(r"C:\FT-Test\Tool.exe", false);
        let key = EntryKey::for_user_item(r"C:\FT-Test\Tool.exe");
        u.set_aliases(&key, vec!["zb".to_string()]);
        u.pin(&key);
        u.record_open(Some("secret-示例"), &key);
        u
    }

    /// A launcher on settings away from their defaults in every group, user data and a startup entry.
    fn started(name: &str) -> (Setup, Launcher) {
        let mut setup = Setup::new(name);
        setup.settings.pinned_limit = 7;
        setup.write_settings();
        std::fs::write(setup.data.join("preferences.json"), r#"{"v":1,"data":{"theme":"dark","no_summon":["Game.exe"],"command_hotkeys":[{"hotkey":{"ctrl":true,"alt":true,"shift":true,"win":false,"virtual_key":127},"target":"action|lock"}]}}"#).unwrap();
        std::fs::write(setup.data.join("actions.json"), ACTIONS).unwrap();
        std::fs::write(setup.data.join(USER_DATA_FILE), encode_user_data(&user_data())).unwrap();
        std::fs::write(setup.data.join(FAKE), encode_fake(&RawEntry { command: Some(r#""C:\FT\finaltools.exe" --autostart"#.to_string()), approved: None })).unwrap();
        let l = setup.start_as_written();
        (setup, l)
    }

    /// K-427: a backup cut short, and one whose engine has no {q}: nothing changes, with the reason; the second names
    /// the engine.
    #[test]
    fn k427_a_cut_backup_and_a_bad_engine_change_nothing() {
        let _one = serial();
        let (setup, l) = started("k427");
        let out = setup.root.0.join("whole.json");
        use_path(&setup, &out);
        assert_eq!(backup(&l, &setup, 1).0, 1, "export");
        let whole = std::fs::read_to_string(&out).unwrap();
        let before = snapshot(&setup);
        let state_before: Vec<Value> = Group::ALL.iter().map(|g| runs(&l.state(), *g)).collect();
        let cut = setup.root.0.join("cut.json");
        std::fs::write(&cut, &whole.as_bytes()[..whole.len() / 2]).unwrap();
        use_path(&setup, &cut);
        let (code, result) = backup(&l, &setup, 2);
        assert_eq!((code, result.as_str()), (2, "refused\t无法导入：文件内容不完整或不是 JSON 文本。什么都没有改变。"));
        assert_eq!(whole.matches("https://example.com/s?q={q}").count(), 1);
        let bad = setup.root.0.join("bad.json");
        std::fs::write(&bad, whole.replace("https://example.com/s?q={q}", "https://example.com/")).unwrap();
        use_path(&setup, &bad);
        let (code, result) = backup(&l, &setup, 2);
        assert_eq!((code, result.as_str()), (2, "refused\t无法导入：第 1 个搜索引擎「Example」的地址模板不含 {q}。什么都没有改变。"));
        assert_eq!(snapshot(&setup), before, "K-427: no file changed");
        let state_after: Vec<Value> = Group::ALL.iter().map(|g| runs(&l.state(), *g)).collect();
        assert_eq!(state_after, state_before, "K-427: nothing in effect changed");
        l.quit();
    }
}
