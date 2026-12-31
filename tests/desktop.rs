//! Desktop tests that drive the real binary without working a window of ours by hand: a second start that cannot
//! hand over, the hotkey registered before the window can be found, a taken hotkey, the segment heap, a command
//! hotkey with the input window hidden (`command_hotkeys`), 04's K-412 and K-416 over programs the test starts
//! itself and K-435 to K-439, the tap of the Win key (`quiet`), a hand edit of `preferences.json` while running (`preferences`), K-427's refused backups
//! through the test command (`backup`), two checks of the notice capture with no window (`notice`), and the brand
//! icon (`desktop/brand.rs`). The update (`desktop/update.rs`), signing in (`desktop/account.rs`) and the settings window grown from the input window are
//! the exceptions: they summon the GPUI input window by its hotkey, type the pinyin of 设置 and press Enter, then drive the management centre through its test
//! commands. The tests that typed into, clicked and read the old Win32 input, settings and clipboard history
//! windows, the small tools and the tray went with those windows: all three are drawn by `ft-ui` now (GPUI), and no
//! further keyboard-and-mouse automation of the new windows has been built.
//! The suite runs with `cargo test --features desktop-tests --test desktop -- --test-threads=1`. Each test uses a
//! temporary data folder, injected source folders, the hotkey Ctrl+Alt+Shift+F9 and an editor probe, and puts the
//! foreground window and the pointer back. Input goes only to windows of processes the test started; see the kit.

#[path = "desktop/kit.rs"]
mod kit;
/// The brand icon in `desktop/brand.rs` and the update in `desktop/update.rs` (an inline module of the crate root,
/// so no path attribute).
mod desktop {
    pub mod account;
    pub mod brand;
    pub mod crashes;
    pub mod plugins;
    pub mod shot;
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

/// 抢回呼出快捷键: another program (this test) holds the summon hotkey and the switch is on. The start says nothing, the
/// press brings the input window up with the keyboard, and the holder never hears of it.
#[test]
fn a_taken_hotkey_is_taken_back_when_the_switch_is_on() {
    use ft_launcher_win::windows::Win32::UI::WindowsAndMessaging::{PeekMessageW, MSG, PM_REMOVE, WM_HOTKEY};
    let _one = serial();
    let _desk = Desk::new();
    // SAFETY: a thread hotkey of this test process, released below.
    let taken = unsafe { RegisterHotKey(None, 0x3F02, MOD_CONTROL | MOD_ALT | MOD_SHIFT, 0x78) }.is_ok();
    assert!(taken, "the test could take the hotkey first");
    // The keys that may stand in for the taken one stay everyone's, before the press and after it. Another program may
    // have some of them.
    let free = |vk: &u32| {
        // SAFETY: a thread hotkey of this test process, given back at once.
        unsafe { RegisterHotKey(None, 0x3F03, MOD_CONTROL | MOD_ALT | MOD_SHIFT, *vk).is_ok() && UnregisterHotKey(None, 0x3F03).is_ok() }
    };
    let relays: Vec<u32> = (0x7C..=0x87).filter(free).collect();
    assert!(!relays.is_empty(), "a key is free to stand in");
    let setup = Setup::new("take-back");
    setup.write_settings();
    std::fs::write(setup.data.join("preferences.json"), r#"{"v":1,"data":{"take_back_summon":true}}"#).unwrap();
    let l = setup.start_as_written();
    front_editor_if_needed();
    assert!(relays.iter().all(free), "no key is held while nothing is pressed");
    hotkey();
    l.wait_shown("the press shows the input window", |s| s.notice.is_none());
    assert!(relays.iter().all(free), "the key that stood in for the taken one was given back");
    assert!(wait_until(WAIT, || Some(foreground()) == l.input_window()), "the input window has the foreground: {}", desk_report());
    let mut msg = MSG::default();
    // SAFETY: this thread's own queue, and the hotkey taken above.
    let heard = unsafe { PeekMessageW(&mut msg, None, WM_HOTKEY, WM_HOTKEY, PM_REMOVE) }.as_bool();
    unsafe {
        let _ = UnregisterHotKey(None, 0x3F02);
    }
    assert!(!heard, "the program that holds the hotkey did not get the press");
    l.quit();
}

/// 抢回呼出快捷键 against a program that registers nothing and keeps the combination by a keyboard hook of its own, put in after
/// the launcher's: the press summons, once, and that program never sees it, also when all of its keys come at once.
#[test]
fn a_hotkey_another_programs_hook_keeps_is_taken_back() {
    use ft_launcher_win::windows::Win32::UI::Input::KeyboardAndMouse::{VK_CONTROL, VK_ESCAPE, VK_F9, VK_MENU, VK_SHIFT};
    let _one = serial();
    let _desk = Desk::new();
    let setup = Setup::new("take-back-hook");
    setup.write_settings();
    std::fs::write(setup.data.join("preferences.json"), r#"{"v":1,"data":{"take_back_summon":true}}"#).unwrap();
    let l = setup.start_as_written();
    front_editor_if_needed();
    // Before anything was pressed since that hook went in, so the launcher's is behind it until the modifiers come.
    let rival = Rival::start(VK_F9);
    hotkey();
    l.wait_shown("the keys at once show the input window", |s| s.notice.is_none());
    assert_eq!(rival.kept(), 0, "the other program's hook did not get the keys that came at once");
    drop(rival);
    assert!(wait_until(WAIT, || Some(foreground()) == l.input_window()), "the input window has the foreground: {}", desk_report());
    press(VK_ESCAPE);
    assert!(wait_until(WAIT, || !l.input_window().is_some_and(is_shown)), "Esc hides it");
    let rival = Rival::start(VK_F9);
    let step = |vk, up| {
        send_keys(&[key_input(vk, up)]);
        std::thread::sleep(Duration::from_millis(30));
    };
    [VK_CONTROL, VK_MENU, VK_SHIFT].into_iter().for_each(|vk| step(vk, false));
    step(VK_F9, false);
    step(VK_F9, true);
    [VK_SHIFT, VK_MENU, VK_CONTROL].into_iter().for_each(|vk| step(vk, true));
    l.wait_shown("the press shows the input window", |s| s.notice.is_none());
    assert_eq!(rival.kept(), 0, "the other program's hook did not get the press");
    std::thread::sleep(Duration::from_millis(400));
    assert!(l.input_window().is_some_and(is_shown), "one press is one summon: a second would have hidden it");
    assert!(wait_until(WAIT, || Some(foreground()) == l.input_window()), "the input window has the foreground: {}", desk_report());
    drop(rival);
    l.quit();
}

/// The settings window is the input window grown larger: its picture has the input window's top edge and middle, with
/// no title bar over it. Esc leads back: the input window comes up in front as the settings window goes; a close leaves
/// neither. A size the person gave it is kept for the next time.
#[test]
fn the_settings_window_grows_from_the_input_window_and_escape_leads_back() {
    use ft_launcher_win::windows::Win32::Foundation::{HWND, POINT, RECT};
    use ft_launcher_win::windows::Win32::Graphics::Gdi::{ClientToScreen, GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST};
    use ft_launcher_win::windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
    use ft_launcher_win::windows::Win32::UI::WindowsAndMessaging::{GetClientRect, GetWindowRect, SetWindowPos, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOZORDER};
    fn whole(h: HWND) -> RECT {
        let mut r = RECT::default();
        // SAFETY: a plain query of the launcher's window into a local.
        unsafe { GetWindowRect(h, &mut r) }.expect("the window's rectangle");
        r
    }
    fn picture(h: HWND) -> RECT {
        let (mut r, mut at) = (RECT::default(), POINT::default());
        // SAFETY: plain queries of the launcher's window into locals.
        unsafe {
            GetClientRect(h, &mut r).expect("the client area");
            assert!(ClientToScreen(h, &mut at).as_bool());
        }
        RECT { left: at.x, top: at.y, right: at.x + r.right, bottom: at.y + r.bottom }
    }
    fn work_area(h: HWND) -> RECT {
        let mut m = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        // SAFETY: plain queries about the screen of the launcher's window into a local.
        assert!(unsafe { GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut m) }.as_bool());
        m.rcWork
    }
    let _one = serial();
    let _desk = Desk::new();
    let setup = Setup::new("grown");
    let l = setup.start();
    let centre = desktop::update::open_page(&l, &setup, "输入窗");
    desktop::update::arrived(&l, &setup);
    let grown = picture(centre);
    assert_eq!(whole(centre).top, grown.top, "no title bar");
    // SAFETY: sizing the launcher's own window by a rectangle of this test.
    unsafe { SetWindowPos(centre, None, 0, 0, 1000, 640, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE) }.expect("sized");
    let sized = picture(centre);
    tap(VK_ESCAPE);
    l.wait_shown("Esc leads back to the input window", |_| true);
    assert!(wait_until(WAIT, || !is_shown(centre) && Some(foreground()) == l.input_window()), "the input window alone, in front\n{}", desk_report());
    let from = whole(foreground());
    assert_eq!(grown.top, from.top, "the input window's top edge: {from:?} {grown:?}");
    assert!((grown.left + grown.right - from.left - from.right).abs() <= 2, "about its middle: {from:?} {grown:?}");
    // Larger, unless the input window has the whole screen already (WIN-06).
    let work = work_area(foreground());
    let (wide, all) = (grown.right - grown.left, work.right - work.left);
    assert!(wide > from.right - from.left || (from.right - from.left >= all && wide <= all), "wider: {from:?} {grown:?} {work:?}");
    assert!(grown.bottom > from.bottom || from.bottom >= work.bottom, "taller: {from:?} {grown:?} {work:?}");
    // Esc empties the box, which still holds what found the page, then puts the input window away: the foreground goes
    // back to the program that had it before all this, not to the hidden settings window.
    tap(VK_ESCAPE);
    l.wait("the box is empty", |s| s.text.is_empty());
    tap(VK_ESCAPE);
    assert!(wait_until(WAIT, || !l.shown() && pid_of(foreground()) != l.pid()), "put away\n{}", desk_report());
    assert_eq!(desktop::update::open_page(&l, &setup, "输入窗"), centre);
    desktop::update::arrived(&l, &setup);
    let again = picture(centre);
    assert_eq!((again.right - again.left, again.bottom - again.top), (sized.right - sized.left, sized.bottom - sized.top), "the size it was left at");
    desktop::update::close_settings(&l);
    assert!(!l.shown(), "a close brings nothing up");
    l.quit();
}

/// By hand: the logo opens 管理中心, the gear at the foot of its column 设置; Esc leads back to 管理中心, then to the input
/// window.
#[test]
fn the_logo_opens_the_centre_and_the_gear_the_settings() {
    use ft_launcher_win::windows::Win32::Foundation::RECT;
    use ft_launcher_win::windows::Win32::UI::HiDpi::GetDpiForWindow;
    use ft_launcher_win::windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
    use ft_launcher_win::windows::Win32::UI::WindowsAndMessaging::GetClientRect;
    let _one = serial();
    let _desk = Desk::new();
    let setup = Setup::new("logo");
    let l = setup.start();
    l.summon();
    let input = l.input_window().expect("the input window");
    // SAFETY: plain queries of the launcher's own windows.
    let to = |v: f32| (v * unsafe { GetDpiForWindow(input) } as f32 / 96.0) as i32;
    click_client(input, to(30.0), to(28.0), false);
    let centre = || windows_of_process(desktop::update::CLASS, l.pid()).into_iter().find(|h| is_shown(*h));
    assert!(wait_until(WAIT, || centre().is_some_and(|h| foreground() == h) && !l.shown()), "the centre in front\n{}", desk_report());
    desktop::update::on_page(&l, &setup, "商店");
    desktop::update::arrived(&l, &setup);
    let h = centre().expect("the centre");
    let mut r = RECT::default();
    // SAFETY: a plain query of the launcher's own window into a local.
    unsafe { GetClientRect(h, &mut r) }.expect("the client area");
    click_client(h, to(171.0), r.bottom - to(28.0), false);
    desktop::update::on_page(&l, &setup, "常规");
    std::thread::sleep(Duration::from_millis(400));
    tap(VK_ESCAPE);
    desktop::update::on_page(&l, &setup, "商店");
    std::thread::sleep(Duration::from_millis(400));
    tap(VK_ESCAPE);
    l.wait_shown("Esc leads back to the input window", |_| true);
    assert!(wait_until(WAIT, || !is_shown(h) && foreground() == input), "the input window alone, in front\n{}", desk_report());
    l.quit();
}

/// A start after an update the person asked for brings the input window up; the note is used once. A start for an
/// `ms-screenclip:` address reaches the running copy.
#[test]
fn a_start_shows_the_window_only_after_an_update_that_was_asked_for() {
    let _one = serial();
    let _desk = Desk::new();
    let setup = Setup::new("update-show");
    setup.write_settings();
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    let note = setup.data.join("update-show.txt");
    std::fs::write(&note, format!("{}\t{now}\n", env!("CARGO_PKG_VERSION"))).unwrap();
    let l = setup.start_as_written();
    l.wait_shown("the window after the update", |_| true);
    assert!(!note.exists());
    let mut second = setup.command();
    let mut second = ChildGuard::spawn(second.arg("ms-screenclip://capture/image?rectangle"));
    assert_eq!(second.wait_for(WAIT), Some(0));
    assert!(wait_until(WAIT, || l.log_text().contains("a start for a screenshot")), "{}", l.log_text());
    l.quit();
}

/// After an update that came in on its own the start brings nothing up, and the first window the person calls up says it.
#[test]
fn a_start_after_an_update_on_its_own_says_so_only_in_the_next_window() {
    let _one = serial();
    let _desk = Desk::new();
    let setup = Setup::new("update-unasked");
    setup.write_settings();
    let note = setup.data.join("update-show.txt");
    std::fs::write(&note, format!("{}\t1\tunasked\n", env!("CARGO_PKG_VERSION"))).unwrap();
    let l = setup.start_as_written();
    assert!(wait_until(WAIT, || !note.exists()));
    std::thread::sleep(Duration::from_secs(2));
    assert!(!l.shown(), "nobody asked for it");
    l.summon();
    let says = format!("renewal\tdone\t已自动更新到 {}", env!("CARGO_PKG_VERSION"));
    assert!(wait_until(WAIT, || std::fs::read_to_string(setup.state_file()).is_ok_and(|t| t.contains(&says))), "{}", l.log_text());
    l.quit();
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

    /// One complete state file (it ends with the `catalog` line), each line by its key. The `hotkey` lines, one a
    /// slot, are keyed `hotkey <slot>` so that none hides another.
    fn raw(setup: &Setup) -> Option<BTreeMap<String, String>> {
        let text = std::fs::read_to_string(setup.state_file()).ok()?;
        if !text.lines().any(|l| l.starts_with("catalog\t")) {
            return None;
        }
        Some(
            text.lines()
                .filter_map(|l| {
                    let (k, v) = l.split_once('\t')?;
                    if k == "hotkey" {
                        let (slot, rest) = v.split_once('\t')?;
                        Some((format!("hotkey {slot}"), rest.to_string()))
                    } else {
                        Some((k.to_string(), v.to_string()))
                    }
                })
                .collect(),
        )
    }

    /// Asks the launcher to write its state until one complete state passes `pred`; panics with the last seen.
    pub(super) fn state(l: &Launcher, setup: &Setup, what: &str, pred: impl Fn(&BTreeMap<String, String>) -> bool) -> BTreeMap<String, String> {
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
    pub(super) fn need<'a>(m: &'a BTreeMap<String, String>, key: &str) -> &'a str {
        m.get(key).map(String::as_str).unwrap_or_else(|| panic!("no {key} line in the state: {m:?}"))
    }

    pub(super) fn count(m: &BTreeMap<String, String>, key: &str) -> u64 {
        need(m, key).parse().unwrap_or_else(|_| panic!("a count on the {key} line: {m:?}"))
    }

    /// `preferences.json` with one command row: Ctrl+Alt+Shift+`vk` runs `target`.
    pub(super) fn one_command(setup: &Setup, vk: u16, target: &str) {
        let hotkey = format!(r#"{{"ctrl":true,"alt":true,"shift":true,"win":false,"virtual_key":{vk}}}"#);
        let data = format!(r#"{{"command_hotkeys":[{{"hotkey":{hotkey},"target":"{target}"}}]}}"#);
        std::fs::write(setup.data.join(Group::Preferences.file()), format!(r#"{{"v":1,"data":{data}}}"#)).unwrap();
    }

    /// The one command row's status starts with `status` and its target is `target_state`.
    pub(super) fn command_is(m: &BTreeMap<String, String>, status: &str, target_state: &str) -> bool {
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

/// 04-preferences' 2.5 (全屏免打扰 and the do-not-summon list) over programs the test starts itself, never a real one:
/// K-412 and K-416 as 04's table gives them, written again for the GPUI input window (whether it shows is read from
/// the real window, `Launcher::shown`). The program in front is a copy of the probe under its own file name in its
/// `fullscreen` mode, which logs its keys, its activation and its focus to a file the test reads; the full-screen
/// program keeps that shape, the listed program is put in the framed shape.
mod quiet {
    use super::command_hotkeys::{command_is, count, need, one_command, state};
    use super::*;
    use ft_launcher_core::catalog::EntryKey;
    use ft_launcher_core::persist::{encode_user_data, USER_DATA_FILE};
    use ft_launcher_core::user::UserData;
    use ft_launcher_win::windows::Win32::Foundation::HWND;
    use ft_launcher_win::windows::Win32::UI::Input::KeyboardAndMouse::{HOT_KEY_MODIFIERS, MOD_WIN, VIRTUAL_KEY, VK_CONTROL, VK_ESCAPE, VK_F13, VK_F23, VK_LWIN, VK_RWIN};
    use ft_launcher_win::windows::Win32::UI::WindowsAndMessaging::{IsWindow, WM_APP};
    use ft_prefs_core::groups::Group;
    use std::collections::BTreeMap;
    use std::path::PathBuf;

    /// The probe's give-the-foreground message, in every mode, and its shape message (`fullscreen` mode): 0 framed.
    const WM_GIVE_FOREGROUND: u32 = WM_APP + 1;
    const WM_PROBE_SHAPE: u32 = WM_APP + 2;
    const FRAMED: usize = 0;
    /// The tray seam: a press, then the select a left click ends with.
    const TRAY_PRESS: usize = 2;
    const TRAY_SELECT: usize = 3;
    const F9: u16 = 0x78;
    const F11: u16 = 0x7A;
    const F18: u16 = 0x81;
    const F20: u16 = 0x83;
    const LOCK: &str = "action|lock";
    const LISTED: &str = "ft-listed.exe";

    /// The name every text gives Ctrl+Alt+Shift+`vk`, for F1 to F24.
    fn name_of(vk: u16) -> String {
        format!("Ctrl+Alt+Shift+F{}", vk - 0x70 + 1)
    }

    fn is(m: &BTreeMap<String, String>, key: &str, value: &str) -> bool {
        m.get(key).is_some_and(|v| v == value)
    }

    /// Both rows (summon, history) in `status`.
    fn rows(m: &BTreeMap<String, String>, status: &str) -> bool {
        ["summon", "history"].iter().all(|s| m.get(&format!("hotkey {s}")).is_some_and(|v| v.ends_with(&format!("\t{status}"))))
    }

    /// A copy of the probe in its `fullscreen` mode under its own file name, logging to its own file; ended when
    /// dropped.
    struct Fixture {
        _child: ChildGuard,
        hwnd: HWND,
        log: PathBuf,
        name: &'static str,
    }

    impl Fixture {
        fn start(setup: &Setup, name: &'static str, full: bool) -> Fixture {
            let exe = setup.root.dir("fixtures").join(name);
            probe_copy(&exe);
            let log = setup.root.0.join(format!("{name}.log"));
            let title = format!("{name} {}", std::process::id());
            let mut cmd = std::process::Command::new(&exe);
            cmd.args(["fullscreen", &title]);
            cmd.env("FT_PROBE_LOG", &log);
            let child = ChildGuard::spawn(&mut cmd);
            let mut hwnd = HWND::default();
            assert!(
                wait_until(WAIT, || {
                    hwnd = find("FtFull", &title).unwrap_or_default();
                    !hwnd.is_invalid()
                }),
                "the {name} fixture's window"
            );
            let f = Fixture { _child: child, hwnd, log, name };
            // Its first line is written before its window shows any input.
            f.wait_log(0, "the fixture's first log line", |t| t.contains("probe: full"));
            if !full {
                f.shape(FRAMED);
            }
            f
        }

        /// The full-screen program.
        fn full(setup: &Setup) -> Fixture {
            Fixture::start(setup, "ft-full.exe", true)
        }

        /// The program on the do-not-summon list: a framed window, not full screen.
        fn listed(setup: &Setup) -> Fixture {
            Fixture::start(setup, LISTED, false)
        }

        /// One read of the log; `None` when the read failed.
        fn read(&self) -> Option<String> {
            std::fs::read_to_string(&self.log).ok()
        }

        /// The log's length now, from a successful read (a bounded wait): the mark an interval starts at.
        fn mark(&self) -> usize {
            let mut n = None;
            assert!(
                wait_until(WAIT, || {
                    n = self.read().map(|t| t.len());
                    n.is_some()
                }),
                "the {} log could be read for a mark",
                self.name
            );
            n.unwrap_or(0)
        }

        /// The log written since `from`, from a successful read that reaches the mark (a bounded wait).
        fn tail(&self, from: usize) -> String {
            let mut text = None;
            assert!(
                wait_until(WAIT, || {
                    text = self.read().and_then(|t| t.get(from..).map(str::to_string));
                    text.is_some()
                }),
                "the {} log could be read past its mark",
                self.name
            );
            text.unwrap_or_default()
        }

        /// Waits until the log since `from` meets `pred`; panics with what it holds then.
        fn wait_log(&self, from: usize, what: &str, pred: impl Fn(&str) -> bool) -> String {
            let mut text = String::new();
            let met = wait_until(WAIT, || match self.read().and_then(|t| t.get(from..).map(str::to_string)) {
                Some(t) => {
                    text = t;
                    pred(&text)
                }
                None => false,
            });
            assert!(met, "{what}: the {} log since the mark:\n{text}\n{}", self.name, desk_report());
            text
        }

        /// A key-down of `vk` in `text`.
        fn key_in(&self, text: &str, vk: u16) -> bool {
            text.lines().any(|l| l.ends_with(&format!("probe: key {vk}")))
        }

        /// A loss of focus or activation in `text`.
        fn lost_focus_in(&self, text: &str) -> bool {
            text.contains("probe: activate 0") || text.contains("probe: focus 0")
        }

        /// The fixture's own last focus line says it holds the focus (a failed read says no).
        fn has_focus(&self) -> bool {
            let Some(text) = self.read() else { return false };
            text.lines().rev().find(|l| l.contains("probe: focus ")).is_some_and(|l| l.ends_with("probe: focus 1"))
        }

        /// The fixture in shape `n`, its own log line seen after a mark taken before the message.
        fn shape(&self, n: usize) {
            let from = self.mark();
            assert_eq!(send_to(self.hwnd, WM_PROBE_SHAPE, n), 1, "the fixture took shape {n}");
            self.wait_log(from, &format!("shape {n} logged"), |t| t.contains(&format!("probe: shape {n}")));
        }
    }

    /// `h` in front: the desk's editor clicked to the front, then asked to give `h` the foreground (the probe's
    /// `WM_APP + 1`, which it may do while in front); confirmed by the kit's foreground read.
    fn give(desk: &Desk, h: HWND) {
        if foreground() == h {
            return;
        }
        desk.focus_editor();
        if h != desk.editor {
            send_to(desk.editor, WM_GIVE_FOREGROUND, h.0 as usize);
        }
        assert!(wait_until(WAIT, || foreground() == h), "{} in front; {}", describe_window(h), desk_report());
    }

    /// The fixture in front with its focus, by [`give`].
    fn front(desk: &Desk, f: &Fixture) {
        give(desk, f.hwnd);
        assert!(wait_until(WAIT, || f.has_focus()), "{} holds its focus; its log:\n{}", f.name, f.read().unwrap_or_default());
    }

    /// `preferences.json` with this `data`, written as the file's own JSON.
    fn prefs_file(setup: &Setup, data: &str) {
        std::fs::write(setup.data.join(Group::Preferences.file()), format!(r#"{{"v":1,"data":{data}}}"#)).unwrap();
    }

    fn json_str(s: &str) -> String {
        s.replace('\\', "\\\\").replace('"', "\\\"")
    }

    /// The `command_hotkeys` member with one row: Ctrl+Alt+Shift+`vk` runs `target`.
    fn one_command_member(vk: u16, target: &str) -> String {
        let hotkey = format!(r#"{{"ctrl":true,"alt":true,"shift":true,"win":false,"virtual_key":{vk}}}"#);
        format!(r#""command_hotkeys":[{{"hotkey":{hotkey},"target":"{}"}}]"#, json_str(target))
    }

    /// A copy of the probe as a user item of `setup`, written to its user data: its path, and its key as the session
    /// keys it.
    fn user_item(setup: &Setup, name: &str) -> (PathBuf, String) {
        let exe = setup.root.0.join("Apps").join(name);
        probe_copy(&exe);
        let key = EntryKey::for_user_item(&exe.display().to_string()).as_str().to_string();
        let mut u = UserData::default();
        u.add_user_item(&exe.display().to_string(), false);
        std::fs::write(setup.data.join(USER_DATA_FILE), encode_user_data(&u)).unwrap();
        (exe, key)
    }

    /// The probe started by a launch has written its record.
    fn opened(setup: &Setup) -> bool {
        wait_until(WAIT, || std::fs::read_to_string(&setup.record).is_ok())
    }

    /// The probe's window opened by a launch: awaited, closed, and seen to go.
    fn close_the_target() {
        let targets = || windows_of("FtProbe", "ft-probe target").into_iter().filter(|h| driven(*h)).collect::<Vec<_>>();
        assert!(wait_until(WAIT, || !targets().is_empty()), "the target's window; {}", desk_report());
        for h in targets() {
            close(h);
        }
        assert!(wait_until(WAIT, || targets().is_empty()), "the target's window closed; {}", desk_report());
    }

    /// A click on the tray icon by the seam: the press, then the select.
    fn tray_click(l: &Launcher) {
        l.wait("the tray icon shown", |s| s.tray.as_ref().is_some_and(|t| t.shown));
        assert_eq!(l.tray(TRAY_PRESS), 1, "the tray's press");
        assert_eq!(l.tray(TRAY_SELECT), 1, "the tray's select");
    }

    /// A press of Ctrl+Alt+Shift+`vk` over `f` that the guard hands to `f`: `f` in front with its focus before; its
    /// key line in its log over the press's interval; then a fresh state: nothing shown, `shows` and `notices`
    /// unchanged; `f` still in front; the final tail, read whole, holds the key and no loss of focus or activation
    /// (REQ-420, SAFE-408).
    fn goes_to(l: &Launcher, setup: &Setup, f: &Fixture, vk: u16) {
        assert_eq!(foreground(), f.hwnd, "{} in front before the press; {}", f.name, desk_report());
        assert!(wait_until(WAIT, || f.has_focus()), "{} holds its focus before the press", f.name);
        let before = state(l, setup, "the counts before the press", |m| m.contains_key("shows") && m.contains_key("notices"));
        let from = f.mark();
        hotkey_with(VIRTUAL_KEY(vk));
        f.wait_log(from, &format!("{} logged {}", f.name, name_of(vk)), |t| f.key_in(t, vk));
        let after = state(l, setup, "the state after the fixture logged the key", |m| m.contains_key("shows"));
        assert_eq!(need(&after, "visible"), "0", "nothing shown over {}", f.name);
        assert_eq!(count(&after, "shows"), count(&before, "shows"), "no showing over {}", f.name);
        assert_eq!(count(&after, "notices"), count(&before, "notices"), "no notice over {}", f.name);
        assert!(!l.shown(), "the input window stays hidden");
        assert_eq!(foreground(), f.hwnd, "{} still in front after the press; {}", f.name, desk_report());
        let text = f.tail(from);
        assert!(f.key_in(&text, vk), "the final tail holds the key:\n{text}");
        assert!(!f.lost_focus_in(&text), "{} kept its focus and activation over the press:\n{text}", f.name);
    }

    /// K-412: 全屏免打扰 at its default (on), a full-screen program in front; the summon hotkey, the history hotkey
    /// and the command hotkey of 锁屏 (K-409's) are each handed to the program: no window of ours appears, the
    /// session is not locked, the program stays in front with its focus.
    #[test]
    fn k412_a_full_screen_program_in_front_is_handed_every_hotkey() {
        let _one = serial();
        let desk = Desk::new();
        let setup = Setup::new("k412");
        one_command(&setup, F18, LOCK);
        let l = setup.start_test_build();
        let full = Fixture::full(&setup);
        front(&desk, &full);
        state(&l, &setup, "every row yielded to the full-screen program", |m| rows(m, "yielded") && command_is(m, "yielded", "ready"));
        goes_to(&l, &setup, &full, F9);
        goes_to(&l, &setup, &full, F11);
        goes_to(&l, &setup, &full, F18);
        assert!(l.state().ran.is_empty(), "K-412: nothing was locked");
        assert!(unsafe { IsWindow(Some(full.hwnd)) }.as_bool(), "the program lives on (SAFE-408)");
        l.quit_clean();
    }

    /// K-416: a program on the do-not-summon list in front, with user item X bound to a command hotkey: the hotkey
    /// opens X (the list never blocks a command hotkey, REQ-422); then, with the listed program brought to the
    /// front again after X is closed and the rows seen yielded to it, a left click on the tray icon shows the
    /// input window over the listed program (REQ-423), and a second click hides it.
    #[test]
    fn k416_the_list_never_blocks_a_command_hotkey_and_the_tray_summons_over_the_program() {
        let _one = serial();
        let desk = Desk::new();
        let setup = Setup::new("k416");
        let (_exe, key) = user_item(&setup, "ft-x.exe");
        prefs_file(&setup, &format!(r#"{{"no_summon":["{LISTED}"],{}}}"#, one_command_member(F20, &key)));
        let l = setup.start_test_build();
        let listed = Fixture::listed(&setup);
        front(&desk, &listed);
        state(&l, &setup, "the summon and history yielded to the listed program, the command row registered", |m| {
            rows(m, "yielded") && command_is(m, "registered", "ready")
        });
        assert_eq!(foreground(), listed.hwnd, "the listed program in front before the press; {}", desk_report());
        hotkey_with(VIRTUAL_KEY(F20));
        assert!(opened(&setup), "K-416: X opened over the listed program");
        close_the_target();
        // X opened and closed in front of the listed program: the program is brought to the front again, so that the
        // tray's summon is over it and not over whatever the desk left in front, and the baseline is taken there:
        // both rows yielded to it, the shows so far.
        front(&desk, &listed);
        let before = state(&l, &setup, "the rows yielded to the listed program again, after X", |m| rows(m, "yielded") && command_is(m, "registered", "ready"));
        assert_eq!(foreground(), listed.hwnd, "the listed program in front before the tray click; {}", desk_report());
        tray_click(&l);
        l.wait_shown("K-416: the tray click shows the input window", |_| true);
        state(&l, &setup, "the tray summons over the listed program", |m| count(m, "shows") > count(&before, "shows") && is(m, "visible", "1") && is(m, "mode", "launcher"));
        assert!(wait_until(WAIT, || l.input_window().is_some_and(|h| foreground() == h)), "the input window in front; {}", desk_report());
        tray_click(&l);
        state(&l, &setup, "hidden by the second tray click", |m| is(m, "visible", "0"));
        assert!(wait_until(WAIT, || !l.shown()), "the input window hidden");
        l.quit_clean();
    }

    /// A hotkey of this test's thread, as another program has it; its message is read by nobody.
    struct Registered;

    impl Registered {
        fn start(mods: HOT_KEY_MODIFIERS, vk: VIRTUAL_KEY) -> Registered {
            // SAFETY: a hotkey of this thread, given back below.
            unsafe { RegisterHotKey(None, 1, mods, u32::from(vk.0)) }.expect("the other program's hotkey");
            Registered
        }
    }

    impl Drop for Registered {
        fn drop(&mut self) {
            // SAFETY: the hotkey registered above, on the same thread.
            let _ = unsafe { UnregisterHotKey(None, 1) };
        }
    }

    /// A key that no keyboard has and that no program has registered with Win: pressed with Win, it does nothing to the desk.
    fn unused_with_win() -> VIRTUAL_KEY {
        // SAFETY: a hotkey of this thread, given back at once.
        let free = |vk: &u16| unsafe { RegisterHotKey(None, 2, MOD_WIN, u32::from(*vk)).and_then(|()| UnregisterHotKey(None, 2)) }.is_ok();
        VIRTUAL_KEY((VK_F13.0..=VK_F23.0).find(free).expect("a key from F13 to F23 that is free with Win"))
    }

    const TAP_ON: &str = r#"{"win_tap_summon":true}"#;
    const TAP_ON_NOTHING: &str = r#"{"win_tap_summon":true,"fullscreen_win_tap":"nothing"}"#;

    /// A launcher on `preferences.json` with this `data`, its summon registered.
    fn on(setup: &Setup, data: &str) -> Launcher {
        prefs_file(setup, data);
        let l = setup.start_test_build();
        state(&l, setup, "the summon registered", |m| m.get("hotkey summon").is_some_and(|v| v.contains("registered")));
        l
    }

    fn shows(l: &Launcher, setup: &Setup) -> u64 {
        count(&state(l, setup, "the shows so far", |m| m.contains_key("shows")), "shows")
    }

    /// The input window shows with the foreground, which only its own window can have.
    fn shown_in_front(l: &Launcher, what: &str) {
        l.wait_shown(what, |_| true);
        assert!(wait_until(WAIT, || l.input_window().is_some_and(|h| foreground() == h)), "{what}: the input window in front; {}", desk_report());
    }

    fn hidden(l: &Launcher, what: &str) {
        assert!(wait_until(WAIT, || !l.shown()), "{what}: the input window hidden; {}", desk_report());
    }

    /// K-435: a tap of either Win key shows the input window, the next hides it, Start opens at neither, and the summon
    /// hotkey does what it did.
    #[test]
    fn k435_a_tap_of_the_win_key_shows_and_hides_the_input_window() {
        let _one = serial();
        let _desk = Desk::new();
        let _plain = WinKeysToSystem::start();
        let setup = Setup::new("k435");
        let l = on(&setup, TAP_ON);
        front_editor_if_needed();
        for vk in [VK_LWIN, VK_RWIN] {
            win_tap(vk);
            shown_in_front(&l, "K-435: the first tap");
            start_stays_closed("K-435: the first tap");
            assert!(l.shown(), "K-435: it stays shown");
            win_tap(vk);
            hidden(&l, "K-435: the second tap");
            start_stays_closed("K-435: the second tap");
        }
        front_editor_if_needed();
        hotkey();
        shown_in_front(&l, "K-435: the summon hotkey");
        hotkey();
        hidden(&l, "K-435: the summon hotkey again");
        l.quit_clean();
    }

    /// K-436, with keys that do nothing to the desk: Win with another key ([`unused_with_win`]) and Win with Ctrl held
    /// before are no tap; the tap after them is one. Win+E and Win+L are for a person to try.
    #[test]
    fn k436_win_with_another_key_is_no_tap() {
        let _one = serial();
        let desk = Desk::new();
        let _plain = WinKeysToSystem::start();
        let setup = Setup::new("k436");
        let l = on(&setup, TAP_ON);
        front_editor_if_needed();
        let before = shows(&l, &setup);
        for (first, second) in [(VK_LWIN, unused_with_win()), (VK_CONTROL, VK_LWIN)] {
            send_keys(&[key_input(first, false)]);
            std::thread::sleep(Duration::from_millis(30));
            press(second);
            send_keys(&[key_input(first, true)]);
            let opened = wait_until(Duration::from_millis(1200), start_open);
            assert_eq!(shows(&l, &setup), before, "K-436: {first:?} with {second:?} shows nothing");
            assert!(!l.shown());
            if opened {
                // Ctrl with Win is the system's, whatever it does with it.
                assert_eq!(first, VK_CONTROL, "Win with another key opens no Start");
                start_opened("closing it", desk.editor);
            }
        }
        win_tap(VK_LWIN);
        shown_in_front(&l, "K-436: the tap after them");
        start_stays_closed("K-436: the tap after them");
        l.quit_clean();
    }

    /// K-437: a full-screen program in front and 全屏时单按 Win 键 as it is by default: Start opens and no window of ours shows. The
    /// do-not-summon list alone leaves the key to the system too (REQ-440).
    #[test]
    fn k437_over_a_program_we_do_not_summon_over_the_tap_opens_start() {
        let _one = serial();
        let desk = Desk::new();
        let _plain = WinKeysToSystem::start();
        let setup = Setup::new("k437");
        let l = on(&setup, &format!(r#"{{"win_tap_summon":true,"fullscreen_win_tap":"nothing","no_summon":["{LISTED}"]}}"#));
        let listed = Fixture::listed(&setup);
        front(&desk, &listed);
        state(&l, &setup, "the rows yielded to the listed program", |m| rows(m, "yielded"));
        let before = shows(&l, &setup);
        win_tap(VK_LWIN);
        start_opened("REQ-440: over a listed program", listed.hwnd);
        assert_eq!(shows(&l, &setup), before, "REQ-440: nothing shown over a listed program");
        l.quit_clean();
        drop(listed);

        let setup = Setup::new("k437-full");
        let l = on(&setup, TAP_ON);
        let full = Fixture::full(&setup);
        front(&desk, &full);
        state(&l, &setup, "the rows yielded to the full-screen program", |m| rows(m, "yielded"));
        let before = shows(&l, &setup);
        win_tap(VK_LWIN);
        start_opened("K-437", full.hwnd);
        assert_eq!(shows(&l, &setup), before, "K-437: no window of ours");
        assert!(!l.shown());
        l.quit_clean();
    }

    /// K-437, with no time for the guard to have looked: the program opens full screen, and the tap comes at once.
    #[test]
    fn k437_a_tap_right_after_the_program_opened_full_screen_opens_start() {
        let _one = serial();
        let desk = Desk::new();
        let _plain = WinKeysToSystem::start();
        let setup = Setup::new("k437-new");
        let l = on(&setup, TAP_ON);
        let before = shows(&l, &setup);
        for _ in 0..3 {
            desk.focus_editor();
            let full = Fixture::full(&setup);
            if !wait_until(Duration::from_secs(1), || foreground() == full.hwnd) {
                give(&desk, full.hwnd);
            }
            win_tap(VK_LWIN);
            start_opened("K-437", full.hwnd);
        }
        assert_eq!(shows(&l, &setup), before, "K-437: no window of ours");
        l.quit_clean();
    }

    /// K-438: switched off on the page, a tap opens Start again; so it does once the program has quit with the switch on.
    #[test]
    fn k438_off_or_quit_the_tap_opens_start() {
        use super::desktop::update::{click, close_settings, open_page, query};
        use ft_launcher_win::centre::hotkeys::ID_WIN_TAP;
        let _one = serial();
        let desk = Desk::new();
        let _plain = WinKeysToSystem::start();
        let setup = Setup::new("k438");
        let l = on(&setup, TAP_ON);
        front_editor_if_needed();
        let line = format!("switch_{ID_WIN_TAP}");
        let centre = open_page(&l, &setup, "快捷键");
        for (to, was) in [("0", "1"), ("1", "0")] {
            query(&l, &setup, "the switch as it was", |m| is(m, &line, was));
            click(&l, ID_WIN_TAP);
            query(&l, &setup, "the switch clicked", |m| is(m, &line, to));
            desk.focus_editor();
            win_tap(VK_LWIN);
            if to == "0" {
                start_opened("K-438: switched off", desk.editor);
                assert!(!l.shown(), "K-438: no window of ours");
            } else {
                // The window that was open comes back first, then the input window over it.
                assert!(wait_until(WAIT, || foreground() == centre), "K-438: 管理中心 again; {}", desk_report());
                win_tap(VK_LWIN);
                shown_in_front(&l, "switched on again");
                win_tap(VK_LWIN);
                hidden(&l, "switched on again");
            }
        }
        close_settings(&l);
        l.quit_clean();
        desk.focus_editor();
        win_tap(VK_LWIN);
        start_opened("K-438: the program has quit", desk.editor);
    }

    /// K-439: 不起作用: over a full-screen program a tap does nothing and the program keeps its focus; once it is no longer full
    /// screen, a tap shows the input window.
    #[test]
    fn k439_nothing_over_a_full_screen_program() {
        let _one = serial();
        let desk = Desk::new();
        let _plain = WinKeysToSystem::start();
        let setup = Setup::new("k439");
        let l = on(&setup, TAP_ON_NOTHING);
        let full = Fixture::full(&setup);
        front(&desk, &full);
        state(&l, &setup, "the rows yielded to the full-screen program", |m| rows(m, "yielded"));
        let before = shows(&l, &setup);
        let from = full.mark();
        win_tap(VK_LWIN);
        start_stays_closed("K-439");
        assert_eq!(shows(&l, &setup), before, "K-439: no window of ours");
        assert!(!l.shown());
        assert_eq!(foreground(), full.hwnd, "K-439: the program still in front; {}", desk_report());
        assert!(!full.lost_focus_in(&full.tail(from)), "K-439: the program kept its focus");
        // At once: the tap is judged by what is in front then, not by the last evaluation.
        full.shape(FRAMED);
        win_tap(VK_LWIN);
        shown_in_front(&l, "K-439: no longer full screen");
        start_stays_closed("K-439: no longer full screen");
        l.quit_clean();
    }

    /// REQ-414: Win alone in the summon's field names the switch, the field goes on recording, and Start stays closed, with the
    /// switch off.
    #[test]
    fn win_alone_in_the_summons_field_names_the_switch() {
        use super::desktop::update::{arrived, click, close_settings, open_page, query, says};
        use ft_launcher_win::centre::hotkeys::{text, ID_SUMMON};
        let _one = serial();
        let desk = Desk::new();
        let _plain = WinKeysToSystem::start();
        let setup = Setup::new("win-alone");
        let l = on(&setup, "{}");
        front_editor_if_needed();
        let settings = open_page(&l, &setup, "快捷键");
        // The window takes the focus as it comes up, and that ends a recording begun before.
        arrived(&l, &setup);
        click(&l, ID_SUMMON);
        query(&l, &setup, "the field records", |m| is(m, "recording", "1"));
        // It goes in a moment after; a press begun before it is not a tap it could know.
        assert!(wait_until(WAIT, || l.log_text().contains("the keyboard hook is in")), "the hook is in while the field records");
        win_tap(VK_LWIN);
        query(&l, &setup, "the switch named", |m| says(m, text::WIN_ALONE) && is(m, "recording", "1"));
        start_stays_closed("REQ-414");
        // A main key that another program registered does not reach the field, which sees Win alone; the hook knows better.
        // Each press by itself: the tap comes right after such a combination.
        for _ in 0..2 {
            {
                let main = unused_with_win();
                let _other = Registered::start(MOD_WIN, main);
                send_keys(&[key_input(VK_LWIN, false)]);
                std::thread::sleep(Duration::from_millis(30));
                press(main);
                send_keys(&[key_input(VK_LWIN, true)]);
                query(&l, &setup, "a main key that is taken", |m| says(m, text::MODIFIERS_ONLY) && !says(m, text::WIN_ALONE) && is(m, "recording", "1"));
            }
            win_tap(VK_LWIN);
            query(&l, &setup, "the switch named again", |m| says(m, text::WIN_ALONE));
        }
        assert_eq!(foreground(), settings, "the settings window in front; {}", desk_report());
        press(VK_ESCAPE);
        query(&l, &setup, "the recording ended", |m| is(m, "recording", "0"));
        close_settings(&l);
        desk.focus_editor();
        win_tap(VK_LWIN);
        start_opened("the switch is off", desk.editor);
        l.quit_clean();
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
