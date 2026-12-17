//! Desktop tests: the real launcher window driven with injected input. Run with
//! `cargo test --features desktop-tests --test desktop -- --test-threads=1`. Each test uses a temporary data
//! folder, injected source folders, the hotkey Ctrl+Alt+Shift+F9 and an editor probe, and puts the foreground
//! window and the pointer back. Input goes only to windows of processes the test started; see the kit.

#[path = "desktop/kit.rs"]
mod kit;
/// 04-preferences PR 9's pages, in `desktop/pr9.rs` (an inline module of the crate root, so no path attribute), and
/// the brand icon in `desktop/brand.rs`.
mod desktop {
    pub mod brand;
    pub mod pr9;
    pub mod update;
}

use std::time::{Duration, Instant};

use ft_launcher_core::catalog::EntryKey;
use ft_launcher_core::settings::{Hotkey, InputRetention, SummonPosition};
use ft_launcher_core::user::UserData;
use ft_launcher_win::windows::core::HSTRING;
use ft_launcher_win::windows::Win32::Foundation::CloseHandle;
use ft_launcher_win::windows::Win32::System::Threading::CreateMutexW;
use ft_launcher_win::windows::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, UnregisterHotKey, MOD_ALT, MOD_CONTROL, MOD_SHIFT, VK_CONTROL, VK_DOWN, VK_ESCAPE, VK_F8, VK_RETURN,
};
use ft_launcher_win::windows::Win32::UI::WindowsAndMessaging::{GetWindowLongPtrW, GWL_EXSTYLE, WS_EX_APPWINDOW, WS_EX_TOOLWINDOW};
use kit::*;

/// PERF-02 and PERF-03: 0.1 s.
const TENTH: Duration = Duration::from_millis(100);

/// S-01: how long after the chord's release the first character is sent. The smallest gap a spike of 50
/// tries per value found taken by the launcher every time on the test machine.
const FIRST_KEY_GAP: Duration = Duration::from_millis(0);

fn user_with(items: &[(&std::path::Path, bool)]) -> UserData {
    let mut u = UserData::default();
    for (p, dir) in items {
        u.add_user_item(&p.display().to_string(), *dir);
    }
    u
}

fn record(setup: &Setup) -> Option<String> {
    std::fs::read_to_string(&setup.record).ok()
}

fn close_targets() {
    for h in windows_of("FtProbe", "ft-probe target") {
        if driven(h) {
            close(h);
        }
    }
}

fn file_manager_windows() -> Vec<ft_launcher_win::windows::Win32::Foundation::HWND> {
    folder_windows().into_iter().map(|w| w.hwnd).collect()
}

/// How long the window stays shown after `act`, sampled every millisecond; `None` past two seconds.
fn time_to_hide(l: &Launcher, act: impl FnOnce()) -> Option<Duration> {
    let t = Instant::now();
    act();
    while l.shown() {
        if t.elapsed() > Duration::from_secs(2) {
            return None;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    Some(t.elapsed())
}

/// S-01 and S-02.
#[test]
fn s01_s02_summon_takes_the_first_keys_and_toggles_back() {
    let _one = serial();
    let desk = Desk::new();
    let setup = Setup::new("s01");
    let l = setup.start();
    desk.focus_editor();
    hotkey_then_text(FIRST_KEY_GAP, "abc");
    l.wait_shown("S-01 text", |s| s.text == "abc");
    assert_eq!(text_of(l.edit()), "abc", "S-01: the input box");
    assert_eq!(desk.editor_text(), "", "S-01: the editor got none of the characters");
    hotkey();
    l.wait_hidden("S-02 hidden");
    assert!(wait_until(WAIT, || foreground() == desk.editor), "S-02: the editor has the focus back");
}

/// S-03 and S-04.
#[test]
fn s03_s04_escape_clears_then_hides() {
    let _one = serial();
    let _desk = Desk::new();
    let setup = Setup::new("s03");
    let l = setup.start();
    l.summon();
    type_text("abc");
    l.wait("typed", |s| s.text == "abc");
    press(VK_ESCAPE);
    l.wait_shown("S-03 cleared, still shown", |s| s.text.is_empty());
    press(VK_ESCAPE);
    l.wait_hidden("S-04 hidden");
}

/// S-05: a click in another application hides the window. A click on another application's window stands in
/// for the desktop: the tests click only windows of processes they started.
#[test]
fn s05_a_click_elsewhere_hides() {
    let _one = serial();
    let desk = Desk::new();
    let setup = Setup::new("s05");
    let l = setup.start();
    l.summon();
    click_client(desk.editor, 200, 100, false);
    l.wait_hidden("S-05 hidden");
}

/// S-06 and S-07.
#[test]
fn s06_s07_input_retention_never_and_immediately() {
    let _one = serial();
    let _desk = Desk::new();
    for (retention, expected, id) in [(InputRetention::Never, "abc", "S-06"), (InputRetention::Immediately, "", "S-07")] {
        let mut setup = Setup::new(id);
        setup.settings.input_retention = retention;
        let l = setup.start();
        l.summon();
        type_text("abc");
        l.wait("typed", |s| s.text == "abc");
        hotkey();
        l.wait_hidden("hidden");
        l.summon();
        let s = l.wait_shown(id, |s| s.text == expected);
        assert_eq!(s.text, expected, "{id}");
        assert_eq!(text_of(l.edit()), expected, "{id}: the input box");
        l.quit();
    }
}

/// S-08: a second start shows the running window and does not make another.
#[test]
fn s08_second_start_summons_the_first() {
    let _one = serial();
    let _desk = Desk::new();
    let setup = Setup::new("s08");
    let l = setup.start();
    let mut second = ChildGuard::spawn(std::process::Command::new(env!("CARGO_BIN_EXE_finaltools")).arg("--data-dir").arg(&setup.data).arg("--no-packaged"));
    assert_eq!(second.wait_for(Duration::from_secs(15)), Some(0), "S-08: the second start hands over and exits");
    l.wait_shown("S-08 shown", |_| true);
    assert!(wait_until(WAIT, || foreground() == l.hwnd), "S-08: the window has the focus");
    let title = ft_launcher_win::instance::window_title(&setup.data);
    assert_eq!(windows_of(ft_launcher_win::instance::CLASS, &title).len(), 1, "S-08: one window");
}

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

/// S-10: checks the window styles that decide it: a tool window without the app-window style gets neither a
/// taskbar button nor an Alt+Tab entry.
#[test]
fn s10_no_taskbar_button_and_no_alt_tab_entry() {
    let _one = serial();
    let _desk = Desk::new();
    let setup = Setup::new("s10");
    let l = setup.start();
    l.summon();
    // SAFETY: plain query.
    let ex = unsafe { GetWindowLongPtrW(l.hwnd, GWL_EXSTYLE) } as u32;
    assert_ne!(ex & WS_EX_TOOLWINDOW.0, 0);
    assert_eq!(ex & WS_EX_APPWINDOW.0, 0);
}

/// S-11: with the input method composing, Enter commits the text and opens nothing.
#[test]
fn s11_enter_while_composing_commits_and_opens_nothing() {
    let _one = serial();
    let _desk = Desk::new();
    let mut setup = Setup::new("s11");
    setup.detach_input_method = false;
    let exe = setup.root.0.join("Apps").join("pinned.exe");
    probe_copy(&exe);
    let mut u = user_with(&[(&exe, false)]);
    u.pin(&EntryKey::for_user_item(&exe.display().to_string()));
    setup.write_user_data(&u);
    let l = setup.start();
    let s = l.summon();
    assert_eq!(s.selected, Some(0), "a highlighted row before composing");
    type_keys("ni");
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(
        l.state().text,
        "",
        "S-11 needs the Chinese input method in Chinese mode for new windows: the letters were not composed"
    );
    press(VK_RETURN);
    l.wait("S-11 committed", |s| !s.text.is_empty());
    assert!(l.shown(), "S-11: the window stays");
    std::thread::sleep(Duration::from_millis(700));
    assert!(record(&setup).is_none(), "S-11: nothing was opened");
    press(VK_ESCAPE);
}

/// REQ-60: a hotkey changed in the settings file while the launcher runs takes effect without a restart.
#[test]
fn a_hotkey_changed_in_the_settings_file_applies_while_running() {
    let _one = serial();
    let _desk = Desk::new();
    let mut setup = Setup::new("live");
    let l = setup.start();
    setup.settings.hotkey = Hotkey { virtual_key: 0x77, ..HOTKEY };
    setup.write_settings();
    let summoned = wait_until(Duration::from_secs(5), || {
        front_editor_if_needed();
        hotkey_with(VK_F8);
        wait_until(Duration::from_millis(400), || l.shown())
    });
    assert!(summoned, "the new hotkey summons");
    hotkey_with(VK_F8);
    l.wait_hidden("the new hotkey hides");
    assert!(wait_until(WAIT, || foreground() != l.hwnd));
    front_editor_if_needed();
    hotkey();
    std::thread::sleep(Duration::from_millis(500));
    assert!(!l.shown(), "the old hotkey no longer summons");
}

/// L-07: a user file named chrome.txt, then "search local apps" turned off through the settings file while
/// the launcher runs: `chrome` finds the user file and no longer the Start menu app (A08).
#[test]
fn l07_search_local_apps_off_through_the_settings_file() {
    let _one = serial();
    let _desk = Desk::new();
    let mut setup = Setup::new("l07");
    let exe = setup.root.0.join("Apps").join("Chrome").join("chrome.exe");
    probe_copy(&exe);
    make_lnk(&setup.start_menu.join("Google Chrome.lnk"), &exe, "", None);
    let file = setup.root.dir("资料").join("chrome.txt");
    std::fs::write(&file, b"L-07").unwrap();
    setup.write_user_data(&user_with(&[(&file, false)]));
    let l = setup.start();
    l.summon();
    let before = l.search("chrome");
    assert!(before.names().contains(&"Google Chrome") && before.names().contains(&"chrome.txt"), "L-07 before: {:?}", before.names());
    setup.settings.search_local_apps = false;
    setup.write_settings();
    let mut last = Vec::new();
    let applied = wait_until(Duration::from_secs(5), || {
        l.clear();
        let s = l.search("chrome");
        last = s.names().iter().map(|n| n.to_string()).collect();
        !last.iter().any(|n| n == "Google Chrome")
    });
    assert!(applied, "L-07: the Start menu app still found after the settings file turned local apps off: {last:?}");
    assert_eq!(last, ["chrome.txt"], "L-07: the user file is still found");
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

/// D-01 on the monitor under the pointer: inside the work area, centred, W x scale wide.
#[test]
fn d01_pointer_monitor_placement() {
    let _one = serial();
    let _desk = Desk::new();
    let setup = Setup::new("d01");
    let l = setup.start();
    let s = l.summon();
    let rc = rect_of(l.hwnd);
    let mons = ft_launcher_win::monitors::enumerate();
    let at = mons.place_input(ft_launcher_win::monitors::Monitors::pointer_now());
    let m = &mons.infos[at.pointer_monitor];
    let w = &m.work;
    assert!(rc.left >= w.left && rc.top >= w.top && rc.right <= w.right && rc.bottom <= w.bottom, "D-01 inside the work area: {rc:?} {w:?}");
    let centre = (rc.left + rc.right) - (w.left + w.right);
    assert!(centre.abs() <= 2, "D-01 centred within 1 px");
    assert_eq!(rc.right - rc.left, m.dpi.px(640).min(w.width()), "W x scale");
    assert_eq!((s.rect.2, s.rect.3), (rc.right - rc.left, rc.bottom - rc.top));
}

/// D-06: remember-position mode shows the window where it was last dropped. Before any drag it is centred on
/// the primary monitor's work area (the code owner's answer of 2026-12-03; that nothing is written before the
/// first drag is the lead's ruling on the third review, confirmed by the code owner on 2026-12-04).
#[test]
fn d06_remembered_position_after_a_drag() {
    let _one = serial();
    let _desk = Desk::new();
    let mons = ft_launcher_win::monitors::enumerate();
    let m = *mons.infos.iter().find(|m| m.primary).unwrap();
    let mut setup = Setup::new("d06");
    setup.settings.summon_position = SummonPosition::Remembered;
    let l = setup.start();
    l.summon();
    let before = rect_of(l.hwnd);
    let w = m.work;
    assert!((before.left + before.right) - (w.left + w.right) <= 2 && (w.left + w.right) - (before.left + before.right) <= 2, "centred: {before:?}");
    assert!(before.top >= w.top && before.bottom <= w.bottom);
    drag(before.left + m.dpi.px(6), before.top + m.dpi.px(30), -300, 150);
    let after = l.wait("dragged", |s| s.rect.0 != before.left).rect;
    assert_eq!((after.0, after.1), (before.left - 300, before.top + 150));
    press(VK_ESCAPE);
    l.wait_hidden("hidden");
    l.summon();
    let again = rect_of(l.hwnd);
    assert_eq!((again.left, again.top), (after.0, after.1), "D-06 the same place");
}

/// O-01 (and K-06 on a real window): Enter hides within the PERF-03 limit and the app comes to the front.
#[test]
fn o01_enter_opens_an_app_that_comes_to_the_front() {
    let _one = serial();
    let _desk = Desk::new();
    let setup = Setup::new("o01");
    let exe = setup.root.0.join("Apps").join("Chrome").join("chrome.exe");
    probe_copy(&exe);
    make_lnk(&setup.start_menu.join("Google Chrome.lnk"), &exe, "", None);
    let l = setup.start();
    l.summon();
    let s = l.search("chrome");
    assert_eq!(s.names(), vec!["Google Chrome"]);
    let t = Instant::now();
    let hidden = time_to_hide(&l, || tap(VK_RETURN));
    assert!(hidden.is_some_and(|d| d <= TENTH), "O-01: hidden within the PERF-03 limit; took {hidden:?}");
    assert!(wait_until(Duration::from_secs(3), || title_of(foreground()) == "ft-probe target"), "O-01: the app in front");
    println!("O-01: hidden after {hidden:?}, app in front after {:?}", t.elapsed());
    close_targets();
}

/// O-03: a user folder opens in the file manager.
#[test]
fn o03_a_user_folder_opens_in_the_file_manager() {
    let _one = serial();
    let _desk = Desk::new();
    let setup = Setup::new("o03");
    let folder = setup.root.dir("资料夹O3");
    setup.write_user_data(&user_with(&[(&folder, true)]));
    let before = file_manager_windows();
    let l = setup.start();
    l.summon();
    l.search("资料夹O3");
    press(VK_RETURN);
    l.wait_hidden("hidden");
    let opened = wait_until(Duration::from_secs(5), || !new_folder_windows(&before, &folder).is_empty());
    close_new_folder_windows(&before, &folder);
    assert!(opened, "O-03: a file manager window on the folder");
}

/// The kit's clicks: one input batch moves the pointer to the exact pixel and presses there, so a person's
/// mouse cannot move the pointer between the two. Every pixel of a band of the editor is reached exactly.
#[test]
fn the_kits_clicks_land_on_the_exact_pixel() {
    use ft_launcher_win::windows::Win32::Foundation::{POINT, RECT};
    use ft_launcher_win::windows::Win32::UI::WindowsAndMessaging::{GetCursorPos, GetWindowRect};
    let _one = serial();
    let desk = Desk::new();
    let mut r = RECT::default();
    // SAFETY: plain query on the editor probe's window.
    unsafe { GetWindowRect(desk.editor, &mut r).unwrap() };
    let y0 = r.top + 60;
    for (i, x) in (r.left + 10..r.right - 10).enumerate() {
        let y = y0 + (i % 40) as i32;
        kit::pointer_to(x, y);
        let mut p = POINT::default();
        // SAFETY: plain query.
        unsafe { GetCursorPos(&mut p).unwrap() };
        assert_eq!((p.x, p.y), (x, y), "the pointer after an absolute move to ({x}, {y})");
    }
}

/// O-05: the target file is gone: a failure notice, the program goes on, and the recent area gains nothing.
#[test]
fn o05_a_missing_target_fails_visibly_and_records_nothing() {
    let _one = serial();
    let _desk = Desk::new();
    let setup = Setup::new("o05");
    let exe = setup.root.0.join("Apps").join("Chrome").join("chrome.exe");
    probe_copy(&exe);
    make_lnk(&setup.start_menu.join("Google Chrome.lnk"), &exe, "", None);
    let mut l = setup.start();
    std::fs::remove_file(&exe).unwrap();
    l.summon();
    l.search("chrome");
    press(VK_RETURN);
    let s = l.wait("O-05 notice", |s| s.notice.is_some());
    assert!(s.notice.unwrap().contains("Google Chrome"));
    assert!(wait_until(WAIT, || l.notice_shown()), "O-05: the notice is on screen");
    assert!(l.alive());
    l.summon();
    l.clear();
    let s = l.state();
    assert!(s.section("Recent").is_empty(), "O-05: nothing new in the recent area: {s:#?}");
    assert!(record(&setup).is_none());
}

/// O-08 through the real item menu: the file manager opens the target's folder with the target selected.
#[test]
fn o08_open_location_through_the_menu() {
    let _one = serial();
    let _desk = Desk::new();
    let setup = Setup::new("o08");
    let exe = setup.root.0.join("Apps").join("ChromeO8").join("chrome.exe");
    let folder = exe.parent().unwrap().to_path_buf();
    probe_copy(&exe);
    make_lnk(&setup.start_menu.join("Google Chrome.lnk"), &exe, "", None);
    let before = file_manager_windows();
    let l = setup.start();
    l.summon();
    l.search("chrome");
    let items = l.choose("打开所在位置");
    assert!(items.contains(&"以管理员身份运行".to_string()), "REQ-71: run as administrator for an executable");
    let mut seen = Vec::new();
    let found = wait_until(Duration::from_secs(5), || {
        seen = new_folder_windows(&before, &folder);
        seen.iter().any(|w| w.selected.len() == 1 && same_path(&w.selected[0], &exe))
    });
    close_new_folder_windows(&before, &folder);
    assert!(found, "O-08: the folder opens with the target file selected; got {seen:?}");
    assert!(record(&setup).is_none(), "open location does not start the app");
}

/// O-09: the packaged Calculator's menu has no "open location". Reads this machine's applications folder.
#[test]
fn o09_packaged_app_menu_has_no_open_location() {
    let _one = serial();
    let _desk = Desk::new();
    let mut setup = Setup::new("o09");
    setup.packaged = true;
    com();
    let calc = ft_launcher_win::sources::display_name(&ft_launcher_win::sources::app_parsing_name("Microsoft.WindowsCalculator_8wekyb3d8bbwe!App")).unwrap();
    let l = setup.start();
    l.summon();
    let s = l.search(&calc.to_lowercase());
    assert_eq!(s.rows.first().map(|r| r.name.as_str()), Some(calc.as_str()));
    press(ft_launcher_win::windows::Win32::UI::Input::KeyboardAndMouse::VK_APPS);
    let s = l.wait("menu", |s| s.menu.is_some());
    let menu = s.menu.unwrap();
    assert!(!menu.contains(&"打开所在位置".to_string()), "O-09: {menu:?}");
    assert!(!menu.contains(&"以管理员身份运行".to_string()));
    press(VK_ESCAPE);
    l.wait_shown("menu closed", |s| s.menu.is_none());
}

/// O-10: a shortcut's own arguments and start directory apply.
#[test]
fn o10_shortcut_arguments_and_start_directory() {
    let _one = serial();
    let _desk = Desk::new();
    let setup = Setup::new("o10");
    let exe = setup.root.0.join("Apps").join("Tool").join("tool.exe");
    probe_copy(&exe);
    let work = setup.root.dir("Work");
    make_lnk(&setup.start_menu.join("Safe Tool.lnk"), &exe, "--safe", Some(&work));
    let l = setup.start();
    l.summon();
    l.search("safe tool");
    press(VK_RETURN);
    assert!(wait_until(Duration::from_secs(5), || record(&setup).is_some()), "O-10: the app started");
    let r = record(&setup).unwrap();
    close_targets();
    assert!(r.contains(&format!("cwd\t{}\n", work.display())), "O-10 start directory: {r}");
    assert!(r.contains("args\t--safe\n"), "O-10 arguments: {r}");
}

/// O-11: a user-added executable starts in its own folder.
#[test]
fn o11_user_executable_starts_in_its_folder() {
    let _one = serial();
    let _desk = Desk::new();
    let setup = Setup::new("o11");
    let tools = setup.root.dir("Tools");
    let exe = tools.join("tool.exe");
    probe_copy(&exe);
    setup.write_user_data(&user_with(&[(&exe, false)]));
    let l = setup.start();
    l.summon();
    l.search("tool");
    press(VK_RETURN);
    assert!(wait_until(Duration::from_secs(5), || record(&setup).is_some()), "O-11: the app started");
    let r = record(&setup).unwrap();
    close_targets();
    assert!(r.contains(&format!("cwd\t{}\n", tools.display())), "O-11: {r}");
}

/// N-02a: a Foo shortcut in the user Start menu and one in the public desktop, same target, different
/// arguments and start directories. One row, and Enter starts the program with the user menu's `--a` in its
/// start directory (REQ-79, REQ-73).
#[test]
fn n02a_merged_shortcuts_start_with_the_first_sources_arguments() {
    let _one = serial();
    let _desk = Desk::new();
    let mut setup = Setup::new("n02a");
    let exe = setup.root.0.join("Apps").join("Foo").join("foo.exe");
    probe_copy(&exe);
    let (a, b) = (setup.root.dir("A"), setup.root.dir("B"));
    let public = setup.root.dir("desktop-public");
    make_lnk(&setup.start_menu.join("Foo.lnk"), &exe, "--a", Some(&a));
    make_lnk(&public.join("Foo.lnk"), &exe, "--b", Some(&b));
    setup.desktop_common = Some(public);
    let l = setup.start();
    l.summon();
    let s = l.search("foo");
    assert_eq!(s.names(), vec!["Foo"], "N-02a: one row");
    press(VK_RETURN);
    assert!(wait_until(Duration::from_secs(5), || record(&setup).is_some()), "N-02a: the app started");
    let r = record(&setup).unwrap();
    close_targets();
    assert!(r.contains(&format!("cwd\t{}\n", a.display())), "N-02a start directory: {r}");
    assert!(r.contains("args\t--a\n"), "N-02a arguments: {r}");
}

/// N-03 through the real item menu: run as administrator for a shortcut to a `.bat` file and a `.cmd` user
/// item, not for a user document, a user folder or a protocol entry; the protocol entry has no "open
/// location", and pinning it works (REQ-88, REQ-76).
#[test]
fn n03_item_menus_offer_run_as_administrator_for_executables_only() {
    let _one = serial();
    let _desk = Desk::new();
    let setup = Setup::new("n03");
    let tools = setup.root.dir("Tools");
    let docs = setup.root.dir("资料");
    let bat = tools.join("run.bat");
    let cmd = tools.join("job.cmd");
    let weekly = docs.join("周报.txt");
    for f in [&bat, &cmd, &weekly] {
        std::fs::write(f, "@exit\r\n").unwrap();
    }
    make_lnk(&setup.start_menu.join("run.lnk"), &bat, "", None);
    std::fs::write(setup.desktop.join("某游戏.url"), "[InternetShortcut]\r\nURL=ms-calculator:\r\n").unwrap();
    setup.write_user_data(&user_with(&[(&cmd, false), (&weekly, false), (&docs, true)]));
    let l = setup.start();
    l.summon();
    const ADMIN: &str = "以管理员身份运行";
    const LOCATION: &str = "打开所在位置";
    let menu_of = |q: &str, name: &str| {
        l.clear();
        let s = l.search(q);
        assert_eq!(s.names().first(), Some(&name), "{q}: {:?}", s.names());
        press(ft_launcher_win::windows::Win32::UI::Input::KeyboardAndMouse::VK_APPS);
        let menu = l.wait("item menu", |s| s.menu.is_some()).menu.unwrap();
        press(VK_ESCAPE);
        l.wait_shown("menu closed", |s| s.menu.is_none());
        menu
    };
    assert!(menu_of("run", "run").contains(&ADMIN.to_string()), "N-03a");
    assert!(menu_of("job", "job.cmd").contains(&ADMIN.to_string()), "N-03c");
    assert!(!menu_of("周报", "周报.txt").contains(&ADMIN.to_string()), "N-03g file");
    assert!(!menu_of("资料", "资料").contains(&ADMIN.to_string()), "N-03g folder");
    let game = menu_of("某游戏", "某游戏");
    assert!(!game.contains(&ADMIN.to_string()) && !game.contains(&LOCATION.to_string()), "N-03f: {game:?}");
    l.choose("固定");
    l.clear();
    l.wait_shown("N-03f pinned", |s| s.menu.is_none() && s.section("Pinned") == vec!["某游戏"]);
}

/// N-03d: a `.cmd` user item starts in its own folder (REQ-73). The file starts the probe, which records the
/// start directory it inherits.
#[test]
fn n03d_a_cmd_user_item_starts_in_its_folder() {
    let _one = serial();
    let _desk = Desk::new();
    let setup = Setup::new("n03d");
    let tools = setup.root.dir("Tools");
    let probe = setup.root.0.join("Apps").join("Job").join("job-probe.exe");
    probe_copy(&probe);
    let cmd = tools.join("job.cmd");
    std::fs::write(&cmd, format!("@start \"\" \"{}\"\r\n", probe.display())).unwrap();
    setup.write_user_data(&user_with(&[(&cmd, false)]));
    let l = setup.start();
    l.summon();
    l.search("job");
    press(VK_RETURN);
    assert!(wait_until(Duration::from_secs(10), || record(&setup).is_some()), "N-03d: the file ran");
    let r = record(&setup).unwrap();
    close_targets();
    assert!(r.contains(&format!("cwd\t{}\n", tools.display())), "N-03d: {r}");
}

/// L-04 and L-05 through the real item menu: a user item whose file is gone is marked, and "remove item"
/// takes it out while another user item stays.
#[test]
fn l04_l05_broken_user_item_is_marked_and_removed_through_the_menu() {
    let _one = serial();
    let _desk = Desk::new();
    let setup = Setup::new("l04");
    let docs = setup.root.dir("资料");
    let report = docs.join("报告 2026.txt");
    let other = docs.join("chrome.txt");
    std::fs::write(&report, "x").unwrap();
    std::fs::write(&other, "x").unwrap();
    setup.write_user_data(&user_with(&[(&report, false), (&other, false)]));
    let l = setup.start();
    std::fs::remove_file(&report).unwrap();
    l.summon();
    let s = l.search("报告");
    let s = if s.rows.first().is_some_and(|r| r.broken) { s } else { l.wait("L-04 marked", |s| s.rows.first().is_some_and(|r| r.broken)) };
    assert_eq!(s.names(), vec!["报告 2026.txt"]);
    let items = l.choose("移除条目");
    assert!(items.contains(&"移除条目".to_string()));
    l.wait_shown("L-05 gone", |s| s.rows.is_empty());
    press(VK_ESCAPE);
    l.wait("cleared", |s| s.text.is_empty());
    let s = l.search("chrome");
    assert_eq!(s.names(), vec!["chrome.txt"], "L-05: the other user item stays");
}

/// L-02, L-03 and L-06 through the real item menu and alias prompt, and P-09 (pins survive a restart).
#[test]
fn l02_alias_through_the_menu_survives_a_restart_with_pins() {
    let _one = serial();
    let _desk = Desk::new();
    let setup = Setup::new("l02");
    let exe = setup.root.0.join("Apps").join("Code").join("Code.exe");
    probe_copy(&exe);
    make_lnk(&setup.start_menu.join("Visual Studio Code.lnk"), &exe, "", None);
    let l = setup.start();
    l.summon();
    l.search("vsc");
    l.choose("添加别名…");
    let mut prompt = Default::default();
    assert!(
        wait_until(WAIT, || {
            prompt = find(ft_launcher_win::dialogs::PROMPT_CLASS, "添加别名").unwrap_or_default();
            !prompt.is_invalid() && foreground() == prompt
        }),
        "the alias prompt"
    );
    type_text("编辑器");
    assert!(wait_until(WAIT, || text_of(edit_of(prompt)) == "编辑器"));
    press(VK_RETURN);
    l.wait_shown("prompt closed", |s| s.menu.is_none());
    assert!(wait_until(WAIT, || foreground() == l.hwnd), "back to the launcher");
    l.clear();
    let s = l.search("bjq");
    assert_eq!(s.names(), vec!["Visual Studio Code"], "L-02");
    assert_eq!(s.rows[0].alias, "编辑器", "L-02: the alias shows");
    l.clear();
    let s = l.search("vsc");
    assert_eq!(s.names(), vec!["Visual Studio Code"], "L-03");
    l.choose("固定");
    l.wait_shown("pinned", |s| s.menu.is_none());
    l.quit();

    let l = setup.start();
    l.summon();
    let s = l.state();
    assert_eq!(s.section("Pinned"), vec!["Visual Studio Code"], "P-09");
    let s = l.search("bjq");
    assert_eq!(s.names(), vec!["Visual Studio Code"], "L-06");
    assert_eq!(s.rows[0].alias, "编辑器");
}

/// REQ-58 through the real window menu (Ctrl+M): clearing the usage history empties the recent area.
#[test]
fn clear_history_through_the_window_menu() {
    let _one = serial();
    let _desk = Desk::new();
    let setup = Setup::new("clear");
    let exe = setup.root.0.join("Apps").join("Tool").join("tool.exe");
    probe_copy(&exe);
    make_lnk(&setup.start_menu.join("Tool.lnk"), &exe, "", None);
    let l = setup.start();
    l.summon();
    l.search("tool");
    press(VK_RETURN);
    assert!(wait_until(Duration::from_secs(5), || record(&setup).is_some()));
    close_targets();
    l.summon();
    l.clear();
    l.wait("recent", |s| s.section("Recent") == vec!["Tool"]);
    chord(VK_CONTROL, ft_launcher_win::windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY(u16::from(b'M')));
    let s = l.wait("window menu", |s| s.menu.is_some());
    let menu = s.menu.unwrap();
    assert_eq!(menu, vec!["添加文件…", "添加文件夹…", "清空使用历史"]);
    for _ in 0..3 {
        press(VK_DOWN);
    }
    press(VK_RETURN);
    // 04-preferences' SAFE-404: the choice opens the confirm step, Cancel chosen; only a deliberate move to 清空使用历史
    // and a fresh Enter clear.
    let s = l.wait_step("the confirm step");
    assert_eq!(s.confirm, Some(("clear-usage-history".to_string(), "cancel".to_string())));
    press(VK_DOWN);
    l.wait("Proceed selected", |s| s.confirm.as_ref().is_some_and(|c| c.1 == "proceed"));
    press(VK_RETURN);
    l.wait_shown("REQ-58 recent empty", |s| s.menu.is_none() && s.section("Recent").is_empty());
}

/// 04-preferences' SAFE-404: with the window menu's confirm step showing, Enter on the default (取消) and Escape each
/// leave the recents and the learned data untouched.
#[test]
fn clear_history_through_the_window_menu_cancelled_keeps_usage() {
    let _one = serial();
    let _desk = Desk::new();
    let setup = Setup::new("clear-cancel");
    let exe = setup.root.0.join("Apps").join("Tool").join("tool.exe");
    probe_copy(&exe);
    make_lnk(&setup.start_menu.join("Tool.lnk"), &exe, "", None);
    let l = setup.start();
    l.summon();
    l.search("tool");
    // Enter only once Tool is the selected row and the input window is in front.
    l.wait("Tool selected", |s| matches!(&s.pick, Some((list, i)) if list == "row" && s.rows.get(*i).is_some_and(|r| r.name == "Tool")));
    assert!(wait_until(WAIT, || foreground() == l.hwnd), "the input window in front before Enter; {}", desk_report());
    press(VK_RETURN);
    assert!(wait_until(Duration::from_secs(5), || record(&setup).is_some()));
    close_targets();
    let m = ft_launcher_win::windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY(u16::from(b'M'));
    // The launch hid the window; Enter on 取消 leaves it shown, the next round starts from there.
    l.summon();
    for (k, what) in [(VK_RETURN, "Enter on 取消"), (VK_ESCAPE, "Escape")] {
        l.clear();
        l.wait("recent", |s| s.section("Recent") == vec!["Tool"]);
        chord(VK_CONTROL, m);
        l.wait("window menu", |s| s.menu.is_some());
        for _ in 0..3 {
            press(VK_DOWN);
        }
        press(VK_RETURN);
        let s = l.wait_step("the confirm step");
        assert_eq!(s.confirm, Some(("clear-usage-history".to_string(), "cancel".to_string())), "{what}");
        press(k);
        l.wait("the step closed", |s| s.confirm.is_none());
        if k == VK_ESCAPE {
            // Escape on the empty input hides the window (REQ-04), as it does without a step.
            l.wait_hidden("Escape hides");
            l.summon();
        }
        l.clear();
        let s = l.wait_shown("recents kept", |s| s.confirm.is_none() && !s.section("Recent").is_empty());
        assert_eq!(s.section("Recent"), vec!["Tool"], "{what}: the recent stays");
    }
    l.quit();
    let text = std::fs::read_to_string(setup.data.join(ft_launcher_core::persist::USER_DATA_FILE)).expect("userdata.json");
    let u = ft_launcher_core::persist::decode_user_data(&text).expect("userdata.json decodes");
    assert_eq!(u.recents.len(), 1, "the recent stays: {:?}", u.recents);
    assert!(!u.history.totals.is_empty(), "the learned totals stay");
    assert!(u.history.by_query.contains_key("tool"), "what `tool` learned stays: {:?}", u.history.by_query.keys().collect::<Vec<_>>());
}

/// REQ-71: a click on a row opens it, as Enter does.
#[test]
fn a_click_on_a_row_opens_it() {
    let _one = serial();
    let _desk = Desk::new();
    let setup = Setup::new("click");
    let exe = setup.root.0.join("Apps").join("Tool").join("tool.exe");
    probe_copy(&exe);
    make_lnk(&setup.start_menu.join("Tool.lnk"), &exe, "", None);
    let l = setup.start();
    l.summon();
    l.search("tool");
    let dpi = ft_launcher_win::monitors::enumerate().infos[0].dpi;
    click_client(l.hwnd, dpi.px(200), dpi.px(56 + 22), false);
    l.wait_hidden("hidden");
    assert!(wait_until(Duration::from_secs(5), || record(&setup).is_some()), "the row opened");
    close_targets();
}

/// U-05 with the packaged apps on: the window can be summoned and typed into right after start; entries
/// found once their source is ready.
#[test]
fn u05_summon_and_type_right_after_start() {
    let _one = serial();
    let _desk = Desk::new();
    let mut setup = Setup::new("u05");
    setup.packaged = true;
    let exe = setup.root.0.join("Apps").join("Tool").join("tool.exe");
    probe_copy(&exe);
    make_lnk(&setup.start_menu.join("Tool.lnk"), &exe, "", None);
    let t = Instant::now();
    let l = setup.launch();
    hotkey();
    l.wait_shown("U-05 summoned", |_| true);
    println!("U-05: shown {:?} after start", t.elapsed());
    type_text("tool");
    l.wait("U-05: found", |s| s.text == "tool" && s.names().contains(&"Tool"));
    com();
    let calc = ft_launcher_win::sources::display_name(&ft_launcher_win::sources::app_parsing_name("Microsoft.WindowsCalculator_8wekyb3d8bbwe!App")).unwrap();
    press(VK_ESCAPE);
    type_text(&calc.to_lowercase());
    l.wait_for(Duration::from_secs(10), "U-05: the packaged app is found once ready", |s| s.names().contains(&calc.as_str()));
}

/// PERF-08: 20 characters typed in one burst are all taken, the final view is for the whole input, and it
/// arrives within the PERF-02 limit of the last character.
#[test]
fn perf08_twenty_fast_characters() {
    let _one = serial();
    let desk = Desk::new();
    let setup = Setup::new("perf08");
    let exe = setup.root.0.join("Apps").join("Tool").join("tool.exe");
    probe_copy(&exe);
    make_lnk(&setup.start_menu.join("abcdefghij klmnopqrst.lnk"), &exe, "", None);
    let l = setup.start();
    l.summon();
    let q = "abcdefghij klmnopqrs";
    assert_eq!(q.chars().count(), 20);
    type_burst(q);
    let t = Instant::now();
    let mut s = None;
    while t.elapsed() < WAIT {
        s = l.try_state().filter(|s| s.text == q && s.names() == vec!["abcdefghij klmnopqrst"]);
        if s.is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    let took = t.elapsed();
    let last = l.try_state();
    assert!(s.is_some(), "PERF-08: every character taken and the view for the whole input; last state {last:#?}");
    assert!(took <= TENTH, "PERF-08: the update after the last character took {took:?}");
    assert_eq!(text_of(l.edit()), q);
    assert_eq!(desk.editor_text(), "", "PERF-08: nothing went to the editor");
}

/// 02-clipboard phase 6b: the history mode shown. Each history test saves the operator's clipboard text first and
/// puts it back last (plan 4.1); its own copies are made by this test process into the kit's temporary data
/// folder. The take, pin, delete and the menus are phase 6c's: the vectors that end in a take run up to it, as
/// each test says.
mod history {
    use super::*;
    use ft_launcher_win::app::{WM_TEST_FRONT, WM_TEST_HOLD};
    use ft_launcher_win::windows::Win32::Foundation::HWND;
    use ft_launcher_win::windows::Win32::UI::Input::KeyboardAndMouse::{VK_TAB, VK_UP};

    fn value(h: HWND) -> Option<isize> {
        Some(h.0 as isize)
    }

    /// Starts the program and gives its clipboard thread time to begin listening; nothing on the clipboard at
    /// start is collected (the engine's rule).
    fn start(setup: &Setup) -> Launcher {
        let l = setup.start();
        std::thread::sleep(Duration::from_millis(400));
        l
    }

    /// Copies these texts, oldest first, as another program would.
    fn copy_all(texts: &[&str]) {
        for t in texts {
            copy_text(t);
        }
    }

    fn row_texts(s: &State) -> Vec<&str> {
        s.hrows.iter().map(|r| r.text.as_str()).collect()
    }

    /// A second editor left of the history window, which is centred, and below the desk's editor.
    fn second_editor() -> Editor {
        Editor::new("e2", 20, 330)
    }

    /// What the memory probe of the test build (`WM_MEMPROBE`) reports: the private bytes, and the sizes of the
    /// private regions outside the heaps, stacks and images (where a picture the renderer keeps would be), largest
    /// first.
    struct Probe {
        private: usize,
        others: Vec<usize>,
    }

    fn probe(l: &Launcher, setup: &Setup) -> Probe {
        let file = setup.data.join("memprobe.txt");
        let _ = std::fs::remove_file(&file);
        send_to(l.hwnd, ft_launcher_win::memprobe::WM_MEMPROBE, 0);
        let text = std::fs::read_to_string(&file).expect("the probe's report");
        let second = |rest: &str| rest.split(' ').nth(1).and_then(|n| n.parse().ok());
        let private = text.lines().find_map(|line| line.strip_prefix("private ").and_then(second)).expect("private bytes");
        let mut others: Vec<usize> = text.lines().filter_map(|line| line.strip_prefix("other ").and_then(second)).collect();
        others.sort_unstable_by(|a, b| b.cmp(a));
        Probe { private, others }
    }

    fn memprobe(l: &Launcher, setup: &Setup) -> Vec<usize> {
        probe(l, setup).others
    }

    fn log_of(setup: &Setup) -> String {
        std::fs::read_to_string(setup.data.join("launcher.log")).unwrap_or_default()
    }

    /// CW-01 and CW-02: the first keys after the hotkey reach the search box; the hotkey again hides it and the
    /// editor, the origin, has the focus again; the clipboard is unchanged.
    #[test]
    fn cw_01_cw_02_the_history_takes_the_first_keys_and_the_hotkey_toggles_back() {
        let _one = serial();
        let _clip = Clipboard::save();
        let desk = Desk::new();
        let setup = Setup::new("cw01");
        let l = start(&setup);
        copy_text("cw01 seed");
        desk.focus_editor();
        history_hotkey_then_text("abc");
        let s = l.wait_shown("CW-01 text", |s| s.mode == "history" && s.htext == "abc");
        assert_eq!(text_of(l.edit()), "abc", "CW-01: the search box");
        assert_eq!(desk.editor_text(), "", "CW-01: the editor got none of the characters");
        assert_eq!(s.origin, value(desk.editor), "CW-01: the origin is the editor");
        let before = clipboard_units();
        history_hotkey();
        l.wait_hidden("CW-02 hidden");
        assert!(wait_until(WAIT, || foreground() == desk.editor), "CW-02: the editor has the focus again; {}", desk_report());
        assert_eq!(l.state().mode, "hidden");
        assert_eq!(clipboard_units(), before, "CW-02: the clipboard is unchanged");
    }

    /// CW-03: Esc clears the box first, then hides.
    #[test]
    fn cw_03_escape_clears_then_hides() {
        let _one = serial();
        let _clip = Clipboard::save();
        let desk = Desk::new();
        let setup = Setup::new("cw03");
        let l = start(&setup);
        l.history();
        type_text("abc");
        l.wait("CW-03 typed", |s| s.htext == "abc");
        press(VK_ESCAPE);
        l.wait("CW-03 cleared", |s| s.htext.is_empty());
        assert!(l.shown(), "CW-03: still shown after the first Esc");
        press(VK_ESCAPE);
        l.wait_hidden("CW-03 hidden");
        assert!(wait_until(WAIT, || foreground() == desk.editor), "CW-03: back to the editor");
    }

    /// CW-04: a click elsewhere hides it; the clipboard is unchanged.
    #[test]
    fn cw_04_a_click_elsewhere_hides() {
        let _one = serial();
        let _clip = Clipboard::save();
        let desk = Desk::new();
        let setup = Setup::new("cw04");
        let l = start(&setup);
        copy_text("cw04 seed");
        l.history();
        let before = clipboard_units();
        click_client(desk.editor, 200, 100, false);
        l.wait_hidden("CW-04 hidden");
        assert_eq!(clipboard_units(), before, "CW-04: the clipboard is unchanged");
    }

    /// CW-05 (REQ-250): each summon starts with an empty box, 全部 and the first row.
    #[test]
    fn cw_05_each_summon_starts_empty_on_all_with_the_first_row() {
        let _one = serial();
        let _clip = Clipboard::save();
        let _desk = Desk::new();
        let setup = Setup::new("cw05");
        let l = start(&setup);
        copy_all(&["abc one", "abc two", "other"]);
        l.history();
        l.wait("CW-05 three rows", |s| s.hrows.len() == 3);
        type_text("abc");
        l.wait("CW-05 searched", |s| s.htext == "abc" && s.hrows.len() == 2);
        press(VK_TAB);
        press(VK_TAB);
        l.wait("CW-05 filter 图片", |s| s.hfilter == "Image");
        history_hotkey();
        l.wait_hidden("CW-05 hidden");
        l.history();
        let s = l.wait("CW-05 fresh", |s| s.htext.is_empty() && s.hfilter == "All" && s.hrows.len() == 3);
        assert_eq!(s.hselected, Some(0), "CW-05: the first row");
        assert_eq!(text_of(l.edit()), "");
    }

    /// CW-06 up to the take (the take is phase 6c's): from the input window to the history in one step, the
    /// origin still the editor.
    #[test]
    fn cw_06_from_the_input_window_to_the_history_the_origin_is_the_editor() {
        let _one = serial();
        let _clip = Clipboard::save();
        let desk = Desk::new();
        let setup = Setup::new("cw06");
        let l = start(&setup);
        copy_text("hello");
        l.summon();
        history_hotkey();
        let s = l.wait_shown("CW-06 the history", |s| s.mode == "history" && s.hrows.len() == 1);
        assert_eq!(s.origin, value(desk.editor), "CW-06: the origin is the editor, not the input window");
        assert_eq!(row_texts(&s), vec!["hello"]);
        assert!(wait_until(WAIT, || foreground() == l.hwnd), "CW-06: the history in front");
    }

    /// CW-07 (REQ-254): no taskbar button and no Alt+Tab entry while the history is shown.
    #[test]
    fn cw_07_no_taskbar_button_and_no_alt_tab_entry() {
        let _one = serial();
        let _clip = Clipboard::save();
        let _desk = Desk::new();
        let setup = Setup::new("cw07");
        let l = start(&setup);
        l.history();
        // SAFETY: plain query.
        let ex = unsafe { GetWindowLongPtrW(l.hwnd, GWL_EXSTYLE) } as u32;
        assert_ne!(ex & WS_EX_TOOLWINDOW.0, 0, "CW-07: a tool window");
        assert_eq!(ex & WS_EX_APPWINDOW.0, 0, "CW-07: not an app window");
    }

    /// CW-08 (REQ-256): an empty history shows its empty state.
    #[test]
    fn cw_08_an_empty_history_shows_its_empty_state() {
        let _one = serial();
        let _clip = Clipboard::save();
        let _desk = Desk::new();
        let setup = Setup::new("cw08");
        let l = start(&setup);
        l.history();
        let s = l.wait("CW-08 empty", |s| s.hstatus.is_some());
        assert_eq!(s.hstatus.as_deref(), Some("剪贴板历史为空"));
        assert!(s.hrows.is_empty());
    }

    /// CW-09 (REQ-249): the history hotkey is taken; the program starts and says so.
    #[test]
    fn cw_09_a_taken_history_hotkey_is_reported() {
        let _one = serial();
        let _desk = Desk::new();
        // SAFETY: a thread hotkey of this test process, released below.
        let taken = unsafe { RegisterHotKey(None, 0x3F01, MOD_CONTROL | MOD_ALT | MOD_SHIFT, 0x7A) }.is_ok();
        assert!(taken, "the test could take the history hotkey first");
        let setup = Setup::new("cw09");
        let mut l = setup.start();
        let s = l.wait("CW-09 notice", |s| s.notice.is_some());
        // SAFETY: releasing the hotkey taken above.
        unsafe {
            let _ = UnregisterHotKey(None, 0x3F01);
        }
        let notice = s.notice.unwrap();
        assert!(notice.contains("Ctrl+Alt+Shift+F11") && notice.contains("剪贴板历史"), "CW-09: {notice}");
        assert!(wait_until(WAIT, || l.notice_shown()), "CW-09: the notice is on screen");
        assert!(l.alive(), "CW-09: the program keeps running");
    }

    /// CW-10 (REQ-258): a copy while shown puts the new item first and keeps the highlight on the same item.
    #[test]
    fn cw_10_a_copy_while_shown_keeps_the_highlighted_item() {
        let _one = serial();
        let _clip = Clipboard::save();
        let _desk = Desk::new();
        let setup = Setup::new("cw10");
        let l = start(&setup);
        copy_all(&["one", "two", "three", "four", "five"]);
        l.history();
        l.wait("CW-10 five rows", |s| s.hrows.len() == 5);
        press(VK_DOWN);
        press(VK_DOWN);
        let s = l.wait("CW-10 third", |s| s.hselected == Some(2));
        assert_eq!(s.hrows[2].text, "three");
        copy_text("six");
        let s = l.wait("CW-10 six rows", |s| s.hrows.len() == 6);
        assert_eq!(s.hrows[0].text, "six", "CW-10: the new item first");
        assert_eq!(s.hselected, Some(3), "CW-10: the same item, now the fourth row");
        assert_eq!(s.hrows[3].text, "three");
        assert!(l.shown());
    }

    /// CW-11 (REQ-263): the preview counts code points.
    #[test]
    fn cw_11_the_preview_counts_code_points() {
        let _one = serial();
        let _clip = Clipboard::save();
        let _desk = Desk::new();
        let setup = Setup::new("cw11");
        let l = start(&setup);
        copy_text("甲\u{20000}\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}");
        l.history();
        let s = l.wait("CW-11 preview", |s| s.hpreview.as_deref().is_some_and(|p| p.contains("\tlines\t")));
        let p = s.hpreview.unwrap();
        assert!(p.contains("  ·  7 个字符"), "CW-11: {p}");
    }

    /// CW-12 up to the take (the take is phase 6c's): shown without the focus with E2 in front, the hotkey
    /// brings the history back as it was, the next character reaches it, and E2 becomes the origin. The history
    /// is kept shown without the focus by the test build's hold message, then a click on E2.
    #[test]
    fn cw_12_the_history_without_the_focus_comes_back_and_takes_e2_as_origin() {
        let _one = serial();
        let _clip = Clipboard::save();
        let desk = Desk::new();
        let e2 = second_editor();
        let setup = Setup::new("cw12");
        let l = start(&setup);
        copy_text("hello");
        desk.focus_editor();
        l.history();
        type_text("he");
        let s = l.wait("CW-12 typed", |s| s.htext == "he" && s.hrows.len() == 1);
        assert_eq!(s.origin, value(desk.editor), "CW-12: E1 is the origin at first");
        assert_eq!(send_to(l.hwnd, WM_TEST_HOLD, 0), 1);
        click_client(e2.hwnd, 200, 100, false);
        assert!(wait_until(WAIT, || foreground() == e2.hwnd), "CW-12: E2 in front; {}", desk_report());
        assert!(l.shown(), "CW-12: the history stays shown without the focus");
        history_hotkey_then_text("l");
        let s = l.wait_shown("CW-12 back", |s| s.htext == "hel");
        assert!(wait_until(WAIT, || foreground() == l.hwnd), "CW-12: the history in front again");
        assert_eq!(e2.text(), "", "CW-12: the l did not reach E2");
        assert_eq!(desk.editor_text(), "");
        assert_eq!(row_texts(&s), vec!["hello"], "CW-12: the list is kept");
        assert_eq!(s.origin, value(e2.hwnd), "CW-12: E2 is the origin now");
    }

    /// CW-13 up to the take (the take and REQ-282's notice are phase 6c's): with a window of FinalTools in front,
    /// the hotkey brings the history back and there is no origin any more. The window of FinalTools is the test
    /// build's front window.
    #[test]
    fn cw_13_with_a_window_of_finaltools_in_front_the_history_comes_back_without_an_origin() {
        let _one = serial();
        let _clip = Clipboard::save();
        let desk = Desk::new();
        let setup = Setup::new("cw13");
        let l = start(&setup);
        copy_text("hello");
        desk.focus_editor();
        let s = l.history();
        assert_eq!(s.origin, value(desk.editor));
        assert_eq!(send_to(l.hwnd, WM_TEST_FRONT, 0), 1);
        assert!(wait_until(WAIT, || class_of(foreground()) == "FinalTools.TestFront"), "CW-13: our own window in front; {}", desk_report());
        assert!(l.shown(), "CW-13: the history stays shown");
        history_hotkey();
        assert!(wait_until(WAIT, || foreground() == l.hwnd), "CW-13: the history has the focus again");
        let s = l.wait_shown("CW-13 no origin", |s| s.origin.is_none());
        assert_eq!(s.mode, "history");
        send_to(l.hwnd, WM_TEST_FRONT, 1);
        press(VK_ESCAPE);
        l.wait_hidden("CW-13 hidden");
        assert_eq!(desk.editor_text(), "", "CW-13: E1's document is unchanged");
    }

    /// CW-14 (REQ-255, WIN-204): the input window shown with `abc`, the gate refusing: the history hotkey
    /// switches nothing and the next key reaches the input box. The gate is the test build's gate file.
    #[test]
    fn cw_14_a_refused_switch_leaves_the_input_window_as_it_is() {
        let _one = serial();
        let _clip = Clipboard::save();
        let _desk = Desk::new();
        let setup = Setup::new("cw14");
        let l = start(&setup);
        l.summon();
        l.search("abc");
        std::fs::write(&setup.gate, "").unwrap();
        history_hotkey_then_text("d");
        let s = l.wait_shown("CW-14 abcd", |s| s.text == "abcd");
        std::fs::remove_file(&setup.gate).unwrap();
        assert_eq!(s.mode, "launcher", "CW-14: the history did not appear");
        assert_eq!(foreground(), l.hwnd, "CW-14: the focus stayed");
    }

    /// The code owner's ruling of 2026-12-06, the mirror of CW-14: the history shown with `ab`, the gate
    /// refusing: the launcher's hotkey switches nothing and the next key reaches the search box.
    #[test]
    fn owners_ruling_2026_12_06_a_refused_switch_leaves_the_history_as_it_is() {
        let _one = serial();
        let _clip = Clipboard::save();
        let _desk = Desk::new();
        let setup = Setup::new("mirror");
        let l = start(&setup);
        l.history();
        type_text("ab");
        l.wait("typed", |s| s.htext == "ab");
        std::fs::write(&setup.gate, "").unwrap();
        hotkey_then_text(FIRST_KEY_GAP, "c");
        let s = l.wait_shown("abc", |s| s.htext == "abc");
        std::fs::remove_file(&setup.gate).unwrap();
        assert_eq!(s.mode, "history", "the input window did not appear");
        assert_eq!(foreground(), l.hwnd);
    }

    /// The code owner's ruling of 2026-12-06: the history shown without the focus, the gate refusing: its hotkey
    /// leaves it where it is, behind E2, with the origin it had.
    #[test]
    fn owners_ruling_2026_12_06_a_refused_refocus_leaves_the_history_where_it_is() {
        let _one = serial();
        let _clip = Clipboard::save();
        let desk = Desk::new();
        let e2 = second_editor();
        let setup = Setup::new("refocus");
        let l = start(&setup);
        desk.focus_editor();
        l.history();
        type_text("x");
        l.wait("typed", |s| s.htext == "x");
        assert_eq!(send_to(l.hwnd, WM_TEST_HOLD, 0), 1);
        click_client(e2.hwnd, 200, 100, false);
        assert!(wait_until(WAIT, || foreground() == e2.hwnd), "E2 in front");
        std::fs::write(&setup.gate, "").unwrap();
        history_hotkey();
        std::thread::sleep(Duration::from_millis(500));
        std::fs::remove_file(&setup.gate).unwrap();
        assert_eq!(foreground(), e2.hwnd, "not brought to the front");
        let s = l.state();
        assert!(l.shown() && s.mode == "history" && s.htext == "x", "left as it was");
        assert_eq!(s.origin, value(desk.editor), "the origin is unchanged");
        assert_eq!(e2.text(), "");
    }

    /// REQ-249, the code owner's ruling of 2026-12-06: equal hotkeys at start; the launcher keeps its hotkey, the
    /// history's is not registered, and the user is told to change it.
    #[test]
    fn req_249_owners_ruling_2026_12_06_equal_hotkeys_at_start_the_launcher_keeps_its_hotkey() {
        let _one = serial();
        let _clip = Clipboard::save();
        let _desk = Desk::new();
        let mut setup = Setup::new("equal");
        setup.history_hotkey = HOTKEY;
        let l = start(&setup);
        let s = l.wait("notice", |s| s.notice.is_some());
        let notice = s.notice.unwrap();
        assert!(notice.contains("相同") && notice.contains("Ctrl+Alt+Shift+F9"), "{notice}");
        let s = l.summon();
        assert_eq!(s.mode, "launcher", "the hotkey summons the input window");
        assert!(
            wait_until(WAIT, || log_of(&setup).contains("equals the launcher's; not registered")),
            "the history hotkey is not registered"
        );
    }

    /// CN-01 to CN-06 (REQ-273, REQ-274): the highlight moves, wraps and goes to the first row of a new result;
    /// typing after an arrow goes to the box; a click on a row highlights it and the preview shows it.
    #[test]
    fn cn_01_to_cn_06_the_highlight_moves_wraps_and_follows_the_list() {
        let _one = serial();
        let _clip = Clipboard::save();
        let _desk = Desk::new();
        let setup = Setup::new("cn");
        let l = start(&setup);
        copy_all(&["e five", "d four", "c three", "b two", "a one"]);
        l.history();
        l.wait("five rows", |s| s.hrows.len() == 5 && s.hselected == Some(0));
        press(VK_DOWN);
        l.wait("CN-01", |s| s.hselected == Some(1));
        for _ in 0..3 {
            press(VK_DOWN);
        }
        l.wait("on 5", |s| s.hselected == Some(4));
        press(VK_DOWN);
        l.wait("CN-02 wraps to 1", |s| s.hselected == Some(0));
        press(VK_UP);
        l.wait("CN-03 wraps to 5", |s| s.hselected == Some(4));
        press(VK_UP);
        press(VK_UP);
        l.wait("on 3", |s| s.hselected == Some(2));
        type_text("o");
        let s = l.wait("CN-04 the first of the new result", |s| s.htext == "o" && s.hrows.len() == 3);
        assert_eq!(s.hselected, Some(0), "CN-04");
        press(VK_ESCAPE);
        l.wait("cleared", |s| s.htext.is_empty() && s.hrows.len() == 5);
        press(VK_DOWN);
        type_text("x");
        l.wait("CN-05 x in the box", |s| s.htext == "x");
        press(VK_ESCAPE);
        let s = l.wait("cleared again", |s| s.htext.is_empty() && s.hrows.len() == 5 && s.hselected == Some(0));
        let before = clipboard_units();
        // CN-06: a click on the fourth row.
        let dpi = ft_launcher_win::monitors::enumerate().infos[s.hplace[0] as usize].dpi;
        click_client(l.hwnd, dpi.px(120), dpi.px(56 + 3 * 44 + 22), false);
        let s = l.wait("CN-06 the fourth", |s| s.hselected == Some(3));
        assert_eq!(s.hrows[3].text, "d four");
        l.wait("CN-06 the preview", |s| s.hpreview.as_deref().is_some_and(|p| p.ends_with("\td four")));
        assert!(l.shown(), "CN-06: still shown");
        assert_eq!(clipboard_units(), before, "CN-06: the clipboard is unchanged");
    }

    /// CK-17 (REQ-216, REQ-245, REQ-262): a file list with a path gone at copy time: the row counts one file, the
    /// preview marks the gone path and says nothing of its kind.
    #[test]
    fn ck_17_a_path_gone_at_copy_time_is_marked_gone_and_not_counted() {
        let _one = serial();
        let _clip = Clipboard::save();
        let _desk = Desk::new();
        let setup = Setup::new("ck17");
        let l = start(&setup);
        let dir = setup.root.dir("t");
        let a = dir.join("a.txt");
        std::fs::write(&a, "a").unwrap();
        let none = dir.join("none.txt");
        copy_files(&[&a.display().to_string(), &none.display().to_string()]);
        l.history();
        let s = l.wait("CK-17 row", |s| s.hrows.len() == 1);
        assert_eq!(s.hrows[0].kind, "文件");
        assert_eq!(s.hrows[0].text, "a.txt  等 2 项：1 个文件", "CK-17: the summary");
        let s = l.wait("CK-17 preview", |s| s.hpreview.as_deref().is_some_and(|p| p.contains("\tlines\t")));
        let p = s.hpreview.unwrap();
        assert!(p.contains(&format!("{}（文件）", a.display())), "CK-17: a.txt is a file: {p}");
        assert!(p.contains(&format!("{}（已失效）", none.display())), "CK-17: none.txt gone, no kind: {p}");
    }

    /// CQ-20, CQ-26, CQ-27, CQ-31 and CQ-32 on the real window (a smoke test; the matcher's own vectors are pure
    /// tests).
    #[test]
    fn cq_20_26_27_31_32_rows_show_their_hits() {
        let _one = serial();
        let _clip = Clipboard::save();
        let _desk = Desk::new();
        let setup = Setup::new("cq");
        let l = start(&setup);
        let dir = setup.root.dir("q");
        let zb = dir.join("周报.xlsx");
        std::fs::write(&zb, "x").unwrap();
        let readme = dir.join("readme.md");
        let a1 = dir.join("alpha-1.txt");
        let a2 = dir.join("alpha-2.txt");
        for f in [&readme, &a1, &a2] {
            std::fs::write(f, "x").unwrap();
        }
        copy_text("微信");
        copy_files(&[&zb.display().to_string()]);
        copy_text(&format!("{}needle", "甲".repeat(500)));
        copy_files(&[&readme.display().to_string(), &a1.display().to_string(), &a2.display().to_string()]);
        let drive = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
        copy_files(&[&format!("{drive}\\")]);
        copy_files(&["\\\\server\\share\\"]);
        l.history();
        let s = l.wait("all rows", |s| s.hrows.len() == 6 && s.hrows.iter().all(|r| !r.text.is_empty()));
        assert!(row_texts(&s).iter().any(|t| t.starts_with(&format!("{drive}\\"))), "CQ-32: {:?}", row_texts(&s));
        assert!(row_texts(&s).contains(&"\\\\server\\share"), "CQ-32: {:?}", row_texts(&s));
        // CQ-20: the fragment with needle, marked.
        let s = l.history_search("needle");
        assert_eq!(s.hrows.len(), 1);
        let r = &s.hrows[0];
        assert!(r.text.starts_with('…') && r.text.contains("needle"), "CQ-20: {}", r.text);
        let at = r.text.chars().position(|c| c == 'n').unwrap() as u32;
        assert_eq!(r.marks, (at..at + 6).collect::<Vec<_>>(), "CQ-20 marks");
        press(VK_ESCAPE);
        // CQ-26: 微信 by its initials.
        let s = l.history_search("wx");
        let r = s.hrows.iter().find(|r| r.text == "微信").expect("CQ-26 hit");
        assert_eq!(r.marks, vec![0, 1], "CQ-26 marks");
        press(VK_ESCAPE);
        // CQ-27: 周报.xlsx.
        let s = l.history_search("zb");
        let r = s.hrows.iter().find(|r| r.text.starts_with("周报.xlsx")).expect("CQ-27 hit");
        assert_eq!(r.marks, vec![0, 1], "CQ-27 marks");
        press(VK_ESCAPE);
        // CQ-31: the first name that hits.
        let s = l.history_search("alpha");
        assert_eq!(s.hrows.len(), 1);
        assert!(s.hrows[0].text.starts_with("alpha-1.txt"), "CQ-31: {}", s.hrows[0].text);
        assert_eq!(s.hrows[0].marks, vec![0, 1, 2, 3, 4], "CQ-31 marks");
        press(VK_ESCAPE);
        // CQ-32: the drive and the share each hit by their own query only.
        let s = l.history_search(&format!("{}\\", drive.to_lowercase()));
        assert_eq!(s.hrows.len(), 1, "CQ-32 drive: {:?}", row_texts(&s));
        assert!(s.hrows[0].text.starts_with(&format!("{drive}\\")));
        press(VK_ESCAPE);
        let s = l.history_search("share");
        assert_eq!(row_texts(&s), vec!["\\\\server\\share"], "CQ-32 share");
    }

    /// CK-04 shown (REQ-261, REQ-263): a 640 × 480 picture is an image row in the normal zone with a thumbnail;
    /// the preview shows the picture fitted into the pane and gives its size.
    #[test]
    fn ck_04_a_picture_row_has_a_thumbnail_and_the_preview_shows_it() {
        let _one = serial();
        let _clip = Clipboard::save();
        let _desk = Desk::new();
        let setup = Setup::new("ck04");
        let l = start(&setup);
        copy_picture(640, 480, 7);
        assert_eq!(clipboard_text(), None, "the copy has no text");
        l.history();
        let s = l.wait("CK-04 row", |s| s.hrows.len() == 1 && s.hrows[0].thumb);
        assert_eq!((s.hrows[0].kind.as_str(), s.hrows[0].zone.as_str()), ("图片", "Normal"));
        let s = l.wait("CK-04 preview", |s| s.hpreview.as_deref().is_some_and(|p| p.contains("\tpicture\t")));
        let p = s.hpreview.unwrap();
        assert!(p.contains("640 × 480"), "CK-04: the size: {p}");
        let f: Vec<&str> = p.split('\t').collect();
        let (w, h): (u32, u32) = (f[3].parse().unwrap(), f[4].parse().unwrap());
        assert!(w <= 640 && h <= 480 && w > 0 && (w * 480).abs_diff(h * 640) <= 640, "fitted with its aspect: {w} × {h}");
    }

    /// CR-06 (REQ-202, REQ-259): the source application is the one in front at the copy.
    #[test]
    fn cr_06_the_row_shows_the_application_in_front_at_the_copy() {
        let _one = serial();
        let _clip = Clipboard::save();
        let desk = Desk::new();
        let setup = Setup::new("cr06");
        let l = start(&setup);
        desk.focus_editor();
        copy_text("from-a");
        l.history();
        let s = l.wait("CR-06 row", |s| s.hrows.len() == 1);
        assert!(s.hrows[0].source.contains("ft-probe"), "CR-06: {:?}", s.hrows[0].source);
    }

    /// D-01 for the history window (WIN-201): inside the work area of the monitor under the pointer, centred, its
    /// width 760 logical units at the monitor's scale.
    #[test]
    fn d01_history_pointer_monitor_placement() {
        let _one = serial();
        let _clip = Clipboard::save();
        let _desk = Desk::new();
        let setup = Setup::new("hd01");
        let l = start(&setup);
        l.history();
        let rc = rect_of(l.hwnd);
        let mons = ft_launcher_win::monitors::enumerate();
        let at = mons.place_input(ft_launcher_win::monitors::Monitors::pointer_now());
        let m = &mons.infos[at.pointer_monitor];
        let w = &m.work;
        assert!(rc.left >= w.left && rc.top >= w.top && rc.right <= w.right && rc.bottom <= w.bottom, "D-01 inside the work area: {rc:?} {w:?}");
        assert!(((rc.left + rc.right) - (w.left + w.right)).abs() <= 2, "D-01 centred");
        assert_eq!(rc.right - rc.left, m.dpi.px(760).min(w.width()), "W x scale");
    }

    /// D-06 and REQ-257 for the history window: never dragged it is centred on the primary monitor; it comes
    /// back where it was dropped; the input window's place is its own.
    #[test]
    fn d06_history_remembers_its_own_position() {
        let _one = serial();
        let _clip = Clipboard::save();
        let _desk = Desk::new();
        let mons = ft_launcher_win::monitors::enumerate();
        let m = *mons.infos.iter().find(|m| m.primary).unwrap();
        let mut setup = Setup::new("hd06");
        setup.settings.summon_position = SummonPosition::Remembered;
        let l = start(&setup);
        l.summon();
        let launcher = rect_of(l.hwnd);
        press(VK_ESCAPE);
        l.wait_hidden("launcher hidden");
        l.history();
        let before = rect_of(l.hwnd);
        let w = m.work;
        assert!(((before.left + before.right) - (w.left + w.right)).abs() <= 2, "never dragged: centred on the primary monitor: {before:?}");
        drag(before.left + m.dpi.px(6), before.top + m.dpi.px(30), -200, 60);
        let after = l.wait("dragged", |s| s.hplace.get(1).is_some_and(|x| *x != before.left));
        assert_eq!((after.hplace[1], after.hplace[2]), (before.left - 200, before.top + 60));
        press(VK_ESCAPE);
        l.wait_hidden("history hidden");
        l.history();
        let again = rect_of(l.hwnd);
        assert_eq!((again.left, again.top), (before.left - 200, before.top + 60), "D-06: the same place");
        press(VK_ESCAPE);
        l.wait_hidden("hidden");
        l.summon();
        let launcher_again = rect_of(l.hwnd);
        assert_eq!((launcher_again.left, launcher_again.top), (launcher.left, launcher.top), "the input window's place is its own");
    }

    /// CM-05 and WIN-203 on one monitor: a work area smaller than the window. The window shrinks to fit inside it
    /// and drops the preview, and the list can still be browsed and searched (the take is phase 6c's). The small
    /// work area is the test build's cut of every work area to 500 × 300 pixels.
    #[test]
    fn cm_05_a_small_work_area_shrinks_the_history_window() {
        let _one = serial();
        let _clip = Clipboard::save();
        let _desk = Desk::new();
        let mut setup = Setup::new("cm05");
        setup.work_area = Some((500, 300));
        let l = start(&setup);
        copy_all(&["test", "other one", "other two"]);
        let s = l.history();
        let rc = rect_of(l.hwnd);
        let mons = ft_launcher_win::monitors::enumerate();
        let m = &mons.infos[s.hplace[0] as usize];
        let (right, bottom) = ((m.work.left + 500).min(m.work.right), (m.work.top + 300).min(m.work.bottom));
        assert!(rc.left >= m.work.left && rc.top >= m.work.top && rc.right <= right && rc.bottom <= bottom, "CM-05 inside: {rc:?}");
        let s = l.wait("rows", |s| s.hrows.len() == 3);
        assert_eq!(s.hplace[6], 0, "WIN-203: no preview pane");
        assert!(s.hplace[5] < 9, "WIN-203: fewer rows");
        press(VK_DOWN);
        l.wait("browsed", |s| s.hselected == Some(1));
        let s = l.history_search("test");
        assert_eq!(row_texts(&s), vec!["test"]);
    }

    /// Twelve texts for the memory vectors: Chinese and Latin, short and long, and one of 40 lines for the preview.
    fn twelve_texts() -> Vec<String> {
        let long = (1..=40).map(|k| format!("第{k}行：会议纪要与记事本 line {k} of the preview\n")).collect::<Vec<_>>().concat();
        let mut v: Vec<String> = [
            "微信",
            "https://example.com/a/very/long/path/of/a/link?with=query&and=more",
            "会议纪要：下周二上午十点，三楼会议室",
            "cargo test --workspace",
            "网易云音乐 每日推荐",
            "Quarterly report, final draft",
            "银行客户端的转账说明与注意事项",
            "SELECT * FROM items WHERE zone = 'normal'",
            "记事本",
            "计算器 12345 + 67890",
            "腾讯会议 号码 123 456 789",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        v.push(long);
        v
    }

    /// PERF-208 and plan 1.6's hide from the history mode, the renderer diagnostic of plan 1.8 S2. The baseline is
    /// the launcher hidden after a summon, once its own block has gone back (6.5 s). While the history is shown the
    /// rasteriser holds one private block of 4 MB or more outside the heaps; sampled from 4.5 s after a hide from
    /// the history mode, there is none, and the private bytes are at most the baseline plus S2's 1.5 MB. With no
    /// release at the hide, or the 1 × 1 frame of design.md section 4 instead, the rasteriser's per-thread scratch
    /// stays (6 to 12 MB at twelve rows) and this fails.
    #[test]
    fn perf_208_after_a_history_hide_no_rasteriser_block_of_the_history_size_stays() {
        const FOUR_MB: usize = 4 * 1024 * 1024;
        const S2_LINE: usize = 1536 * 1024;
        let _one = serial();
        let _clip = Clipboard::save();
        let _desk = Desk::new();
        let setup = Setup::new("perf208");
        let l = start(&setup);
        l.summon();
        press(VK_ESCAPE);
        l.wait_hidden("hidden");
        let texts = twelve_texts();
        for t in &texts {
            copy_text(t);
        }
        std::thread::sleep(Duration::from_millis(6500));
        let base = probe(&l, &setup).private;
        let large = |sizes: &[usize]| sizes.iter().copied().filter(|b| *b >= FOUR_MB).collect::<Vec<_>>();
        l.history();
        l.wait("rows", |s| s.hrows.len() == texts.len());
        let shown = memprobe(&l, &setup);
        eprintln!("PERF-208 shown: {:?}", &shown[..shown.len().min(4)]);
        assert_eq!(large(&shown).len(), 1, "the probe sees the history-size block while shown: {shown:?}");
        press(VK_ESCAPE);
        l.wait_hidden("hidden");
        let t = Instant::now();
        std::thread::sleep(Duration::from_millis(4500));
        for _ in 0..4 {
            let hidden = probe(&l, &setup);
            let at = t.elapsed().as_millis();
            eprintln!("PERF-208 {at} ms after the hide: private {} (baseline {base}); {:?}", hidden.private, &hidden.others[..hidden.others.len().min(4)]);
            assert!(large(&hidden.others).is_empty(), "PERF-208: a block of 4 MB or more stays after the hide: {:?}", hidden.others);
            assert!(
                hidden.private <= base + S2_LINE,
                "PERF-208: {at} ms after the hide the private bytes are {} against the baseline {base}, more than S2's 1.5 MB above it",
                hidden.private
            );
            std::thread::sleep(Duration::from_millis(1000));
        }
    }

    /// The launcher's result area as shown on screen: the window below its input box, as 32-bit pixels.
    fn result_area(l: &Launcher) -> Vec<u8> {
        use ft_launcher_win::windows::Win32::Graphics::Gdi::{
            BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC, GetDIBits, ReleaseDC, SelectObject, BITMAPINFO,
            BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, SRCCOPY,
        };
        let (win, edit) = (rect_of(l.hwnd), rect_of(l.edit()));
        let (x, y, w, h) = (win.left, edit.bottom, win.right - win.left, win.bottom - edit.bottom);
        assert!(w > 0 && h > 0, "a result area below the input box: {win:?} {edit:?}");
        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut buf = vec![0u8; (w * h * 4) as usize];
        // SAFETY: device contexts and a bitmap made and released here; the buffer is sized for the bitmap.
        unsafe {
            let screen = GetDC(None);
            let mem = CreateCompatibleDC(Some(screen));
            let bmp = CreateCompatibleBitmap(screen, w, h);
            let old = SelectObject(mem, bmp.into());
            let _ = BitBlt(mem, 0, 0, w, h, Some(screen), x, y, SRCCOPY);
            GetDIBits(mem, bmp, 0, h as u32, Some(buf.as_mut_ptr() as *mut _), &mut info, DIB_RGB_COLORS);
            SelectObject(mem, old);
            let _ = DeleteObject(bmp.into());
            let _ = DeleteDC(mem);
            ReleaseDC(None, screen);
        }
        buf
    }

    /// The result area once two captures 300 ms apart agree (icons arrive after the first frame).
    fn settled_result_area(l: &Launcher) -> Vec<u8> {
        let mut last = result_area(l);
        for _ in 0..20 {
            std::thread::sleep(Duration::from_millis(300));
            let now = result_area(l);
            if now == last {
                return now;
            }
            last = now;
        }
        panic!("the launcher's result area did not settle");
    }

    /// Plan 1.6: a hide from the history mode lets the renderer's factory go, so the launcher summoned right after
    /// it draws with a new one. It finds, selects and draws as before: the same query's result area is the same,
    /// pixel for pixel, as before any history view, and Down, Esc and Esc work as before.
    #[test]
    fn the_launcher_right_after_a_history_hide_draws_and_works_as_before() {
        let _one = serial();
        let _clip = Clipboard::save();
        let _desk = Desk::new();
        let setup = Setup::new("afterhist");
        let dir = setup.root.dir("资料");
        let files: Vec<_> = ["factory-one.txt", "factory-two.txt"].iter().map(|n| dir.join(n)).collect();
        for f in &files {
            std::fs::write(f, b"after a history hide").unwrap();
        }
        setup.write_user_data(&user_with(&[(&files[0], false), (&files[1], false)]));
        setup.write_actions_json(r#"{ "v": 1, "data": { "bring_in_seconds": 0 } }"#);
        let l = start(&setup);
        copy_all(&twelve_texts().iter().map(|t| t.as_str()).collect::<Vec<_>>());
        l.summon();
        let before = l.search("factory");
        assert_eq!(before.rows.len(), 2, "two results: {:?}", before.names());
        let before_pixels = settled_result_area(&l);
        assert!(before_pixels.chunks(4).any(|p| p != &before_pixels[..4]), "the result area is drawn, not one colour");
        l.clear();
        press(VK_ESCAPE);
        l.wait_hidden("hidden");
        l.history();
        l.wait("rows", |s| s.hrows.len() == 12);
        press(VK_ESCAPE);
        l.wait_hidden("history hidden");
        l.summon();
        let after = l.search("factory");
        assert_eq!((after.names(), after.selected), (before.names(), before.selected), "the same results and selection");
        assert_eq!(after.mode, before.mode, "the launcher mode");
        let after_pixels = settled_result_area(&l);
        assert_eq!(after_pixels.len(), before_pixels.len(), "the same result area");
        let differ = after_pixels.chunks(4).zip(before_pixels.chunks(4)).filter(|(a, b)| a != b).count();
        assert_eq!(differ, 0, "the result area drawn with the new factory differs from before in {differ} pixels");
        press(VK_DOWN);
        l.wait("Down moves the selection", |s| s.selected == Some(1));
        press(VK_ESCAPE);
        l.wait("Esc clears", |s| s.text.is_empty());
        press(VK_ESCAPE);
        l.wait_hidden("Esc hides");
    }

    /// The vectors that need LAYOUT-1 (three monitors, M2 at 150 %, M3 portrait at negative coordinates). On a
    /// desk with fewer monitors they are skipped, saying so; they run on a LAYOUT-1 desk.
    fn layout_1(vector: &str) -> bool {
        let n = ft_launcher_win::monitors::enumerate().infos.len();
        if n < 3 {
            eprintln!("{vector}: skipped: needs LAYOUT-1 (three monitors); this desk has {n}");
            return false;
        }
        true
    }

    #[test]
    fn d02_history_on_m2_at_150_percent() {
        if !layout_1("D-02 (history)") {
            return;
        }
        let _one = serial();
        let _clip = Clipboard::save();
        let _desk = Desk::new();
        let setup = Setup::new("hd02");
        let l = start(&setup);
        let mons = ft_launcher_win::monitors::enumerate();
        let (i, m) = mons.infos.iter().enumerate().find(|(_, m)| m.dpi.0 == 144).expect("M2 at 150 %");
        pointer_to(m.work.left + m.work.width() / 2, m.work.top + m.work.height() / 2);
        let s = l.history();
        assert_eq!(s.hplace[0], i as i32, "D-02 on M2");
        assert_eq!(s.hplace[3], m.dpi.px(760).min(m.work.width()), "D-02 W x 1.5");
    }

    #[test]
    fn d03_history_on_m3_portrait_fully_visible() {
        if !layout_1("D-03 (history)") {
            return;
        }
        let _one = serial();
        let _clip = Clipboard::save();
        let _desk = Desk::new();
        let setup = Setup::new("hd03");
        let l = start(&setup);
        let mons = ft_launcher_win::monitors::enumerate();
        let m = *mons.infos.iter().find(|m| m.bounds.left < 0).expect("M3 at negative coordinates");
        pointer_to(m.work.left + m.work.width() / 2, m.work.top + m.work.height() / 2);
        l.history();
        let rc = rect_of(l.hwnd);
        assert!(rc.left >= m.work.left && rc.right <= m.work.right && rc.top >= m.work.top && rc.bottom <= m.work.bottom, "D-03 fully visible");
    }

    #[test]
    fn d04_history_primary_monitor_mode() {
        if !layout_1("D-04 (history)") {
            return;
        }
        let _one = serial();
        let _clip = Clipboard::save();
        let _desk = Desk::new();
        let mut setup = Setup::new("hd04");
        setup.settings.summon_position = SummonPosition::PrimaryMonitor;
        let l = start(&setup);
        let mons = ft_launcher_win::monitors::enumerate();
        let m2 = *mons.infos.iter().find(|m| m.dpi.0 == 144).expect("M2");
        pointer_to(m2.work.left + 50, m2.work.top + 50);
        let s = l.history();
        let primary = mons.infos.iter().position(|m| m.primary).unwrap();
        assert_eq!(s.hplace[0], primary as i32, "D-04 on M1");
    }

    #[test]
    fn d05_history_foreground_window_monitor_mode() {
        if !layout_1("D-05 (history)") {
            return;
        }
        let _one = serial();
        let _clip = Clipboard::save();
        let _desk = Desk::new();
        let mons = ft_launcher_win::monitors::enumerate();
        let (i, m2) = mons.infos.iter().enumerate().find(|(_, m)| m.dpi.0 == 144).map(|(i, m)| (i, *m)).expect("M2");
        let e2 = Editor::new("d05", m2.work.left + 20, m2.work.top + 20);
        let mut setup = Setup::new("hd05");
        setup.settings.summon_position = SummonPosition::ForegroundWindowMonitor;
        let l = start(&setup);
        click_client(e2.hwnd, 200, 100, false);
        assert!(wait_until(WAIT, || foreground() == e2.hwnd));
        let m1 = mons.infos.iter().find(|m| m.primary).unwrap();
        pointer_to(m1.work.left + 50, m1.work.top + 50);
        history_hotkey();
        let s = l.wait_shown("D-05", |s| s.mode == "history");
        assert_eq!(s.hplace[0], i as i32, "D-05 on M2");
    }

    #[test]
    fn d08_history_follows_the_pointer_to_m2_at_its_scale() {
        if !layout_1("D-08 (history)") {
            return;
        }
        let _one = serial();
        let _clip = Clipboard::save();
        let _desk = Desk::new();
        let setup = Setup::new("hd08");
        let l = start(&setup);
        let mons = ft_launcher_win::monitors::enumerate();
        let m1 = *mons.infos.iter().find(|m| m.primary).unwrap();
        let (i, m2) = mons.infos.iter().enumerate().find(|(_, m)| m.dpi.0 == 144).map(|(i, m)| (i, *m)).expect("M2");
        pointer_to(m1.work.left + 50, m1.work.top + 50);
        l.history();
        press(VK_ESCAPE);
        l.wait_hidden("hidden");
        pointer_to(m2.work.left + 50, m2.work.top + 50);
        let s = l.history();
        assert_eq!(s.hplace[0], i as i32);
        assert_eq!(s.hplace[3], m2.dpi.px(760).min(m2.work.width()), "D-08 at M2's scale");
    }

    #[test]
    fn cm_01_both_windows_on_the_monitor_under_the_pointer() {
        if !layout_1("CM-01") {
            return;
        }
        let _one = serial();
        let _clip = Clipboard::save();
        let _desk = Desk::new();
        let setup = Setup::new("cm01");
        let l = start(&setup);
        let mons = ft_launcher_win::monitors::enumerate();
        let m2 = *mons.infos.iter().find(|m| m.dpi.0 == 144).expect("M2");
        pointer_to(m2.work.left + 50, m2.work.top + 50);
        l.summon();
        let a = rect_of(l.hwnd);
        press(VK_ESCAPE);
        l.wait_hidden("hidden");
        l.history();
        let b = rect_of(l.hwnd);
        for r in [a, b] {
            assert!(((r.left + r.right) - (m2.work.left + m2.work.right)).abs() <= 2, "CM-01 centred on M2: {r:?}");
        }
    }

    #[test]
    fn cm_02_a_never_dragged_history_in_remembered_mode_goes_where_the_primary_mode_puts_it() {
        if !layout_1("CM-02") {
            return;
        }
        let _one = serial();
        let _clip = Clipboard::save();
        let _desk = Desk::new();
        let mut setup = Setup::new("cm02");
        setup.settings.summon_position = SummonPosition::Remembered;
        let l = start(&setup);
        let mons = ft_launcher_win::monitors::enumerate();
        let m1 = *mons.infos.iter().find(|m| m.primary).unwrap();
        let m2 = *mons.infos.iter().find(|m| m.dpi.0 == 144).expect("M2");
        l.summon();
        let r = rect_of(l.hwnd);
        drag(r.left + m1.dpi.px(6), r.top + m1.dpi.px(30), m2.work.left + 100 - r.left, m2.work.top + 100 - r.top);
        press(VK_ESCAPE);
        l.wait_hidden("hidden");
        l.history();
        let h = rect_of(l.hwnd);
        assert!(((h.left + h.right) - (m1.work.left + m1.work.right)).abs() <= 2, "CM-02 on M1 as in the primary mode");
    }

    #[test]
    fn cm_03_the_history_comes_back_where_it_was_dropped_on_m3() {
        if !layout_1("CM-03") {
            return;
        }
        let _one = serial();
        let _clip = Clipboard::save();
        let _desk = Desk::new();
        let mut setup = Setup::new("cm03");
        setup.settings.summon_position = SummonPosition::Remembered;
        let l = start(&setup);
        let mons = ft_launcher_win::monitors::enumerate();
        let m3 = *mons.infos.iter().find(|m| m.bounds.left < 0).expect("M3");
        l.history();
        let r = rect_of(l.hwnd);
        let dpi = mons.infos[mons.of_window(l.hwnd)].dpi;
        drag(r.left + dpi.px(6), r.top + dpi.px(30), m3.work.left + 20 - r.left, m3.work.top + 20 - r.top);
        let dropped = rect_of(l.hwnd);
        press(VK_ESCAPE);
        l.wait_hidden("hidden");
        l.summon();
        press(VK_ESCAPE);
        l.wait_hidden("hidden");
        l.history();
        let again = rect_of(l.hwnd);
        assert_eq!((again.left, again.top), (dropped.left, dropped.top), "CM-03 at the drop on M3");
    }
}

/// 02-clipboard phase 6c: the history mode's actions. Take and paste (REQ-278 to REQ-287), pin, delete and clear
/// (REQ-288 to REQ-295), the menus, notices and damaged items (REQ-243, REQ-245), each through the real window.
/// Like 6b's tests, each saves the operator's clipboard text first and puts it back last (plan 4.1).
mod history_actions {
    use super::*;
    use ft_launcher_win::app::{WM_TEST_FRONT, WM_TEST_HOLD, WM_TEST_WRITE_FAULT};
    use ft_launcher_win::windows::Win32::UI::Input::KeyboardAndMouse::{VIRTUAL_KEY, VK_SHIFT, VK_SPACE, VK_TAB, VK_UP};
    use std::path::{Path, PathBuf};

    /// The text item X of 4.9.
    const X: &str = "hello 世界";

    fn start(setup: &Setup) -> Launcher {
        let l = setup.start();
        std::thread::sleep(Duration::from_millis(400));
        l
    }

    fn copy_all(texts: &[&str]) {
        for t in texts {
            copy_text(t);
        }
    }

    fn row_texts(s: &State) -> Vec<&str> {
        s.hrows.iter().map(|r| r.text.as_str()).collect()
    }

    fn units(s: &str) -> Vec<u16> {
        s.encode_utf16().collect()
    }

    fn ctrl(letter: u8) {
        chord(VK_CONTROL, VIRTUAL_KEY(u16::from(letter)));
    }

    /// Text on the clipboard that no copy collects (it carries the exclusion format of REQ-210): 4.9's "the
    /// clipboard holds `other`" with the history left as the vector sets it.
    fn put_uncollected_text(s: &str) {
        let bytes: Vec<u8> = s.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
        let exclude = register_format("ExcludeClipboardContentFromMonitorProcessing");
        set_clipboard_formats(&[(13, bytes), (exclude, vec![0])]);
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(clipboard_text().as_deref(), Some(s));
    }

    /// The store's blob files with this extension (`txt`, `px`, `th`): where the tests damage kept content.
    fn blob_files(setup: &Setup, ext: &str) -> Vec<PathBuf> {
        let dir = setup.data.join("clipboard").join("blobs");
        std::fs::read_dir(dir)
            .map(|d| d.filter_map(|e| e.ok().map(|e| e.path())).filter(|p| p.extension().is_some_and(|x| x == ext)).collect())
            .unwrap_or_default()
    }

    /// Flips one byte of a file in place: the file stays, with its length, but no longer matches what was kept.
    fn damage(file: &Path, at: usize) {
        let mut b = std::fs::read(file).unwrap();
        b[at] ^= 0x20;
        std::fs::write(file, &b).unwrap();
    }

    /// Moves the highlight from where it is to row `row`.
    fn highlight(l: &Launcher, row: usize) -> State {
        let s = l.wait("a highlighted row", |s| s.hselected.is_some());
        let at = s.hselected.unwrap();
        for _ in at..row {
            press(VK_DOWN);
        }
        for _ in row..at {
            press(VK_UP);
        }
        l.wait(&format!("row {row} highlighted"), |s| s.hselected == Some(row))
    }

    /// The pinned zone, then the normal zone, by name: a text by its text, the picture as `I1`, the file item as
    /// `F1` (4.10).
    fn zones(s: &State) -> (Vec<String>, Vec<String>) {
        let name = |r: &HRow| match r.kind.as_str() {
            "图片" => "I1".to_string(),
            "文件" => "F1".to_string(),
            _ => r.text.clone(),
        };
        let pinned = s.hrows.iter().filter(|r| r.zone == "Pinned").map(name).collect();
        let normal = s.hrows.iter().filter(|r| r.zone == "Normal").map(name).collect();
        (pinned, normal)
    }

    fn strs(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    /// Holds `modifier` down, presses Enter, keeps the modifier down until the window is hidden and a moment
    /// more, then lets it go (CP-07: the modifier still down when the take acts).
    fn enter_holding(l: &Launcher, modifier: VIRTUAL_KEY) {
        send_keys(&[key_input(modifier, false), key_input(VK_RETURN, false), key_input(VK_RETURN, true)]);
        l.wait_hidden("hidden by the take");
        std::thread::sleep(Duration::from_millis(300));
        send_keys(&[key_input(modifier, true)]);
    }

    fn second_editor() -> Editor {
        Editor::new("e2", 20, 330)
    }

    /// E1 of 4.9 when the test closes it: an editor probe of its own, in front.
    fn closable_e1() -> Editor {
        let e1 = Editor::new("e1", 200, 150);
        click_client(e1.hwnd, 200, 100, false);
        assert!(wait_until(WAIT, || foreground() == e1.hwnd), "E1 in front; {}", desk_report());
        e1
    }

    /// The history summoned again and its view settled at its placement: the rows of this showing.
    fn rows_now(l: &Launcher, what: &str, n: usize) -> State {
        let s = l.history();
        l.wait(what, |t| t.hrows.len() == n && t.hplace == s.hplace && t.hselected.is_some())
    }

    // ------------------------------------------------------------------------------------------ 4.9 take

    /// CP-01 (REQ-280): Enter pastes X once into E1, which has the focus again; the clipboard keeps X.
    #[test]
    fn cp_01_enter_pastes_once_into_the_origin() {
        let _one = serial();
        let _clip = Clipboard::save();
        let desk = Desk::new();
        let setup = Setup::new("cp01");
        let l = start(&setup);
        copy_text(X);
        desk.focus_editor();
        rows_now(&l, "one row", 1);
        press(VK_RETURN);
        l.wait_hidden("CP-01 hidden");
        assert!(wait_until(WAIT, || desk.editor_text() == X), "CP-01: X in E1; it has {:?}", desk.editor_text());
        assert_eq!(foreground(), desk.editor, "CP-01: E1 has the focus again");
        std::thread::sleep(Duration::from_millis(400));
        assert_eq!(desk.editor_text(), X, "CP-01: exactly once");
        assert_eq!(clipboard_text().as_deref(), Some(X));
    }

    /// The paste's moment against a program that reads each clipboard change (REQ-280, REQ-283; the lost paste
    /// found in 6c): a rival listener (`ft-probe rival <delay> <hold>`) opens the clipboard 60 ms after each
    /// change. Held 100 ms, across the paste's 80 ms floor and letting go within the cap, every paste arrives,
    /// its keys sent once the rival let go. Held 400 ms, past the floor plus the 200 ms cap, the keys go at the
    /// cap, the editor's paste finds the clipboard held and inserts nothing, and the text stays on the clipboard
    /// for a paste by hand, with no notice (REQ-283).
    #[test]
    fn the_paste_waits_for_a_rival_holding_the_clipboard_and_goes_at_the_cap() {
        let _one = serial();
        let _clip = Clipboard::save();
        let desk = Desk::new();
        let setup = Setup::new("rival");
        // The paste's trace, for this launcher only: it inherits the variable at its start.
        std::env::set_var("FT_TRACE_CLIPBOARD", "1");
        let l = start(&setup);
        std::env::remove_var("FT_TRACE_CLIPBOARD");
        copy_all(&["rival one", "rival two", "rival three"]);
        rows_now(&l, "three rows", 3);
        press(VK_ESCAPE);
        l.wait_hidden("hidden before the rival listens");
        let moments = |l: &Launcher| -> Vec<(String, f64)> {
            l.log_text()
                .lines()
                .filter_map(|line| {
                    let rest = &line[line.find("diag: paste moment ")? + "diag: paste moment ".len()..];
                    let (moment, rest) = rest.split_once(" at +")?;
                    Some((moment.to_string(), rest.split(' ').next()?.parse().ok()?))
                })
                .collect()
        };
        // The trace on one monotonic clock (`Instant`, printed as `mono`; ft-clip-win's diag.rs, `mono_of`): each
        // watch prints the instant its hold offsets count from (`mono_of(start)`, taken on the clipboard thread after
        // the take's write closed the clipboard) and its last look; each hold line carries its watch's zero as a key;
        // the paste's decision and its keys print their own readings (paste.rs, `decided`, `sent_mono`).
        struct Watch {
            zero: f64,
            declared: usize,
            last_look: f64,
            holds: Vec<(u32, f64, f64)>,
        }
        struct Trace {
            watches: Vec<Watch>,
            decided: Vec<f64>,
            sent: Vec<f64>,
        }
        let trace = |l: &Launcher| -> Result<Trace, String> {
            let after = |line: &str, key: &str, end: char| -> Result<String, String> {
                let at = line.find(key).ok_or_else(|| format!("no {key:?} in {line:?}"))?;
                Ok(line[at + key.len()..].split(end).next().unwrap_or("").to_string())
            };
            let num = |line: &str, key: &str, end: char| -> Result<f64, String> {
                after(line, key, end)?.parse().map_err(|_| format!("{key:?} not followed by a number in {line:?}"))
            };
            let (mut watches, mut decided, mut sent) = (Vec::new(), Vec::new(), Vec::new());
            let mut holds: std::collections::HashMap<String, Vec<(u32, f64, f64)>> = Default::default();
            for line in l.log_text().lines() {
                if let Some(i) = line.find("diag: watch: hold by ") {
                    let rest = &line[i..];
                    let j = rest.rfind(" from +").ok_or_else(|| format!("a hold without its start: {line:?}"))?;
                    let who = &rest[..j];
                    // The holder prints its window, class in quotes, pid and executable's file name, in that order. A
                    // file name cannot contain `"`, so the last `" pid ` is the one after the class.
                    let pid = who.rfind("\" pid ").and_then(|p| who[p + "\" pid ".len()..].split(' ').next()?.parse().ok());
                    let pid: u32 = pid.ok_or_else(|| format!("a hold without a pid: {line:?}"))?;
                    let hold = (pid, num(&rest[j..], " from +", ' ')?, num(&rest[j..], " to +", ' ')?);
                    holds.entry(after(line, "(watch mono ", ')')?).or_default().push(hold);
                } else if line.contains("diag: watch: the take's write closed at ") {
                    let zero = after(line, "(mono ", ')')?;
                    let declared = after(line, "); ", ' ')?.parse().map_err(|_| format!("no hold count in {line:?}"))?;
                    let last_look = num(line, "the last look at +", ' ')?;
                    watches.push((zero, declared, last_look));
                } else if line.contains("diag: paste moment ") {
                    decided.push(num(line, "(mono ", ')')?);
                } else if line.contains("diag: paste keys ") {
                    sent.push(num(line, "(mono ", ')')?);
                }
            }
            let mut out = Vec::new();
            for (zero, declared, last_look) in watches {
                let found = holds.remove(&zero).unwrap_or_default();
                let zero = zero.parse().map_err(|_| format!("a watch zero that is not a number: {zero:?}"))?;
                out.push(Watch { zero, declared, last_look, holds: found });
            }
            if !holds.is_empty() {
                return Err(format!("hold lines whose watch printed no close line: {:?}", holds.keys().collect::<Vec<_>>()));
            }
            out.sort_by(|a, b| a.zero.total_cmp(&b.zero));
            decided.sort_by(f64::total_cmp);
            sent.sort_by(f64::total_cmp);
            Ok(Trace { watches: out, decided, sent })
        };
        let take_second_row = |what: &str| -> String {
            desk.focus_editor();
            send_to(edit_of(desk.editor), 0x000C, 0);
            let s = rows_now(&l, what, 3);
            let want = s.hrows[1].text.clone();
            press(VK_DOWN);
            l.wait(what, |t| t.hselected == Some(1));
            press(VK_RETURN);
            l.wait_hidden(what);
            want
        };
        {
            let _rival = ChildGuard::spawn(std::process::Command::new(env!("CARGO_BIN_EXE_ft-probe")).args(["rival", "60", "100"]));
            std::thread::sleep(Duration::from_millis(500));
            for k in 0..5 {
                let want = take_second_row(&format!("take {k} with the rival holding 100 ms"));
                assert!(
                    wait_until(WAIT, || desk.editor_text() == want),
                    "take {k}: the paste arrives despite the rival; the editor has {:?}; moments {:?}",
                    desk.editor_text(),
                    moments(&l)
                );
                std::thread::sleep(Duration::from_millis(600));
            }
            // Each take is paired with its watch by the monotonic order of write, decision, keys and the next write.
            // The floor: the rival opens no earlier than 60 ms after it hears the change and holds 100 ms, so a paste
            // that waited for it is decided no earlier than about 160 ms after the write's close. 157 ms counts from
            // the watch's zero, taken on the clipboard thread after the close and before the take returns (the
            // moment's zero is stamped after the store's flush); nothing bounds how long after the close, so the 3 ms
            // left is nominal. It is the old 150 at an ordinary flush.
            // The decision's reading is taken after the polling loop ended, so it bounds the decision from above.
            // On top of it: the spawned rival (by process id) held exactly once in the watch, at least 95 ms, and that
            // hold's last look is earlier than both the decision's reading and the keys' stamp. Two holds by it fail:
            // the trace cannot say which one answered this write. The stamp is strictly later than the last look that
            // saw each holder that began before it, and earlier than the watch's last look. A release lies between a
            // hold's last look and the next look, about 0.5 ms later unless the watcher was delayed. Not compared: a
            // hold shorter than a look, and a holder that opens between the stamp and the keys' injection. The rival's
            // one hold is matched by process and length, not proven to answer this write.
            let rival = _rival.0.id();
            assert!(
                wait_until(WAIT, || trace(&l).is_ok_and(|t| t.watches.len() >= 5 && t.decided.len() >= 5 && t.sent.len() >= 5)),
                "a watch, a decision and a keys line per take: {:?}",
                trace(&l).err()
            );
            let m = moments(&l);
            assert_eq!(m.len(), 5, "one paste moment per take: {m:?}");
            for (moment, at) in &m {
                assert!(moment == "Send" && *at < 280.0, "sent once the rival let go, before the cap: {m:?}");
            }
            let Trace { watches, decided, sent } = trace(&l).unwrap_or_else(|e| panic!("the takes' trace: {e}"));
            assert_eq!((watches.len(), decided.len(), sent.len()), (5, 5, 5), "one watch, one decision and one keys line per take");
            for (k, w) in watches.iter().enumerate() {
                let next = watches.get(k + 1).map_or(f64::INFINITY, |n| n.zero);
                assert!(w.zero < decided[k] && decided[k] <= sent[k] && sent[k] < next, "take {k}: write, decision, keys and the next write out of order");
                assert_eq!(w.holds.len(), w.declared, "take {k}: the watch declared {} holds, {} hold lines found", w.declared, w.holds.len());
                let (decision, at) = ((decided[k] - w.zero) * 1000.0, (sent[k] - w.zero) * 1000.0);
                assert!(decision >= 157.0, "take {k}: decided at +{decision:.3} ms after the write's close; moments {m:?}");
                assert!(at < w.last_look, "take {k}: the keys at +{at:.3} ms went after the watch's last look at +{:.3} ms", w.last_look);
                let theirs: Vec<_> = w.holds.iter().filter(|(pid, ..)| *pid == rival).collect();
                assert!(
                    theirs.len() <= 1,
                    "take {k}: the rival (pid {rival}) held {} times in this watch, so the trace cannot say which hold answered this write: {:?}; moments {m:?}",
                    theirs.len(),
                    w.holds
                );
                assert!(
                    theirs.iter().any(|(_, a, b)| *a < at && b - a >= 95.0 && *b < decision && at > *b),
                    "take {k}: the rival (pid {rival}) held at least 95 ms, ending before the decision at +{decision:.3} ms and the keys at +{at:.3} ms: {:?}; moments {m:?}",
                    w.holds
                );
                for (pid, a, b) in w.holds.iter().filter(|(_, a, _)| *a < at) {
                    assert!(*b < w.last_look, "take {k}: pid {pid}, holding from +{a} ms, still held at the watch's last look");
                    assert!(at > *b, "take {k}: the keys at +{at:.3} ms while pid {pid} held from +{a} to +{b} ms; moments {m:?}");
                }
            }
        }
        {
            let _rival = ChildGuard::spawn(std::process::Command::new(env!("CARGO_BIN_EXE_ft-probe")).args(["rival", "60", "400"]));
            std::thread::sleep(Duration::from_millis(500));
            let want = take_second_row("a take with the rival holding 400 ms");
            assert!(wait_until(WAIT, || moments(&l).len() == 6), "the sixth paste moment: {:?}", moments(&l));
            let (moment, at) = moments(&l)[5].clone();
            assert!(moment == "SendAtCap" && (279.0..330.0).contains(&at), "the keys go at the cap: {moment} at +{at} ms");
            std::thread::sleep(Duration::from_millis(1_000));
            assert_eq!(desk.editor_text(), "", "the editor's paste found the clipboard held");
            assert_eq!(clipboard_text().as_deref(), Some(want.as_str()), "the text stays on the clipboard (REQ-283)");
            assert!(!l.notice_shown(), "no notice: the program cannot know the paste was refused (REQ-283)");
        }
    }

    /// CP-02 (REQ-279): copy only (its key, Shift+Enter): E1 unchanged and in front; the clipboard holds X.
    #[test]
    fn cp_02_copy_only_puts_x_on_the_clipboard_and_pastes_nothing() {
        let _one = serial();
        let _clip = Clipboard::save();
        let desk = Desk::new();
        let setup = Setup::new("cp02");
        let l = start(&setup);
        copy_text(X);
        put_uncollected_text("other");
        rows_now(&l, "one row", 1);
        chord(VK_SHIFT, VK_RETURN);
        l.wait_hidden("CP-02 hidden");
        assert!(wait_until(WAIT, || clipboard_text().as_deref() == Some(X)), "CP-02: X on the clipboard");
        assert!(wait_until(WAIT, || foreground() == desk.editor), "CP-02: E1 has the focus again");
        std::thread::sleep(Duration::from_millis(500));
        assert_eq!(desk.editor_text(), "", "CP-02: no paste");
    }

    /// CP-03 (REQ-280): the clipboard is not put back to `other`: a paste by hand afterwards gives X again.
    #[test]
    fn cp_03_the_clipboard_keeps_x_after_the_paste() {
        let _one = serial();
        let _clip = Clipboard::save();
        let desk = Desk::new();
        let setup = Setup::new("cp03");
        let l = start(&setup);
        copy_text(X);
        put_uncollected_text("other");
        rows_now(&l, "one row", 1);
        chord(VK_CONTROL, VK_RETURN);
        l.wait_hidden("CP-03 hidden");
        assert!(wait_until(WAIT, || desk.editor_text() == X), "CP-03: the paste");
        ctrl(b'V');
        let both = format!("{X}{X}");
        assert!(wait_until(WAIT, || desk.editor_text() == both), "CP-03: {:?}", desk.editor_text());
    }

    /// CP-04 (REQ-282): E1 closed while the history is shown: no paste anywhere, X on the clipboard, a notice.
    #[test]
    fn cp_04_the_origin_closed_meanwhile_gets_no_paste_and_a_notice_says_so() {
        let _one = serial();
        let _clip = Clipboard::save();
        let _desk = Desk::new();
        let e2 = second_editor();
        let e1 = closable_e1();
        let setup = Setup::new("cp04");
        let l = start(&setup);
        copy_text(X);
        click_client(e1.hwnd, 200, 100, false);
        let s = rows_now(&l, "one row", 1);
        assert_eq!(s.origin, Some(e1.hwnd.0 as isize));
        close(e1.hwnd);
        assert!(wait_until(WAIT, || !is_shown(e1.hwnd)), "E1 closed");
        assert!(l.shown() && foreground() == l.hwnd, "CP-04: the history keeps the focus");
        press(VK_RETURN);
        l.wait_hidden("CP-04 hidden");
        let s = l.wait_notice("CP-04 notice", "手动粘贴");
        assert!(s.notice.unwrap().contains("已复制"));
        assert_eq!(clipboard_text().as_deref(), Some(X));
        std::thread::sleep(Duration::from_millis(400));
        assert_eq!(e2.text(), "", "CP-04: E2 is unchanged");
    }

    /// CP-05's substitute (plan 4.1): an origin that takes no paste in, here a read-only rich edit box. The take
    /// still ends, X is on the clipboard and the program goes on working; no notice is required.
    #[test]
    fn cp_05_substitute_an_origin_that_takes_no_paste_leaves_x_on_the_clipboard() {
        let _one = serial();
        let _clip = Clipboard::save();
        let desk = Desk::new();
        let setup = Setup::new("cp05");
        let l = start(&setup);
        copy_text(X);
        let deaf = ProbeEditor::new("richedit", "deaf", 140, 160);
        // EM_SETREADONLY on the probe's own box.
        send_to(deaf.text_box, 0x00CF, 1);
        deaf.focus();
        rows_now(&l, "one row", 1);
        press(VK_RETURN);
        l.wait_hidden("CP-05 hidden");
        std::thread::sleep(Duration::from_millis(500));
        assert_eq!(deaf.text(), "", "the origin took nothing in");
        assert_eq!(clipboard_text().as_deref(), Some(X), "CP-05: X on the clipboard");
        // The probe covers the desk editor.
        drop(deaf);
        desk.focus_editor();
        rows_now(&l, "one row again", 1);
        press(VK_RETURN);
        assert!(wait_until(WAIT, || desk.editor_text() == X), "CP-05: the program goes on working");
    }

    /// CP-06 (REQ-278): 默认取用动作 仅复制: Enter copies only; the menu's 粘贴 pastes.
    #[test]
    fn cp_06_copy_only_as_the_default_and_paste_from_the_menu() {
        let _one = serial();
        let _clip = Clipboard::save();
        let desk = Desk::new();
        let mut setup = Setup::new("cp06");
        setup.copy_only = true;
        let l = start(&setup);
        copy_text(X);
        put_uncollected_text("other");
        rows_now(&l, "one row", 1);
        press(VK_RETURN);
        l.wait_hidden("CP-06 hidden");
        assert!(wait_until(WAIT, || clipboard_text().as_deref() == Some(X)), "CP-06: as CP-02");
        assert!(wait_until(WAIT, || foreground() == desk.editor));
        std::thread::sleep(Duration::from_millis(400));
        assert_eq!(desk.editor_text(), "", "CP-06: as CP-02, no paste");
        rows_now(&l, "one row again", 1);
        let items = l.choose_history("粘贴");
        assert_eq!(items, strs(&["粘贴  Ctrl+Enter", "仅复制  Shift+Enter", "置顶  Ctrl+P", "删除  Ctrl+D"]), "REQ-276, REQ-277");
        l.wait_hidden("CP-06 hidden again");
        assert!(wait_until(WAIT, || desk.editor_text() == X), "CP-06: as CP-01");
    }

    /// CP-07 (REQ-277, REQ-284): the menu's keys, each with its modifier still down when the take acts:
    /// Shift+Enter copies only, Ctrl+Enter pastes once; no stray character and no menu bar in E1.
    #[test]
    fn cp_07_the_menu_keys_with_their_modifiers_held() {
        let _one = serial();
        let _clip = Clipboard::save();
        let _desk = Desk::new();
        let e1 = ProbeEditor::new("raw", "e1", 140, 160);
        let setup = Setup::new("cp07");
        let l = start(&setup);
        copy_text(X);
        put_uncollected_text("other");
        e1.focus();
        rows_now(&l, "one row", 1);
        enter_holding(&l, VK_SHIFT);
        assert!(wait_until(WAIT, || clipboard_text().as_deref() == Some(X)), "CP-07: copied");
        assert!(wait_until(WAIT, || foreground() == e1.hwnd), "CP-07: E1 in front");
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(e1.text(), "", "CP-07: as CP-02");
        rows_now(&l, "one row again", 1);
        enter_holding(&l, VK_CONTROL);
        assert!(wait_until(WAIT, || e1.text() == X), "CP-07: as CP-01; E1 has {:?}", e1.text());
        std::thread::sleep(Duration::from_millis(400));
        assert_eq!(e1.units(), units(X), "CP-07: nothing more in E1");
        assert_eq!(e1.menu_asks(), 0, "CP-07: no shortcut of E1 triggered");
    }

    /// CP-10 and CP-11 (REQ-281): a file item pasted into a folder window copies, whether it was collected from
    /// a copy (a file and a folder) or from a cut; the originals stay.
    #[test]
    fn cp_10_cp_11_files_paste_as_copies() {
        let _one = serial();
        let _clip = Clipboard::save();
        let _desk = Desk::new();
        let setup = Setup::new("cp10");
        let t = setup.root.dir("t");
        let out = setup.root.dir("out");
        let out11 = setup.root.dir("out11");
        std::fs::write(t.join("a.txt"), b"a").unwrap();
        std::fs::create_dir_all(t.join("dir")).unwrap();
        std::fs::write(t.join("dir").join("in.txt"), b"in").unwrap();
        let l = start(&setup);
        let (a, dir) = (t.join("a.txt").display().to_string(), t.join("dir").display().to_string());
        copy_files(&[&a, &dir]);
        let explorer = Explorer::open(&out);
        explorer.focus();
        let s = rows_now(&l, "one row", 1);
        assert_eq!(s.origin, Some(explorer.hwnd.0 as isize));
        chord(VK_CONTROL, VK_RETURN);
        l.wait_hidden("CP-10 hidden");
        assert!(
            wait_until(Duration::from_secs(10), || out.join("a.txt").exists() && out.join("dir").join("in.txt").exists()),
            "CP-10: the copies in out"
        );
        assert!(t.join("a.txt").exists() && t.join("dir").join("in.txt").exists(), "CP-10: the originals stay");
        drop(explorer);
        // CP-11: the same file collected from a cut (preferred drop effect: move).
        let mut drop_list = Vec::new();
        for v in [20u32, 0, 0, 0, 1] {
            drop_list.extend_from_slice(&v.to_le_bytes());
        }
        drop_list.extend(a.encode_utf16().chain([0, 0]).flat_map(u16::to_le_bytes));
        set_clipboard_formats(&[(15, drop_list), (register_format("Preferred DropEffect"), 2u32.to_le_bytes().to_vec())]);
        std::thread::sleep(Duration::from_millis(300));
        let explorer = Explorer::open(&out11);
        explorer.focus();
        let s = rows_now(&l, "two rows", 2);
        assert_eq!(s.hrows[0].kind, "文件");
        chord(VK_CONTROL, VK_RETURN);
        l.wait_hidden("CP-11 hidden");
        assert!(wait_until(Duration::from_secs(10), || out11.join("a.txt").exists()), "CP-11: a copy in out11");
        std::thread::sleep(Duration::from_millis(500));
        assert!(t.join("a.txt").exists(), "CP-11: the original stays");
    }

    /// CP-12 (REQ-229, REQ-285): a paste of the last item puts it first; nothing is added.
    #[test]
    fn cp_12_a_taken_item_goes_first_and_nothing_is_added() {
        let _one = serial();
        let _clip = Clipboard::save();
        let desk = Desk::new();
        let setup = Setup::new("cp12");
        let l = start(&setup);
        copy_all(&[X, "b", "c"]);
        rows_now(&l, "three rows", 3);
        let s = highlight(&l, 2);
        assert_eq!(row_texts(&s), vec!["c", "b", X]);
        chord(VK_CONTROL, VK_RETURN);
        l.wait_hidden("CP-12 hidden");
        assert!(wait_until(WAIT, || desk.editor_text() == X));
        let s = rows_now(&l, "three rows again", 3);
        assert_eq!(row_texts(&s), vec![X, "c", "b"], "CP-12: X first");
        assert_eq!(s.hreadouts[0], 3, "CP-12: nothing added");
    }

    /// CP-13 (REQ-220, REQ-281): line breaks, a tab, trailing spaces, a joined emoji and a character outside the
    /// basic plane reach an editor that changes nothing, unit for unit.
    #[test]
    fn cp_13_every_character_reaches_the_editor_as_it_was() {
        let _one = serial();
        let _clip = Clipboard::save();
        let _desk = Desk::new();
        let e1 = ProbeEditor::new("raw", "e1", 140, 160);
        let setup = Setup::new("cp13");
        let l = start(&setup);
        let y1 = "a\r\nb\n\tc  ";
        let y2 = "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467} émoji \u{20000}";
        copy_all(&[y1, y2]);
        e1.focus();
        rows_now(&l, "two rows", 2);
        highlight(&l, 1);
        chord(VK_CONTROL, VK_RETURN);
        l.wait_hidden("CP-13 Y1");
        assert!(wait_until(WAIT, || e1.units() == units(y1)), "CP-13: Y1 as it was; E1 has {:?}", e1.units());
        send_to(e1.text_box, 0x000C, 0);
        assert!(e1.units().is_empty());
        rows_now(&l, "two rows again", 2);
        // Y1 went first with its take (REQ-285).
        let s = highlight(&l, 1);
        assert!(s.hrows[1].text.contains("émoji"), "{:?}", s.hrows[1]);
        chord(VK_CONTROL, VK_RETURN);
        l.wait_hidden("CP-13 Y2");
        assert!(wait_until(WAIT, || e1.units() == units(y2)), "CP-13: Y2 as it was; E1 has {:?}", e1.units());
    }

    /// CP-14 (REQ-286): the clipboard busy past the write deadline: no paste, the window stays, a notice, X
    /// where it was.
    #[test]
    fn cp_14_a_busy_clipboard_refuses_the_take() {
        let _one = serial();
        let _clip = Clipboard::save();
        let desk = Desk::new();
        let setup = Setup::new("cp14");
        let l = start(&setup);
        copy_all(&[X, "c"]);
        rows_now(&l, "two rows", 2);
        let s = highlight(&l, 1);
        assert_eq!(row_texts(&s), vec!["c", X]);
        let holder = hold_clipboard(Duration::from_millis(1_500));
        press(VK_RETURN);
        let s = l.wait_notice("CP-14 notice", "占用");
        holder.join().unwrap();
        assert!(l.shown(), "CP-14: the window stays");
        assert_eq!(row_texts(&s), vec!["c", X], "CP-14: X still after c");
        assert_eq!(desk.editor_text(), "", "CP-14: E1 unchanged");
        press(VK_RETURN);
        l.wait_hidden("CP-14 a take afterwards");
        assert!(wait_until(WAIT, || desk.editor_text() == X), "CP-14: the program goes on working");
    }

    /// CP-15 (REQ-287): history, input window, history again: E1 stays the origin and gets the paste.
    #[test]
    fn cp_15_after_switching_back_and_forth_the_paste_goes_to_e1() {
        let _one = serial();
        let _clip = Clipboard::save();
        let desk = Desk::new();
        let setup = Setup::new("cp15");
        let l = start(&setup);
        copy_text(X);
        rows_now(&l, "one row", 1);
        hotkey();
        l.wait_shown("the input window", |s| s.mode == "launcher");
        history_hotkey();
        let s = l.wait_shown("the history again", |s| s.mode == "history" && s.hrows.len() == 1);
        assert_eq!(s.origin, Some(desk.editor.0 as isize));
        assert!(wait_until(WAIT, || foreground() == l.hwnd));
        press(VK_RETURN);
        l.wait_hidden("CP-15 hidden");
        assert!(wait_until(WAIT, || desk.editor_text() == X), "CP-15: as CP-01");
    }

    /// CP-16 (REQ-287): copy only with E1 closed meanwhile: hidden, X on the clipboard, E2 unchanged, no error.
    #[test]
    fn cp_16_copy_only_with_the_origin_closed() {
        let _one = serial();
        let _clip = Clipboard::save();
        let _desk = Desk::new();
        let e2 = second_editor();
        let e1 = closable_e1();
        let setup = Setup::new("cp16");
        let l = start(&setup);
        copy_text(X);
        put_uncollected_text("other");
        click_client(e1.hwnd, 200, 100, false);
        rows_now(&l, "one row", 1);
        close(e1.hwnd);
        assert!(wait_until(WAIT, || !is_shown(e1.hwnd)), "E1 closed");
        chord(VK_SHIFT, VK_RETURN);
        l.wait_hidden("CP-16 hidden");
        assert!(wait_until(WAIT, || clipboard_text().as_deref() == Some(X)), "CP-16: X on the clipboard");
        std::thread::sleep(Duration::from_millis(500));
        assert_eq!(e2.text(), "", "CP-16: E2 unchanged");
        assert_eq!(l.state().notice, None, "CP-16: no error");
    }

    /// CP-17 (REQ-286): the clipboard emptied, then the write fails (the test build's write fault): no paste, a
    /// notice that the write failed, the window stays, X where it was, nothing added or removed.
    #[test]
    fn cp_17_a_write_that_fails_after_emptying_is_reported() {
        let _one = serial();
        let _clip = Clipboard::save();
        let desk = Desk::new();
        let setup = Setup::new("cp17");
        let l = start(&setup);
        copy_all(&[X, "c"]);
        put_uncollected_text("other");
        rows_now(&l, "two rows", 2);
        let s = highlight(&l, 1);
        assert_eq!(s.hreadouts[0], 2);
        assert_eq!(send_to(l.hwnd, WM_TEST_WRITE_FAULT, 0), 1);
        press(VK_RETURN);
        let s = l.wait_notice("CP-17 notice", "写入剪贴板失败");
        assert!(l.shown(), "CP-17: the window stays");
        assert_eq!(row_texts(&s), vec!["c", X], "CP-17: X still after c");
        std::thread::sleep(Duration::from_millis(400));
        let s = l.state();
        assert_eq!(s.hreadouts[0], 2, "CP-17: nothing added or removed");
        assert_eq!(desk.editor_text(), "", "CP-17: E1 unchanged");
        assert_eq!(clipboard_text(), None, "CP-17: the clipboard was left empty");
    }

    // --------------------------------------------------------------------- 4.8, 4.12 and 4.11 with a take

    /// CW-06 with its take: from the input window to the history, Enter pastes `hello` into the editor.
    #[test]
    fn cw_06_the_take_after_the_switch_reaches_the_editor() {
        let _one = serial();
        let _clip = Clipboard::save();
        let desk = Desk::new();
        let setup = Setup::new("cw06t");
        let l = start(&setup);
        copy_text("hello");
        l.summon();
        history_hotkey();
        l.wait_shown("CW-06 the history", |s| s.mode == "history" && s.hrows.len() == 1);
        assert!(wait_until(WAIT, || foreground() == l.hwnd));
        press(VK_RETURN);
        l.wait_hidden("CW-06 hidden");
        assert!(wait_until(WAIT, || desk.editor_text() == "hello"), "CW-06: hello in the editor");
    }

    /// CW-12 with its take: the paste goes to E2, the origin taken at the second hotkey; E1 is unchanged.
    #[test]
    fn cw_12_the_take_goes_to_e2() {
        let _one = serial();
        let _clip = Clipboard::save();
        let desk = Desk::new();
        let e2 = second_editor();
        let setup = Setup::new("cw12t");
        let l = start(&setup);
        copy_text("hello");
        desk.focus_editor();
        l.history();
        type_text("he");
        l.wait("typed", |s| s.htext == "he" && s.hrows.len() == 1);
        assert_eq!(send_to(l.hwnd, WM_TEST_HOLD, 0), 1);
        click_client(e2.hwnd, 200, 100, false);
        assert!(wait_until(WAIT, || foreground() == e2.hwnd));
        history_hotkey_then_text("l");
        l.wait_shown("back", |s| s.htext == "hel" && s.hrows.len() == 1);
        assert!(wait_until(WAIT, || foreground() == l.hwnd));
        press(VK_RETURN);
        l.wait_hidden("CW-12 hidden");
        assert!(wait_until(WAIT, || e2.text() == "hello"), "CW-12: hello in E2; it has {:?}", e2.text());
        assert_eq!(desk.editor_text(), "", "CW-12: E1 unchanged");
    }

    /// CW-13 with its take: no origin, so no paste anywhere; `hello` on the clipboard and a notice (REQ-282).
    #[test]
    fn cw_13_without_an_origin_the_take_pastes_nothing_and_says_so() {
        let _one = serial();
        let _clip = Clipboard::save();
        let desk = Desk::new();
        let setup = Setup::new("cw13t");
        let l = start(&setup);
        copy_text("hello");
        desk.focus_editor();
        l.history();
        assert_eq!(send_to(l.hwnd, WM_TEST_FRONT, 0), 1);
        assert!(wait_until(WAIT, || class_of(foreground()) == "FinalTools.TestFront"));
        history_hotkey();
        assert!(wait_until(WAIT, || foreground() == l.hwnd));
        l.wait_shown("no origin", |s| s.origin.is_none() && s.hrows.len() == 1);
        press(VK_RETURN);
        l.wait_hidden("CW-13 hidden");
        l.wait_notice("CW-13 notice", "手动粘贴");
        send_to(l.hwnd, WM_TEST_FRONT, 1);
        assert_eq!(clipboard_text().as_deref(), Some("hello"), "CW-13: hello on the clipboard");
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(desk.editor_text(), "", "CW-13: E1 unchanged");
    }

    /// CM-05 with its take: in the shrunken window the list still takes.
    #[test]
    fn cm_05_the_shrunken_history_still_takes() {
        let _one = serial();
        let _clip = Clipboard::save();
        let desk = Desk::new();
        let mut setup = Setup::new("cm05t");
        setup.work_area = Some((500, 300));
        let l = start(&setup);
        copy_all(&["test", "other one"]);
        rows_now(&l, "two rows", 2);
        let s = l.history_search("test");
        assert_eq!(row_texts(&s), vec!["test"]);
        press(VK_RETURN);
        l.wait_hidden("CM-05 hidden");
        assert!(wait_until(WAIT, || desk.editor_text() == "test"), "CM-05: taken");
    }

    /// CN-07 (REQ-276): a double click on the fourth row is the fourth row highlighted, then Enter.
    #[test]
    fn cn_07_a_double_click_takes_the_row() {
        let _one = serial();
        let _clip = Clipboard::save();
        let desk = Desk::new();
        let setup = Setup::new("cn07");
        let l = start(&setup);
        copy_all(&["e five", "d four", "c three", "b two", "a one"]);
        let s = rows_now(&l, "five rows", 5);
        let dpi = ft_launcher_win::monitors::enumerate().infos[s.hplace[0] as usize].dpi;
        double_click_client(l.hwnd, dpi.px(120), dpi.px(56 + 3 * 44 + 22));
        l.wait_hidden("CN-07 hidden");
        assert!(wait_until(WAIT, || desk.editor_text() == "d four"), "CN-07: the fourth row taken; E1 has {:?}", desk.editor_text());
    }

    /// CN-08 (REQ-275): Enter while the input method composes commits the text and takes nothing. Needs the
    /// Chinese input method in Chinese mode, as 01's S-11 does.
    #[test]
    fn cn_08_enter_while_composing_takes_nothing() {
        let _one = serial();
        let _clip = Clipboard::save();
        let desk = Desk::new();
        let mut setup = Setup::new("cn08");
        setup.detach_input_method = false;
        let l = start(&setup);
        copy_all(&["e five", "d four"]);
        put_uncollected_text("other");
        rows_now(&l, "two rows", 2);
        let seq = clipboard_seq();
        type_keys("ni");
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(l.state().htext, "", "CN-08 needs the Chinese input method in Chinese mode for new windows: the letters were not composed");
        press(VK_RETURN);
        l.wait("CN-08 committed", |s| !s.htext.is_empty());
        std::thread::sleep(Duration::from_millis(500));
        assert!(l.shown(), "CN-08: the window stays");
        assert_eq!(clipboard_seq(), seq, "CN-08: nothing taken");
        assert_eq!(desk.editor_text(), "");
        press(VK_ESCAPE);
        press(VK_ESCAPE);
    }

    /// CR-01 (REQ-202, REQ-247): a text, a picture and a file list, the text pinned; after a restart all three
    /// are there as before, and the picture previews and takes.
    #[test]
    fn cr_01_everything_survives_a_restart() {
        let _one = serial();
        let _clip = Clipboard::save();
        let _desk = Desk::new();
        let setup = Setup::new("cr01");
        let f = setup.root.dir("t").join("kept.txt");
        std::fs::write(&f, b"kept").unwrap();
        let l = start(&setup);
        copy_text("cr text");
        copy_picture(64, 48, 5);
        copy_files(&[&f.display().to_string()]);
        rows_now(&l, "three rows", 3);
        highlight(&l, 2);
        ctrl(b'P');
        let before = l.wait("pinned", |s| s.hrows.first().is_some_and(|r| r.zone == "Pinned" && r.text == "cr text"));
        let info = |s: &State| s.hpreview.as_deref().map(|p| p.split('\t').nth(1).unwrap_or("").to_string());
        let before_info = info(&before);
        press(VK_ESCAPE);
        l.wait_hidden("hidden");
        l.quit();
        let l = start(&setup);
        let after = rows_now(&l, "CR-01 three", 3);
        let after = l.wait("CR-01 the text's preview", |s| s.hpreview.as_deref().is_some_and(|p| p.contains("\tlines\t")) && s.hplace == after.hplace);
        let view = |s: &State| s.hrows.iter().map(|r| (r.kind.clone(), r.zone.clone(), r.text.clone(), r.source.clone())).collect::<Vec<_>>();
        assert_eq!(view(&after), view(&before), "CR-01: content, order, pin and source");
        assert_eq!(info(&after), before_info, "CR-01: the source and time of last use as before");
        let s = highlight(&l, 2);
        assert_eq!(s.hrows[2].kind, "图片");
        l.wait("CR-01 the picture previews", |s| s.hpreview.as_deref().is_some_and(|p| p.contains("\tpicture\t")));
        chord(VK_SHIFT, VK_RETURN);
        l.wait_hidden("CR-01 taken");
        assert!(wait_until(WAIT, || clipboard_picture_size() == Some((64, 48))), "CR-01: the picture taken");
    }

    // ---------------------------------------------------------------------------------------- 4.6 damage

    /// CI-01 to CI-05 (REQ-230, REQ-243): a picture whose kept pixels went missing, then one damaged in place.
    /// The way the test does it: the picture's pixel file in `clipboard\blobs` removed, or one byte of it flipped.
    #[test]
    fn ci_01_to_ci_05_a_picture_whose_kept_pixels_are_missing_or_damaged() {
        let _one = serial();
        let _clip = Clipboard::save();
        let _desk = Desk::new();
        let setup = Setup::new("ci01");
        let mut l = start(&setup);
        copy_picture(64, 48, 9);
        let px = blob_files(&setup, "px");
        assert_eq!(px.len(), 1, "the picture's pixel file");
        std::fs::remove_file(&px[0]).unwrap();
        // CI-01.
        let s = rows_now(&l, "CI-01 one row", 1);
        let s = l.wait("CI-01 row", |t| t.hrows.len() == 1 && t.hrows[0].text == "图片不可用" && t.hplace == s.hplace);
        assert!(!s.hrows[0].thumb, "CI-01: no thumbnail");
        l.wait("CI-01 preview", |t| t.hpreview.as_deref().is_some_and(|p| p.ends_with("\tunavailable\t图片不可用")));
        // CI-02.
        let seq = set_private_clipboard();
        press(VK_RETURN);
        l.wait_notice("CI-02 notice", "图片不可用");
        assert!(l.shown(), "CI-02: the window stays");
        assert!(private_clipboard_kept(seq), "CI-02: the clipboard is unchanged");
        // CI-03.
        press(VK_ESCAPE);
        l.wait_hidden("hidden");
        copy_picture(64, 48, 9);
        let s = rows_now(&l, "CI-03 two rows", 2);
        assert!(s.hrows[0].thumb && s.hrows[0].text == "64 × 48", "CI-03: a valid item first: {:?}", s.hrows[0]);
        assert_eq!(s.hrows[1].text, "图片不可用", "CI-03: the invalid one after it");
        l.wait("CI-03 preview", |t| t.hpreview.as_deref().is_some_and(|p| p.contains("\tpicture\t")));
        // CI-04, before CI-03's take hides the window.
        highlight(&l, 1);
        ctrl(b'D');
        let s = l.wait("CI-04 deleted", |t| t.hrows.len() == 1);
        assert!(s.hrows[0].thumb, "CI-04: the new item is unaffected");
        // CI-03's take.
        chord(VK_SHIFT, VK_RETURN);
        l.wait_hidden("CI-03 taken");
        assert!(wait_until(WAIT, || clipboard_picture_size() == Some((64, 48))), "CI-03: the new item takes");
        // CI-05.
        let px = blob_files(&setup, "px");
        assert_eq!(px.len(), 1);
        let len = std::fs::metadata(&px[0]).unwrap().len() as usize;
        damage(&px[0], len - 100);
        let s = rows_now(&l, "CI-05 one row", 1);
        l.wait("CI-05 row", |t| t.hrows.len() == 1 && t.hrows[0].text == "图片不可用" && !t.hrows[0].thumb && t.hplace == s.hplace);
        l.wait("CI-05 preview", |t| t.hpreview.as_deref().is_some_and(|p| p.ends_with("\tunavailable\t图片不可用")));
        assert!(l.alive(), "CI-05: the program keeps running");
    }

    /// CI-06 to CI-08 (REQ-245): a file item with a gone path previews it as gone, pastes the rest into a folder
    /// window with a notice of one skipped, and is refused once every path is gone.
    #[test]
    fn ci_06_to_ci_08_gone_paths() {
        let _one = serial();
        let _clip = Clipboard::save();
        let _desk = Desk::new();
        let setup = Setup::new("ci06");
        let t = setup.root.dir("t");
        let out = setup.root.dir("out");
        std::fs::write(t.join("a.txt"), b"a").unwrap();
        std::fs::write(t.join("b.txt"), b"b").unwrap();
        let l = start(&setup);
        copy_files(&[&t.join("a.txt").display().to_string(), &t.join("b.txt").display().to_string()]);
        std::fs::remove_file(t.join("b.txt")).unwrap();
        let explorer = Explorer::open(&out);
        explorer.focus();
        // CI-06.
        let s = rows_now(&l, "one row", 1);
        assert_eq!(s.origin, Some(explorer.hwnd.0 as isize));
        let s = l.wait("CI-06 preview", |t| t.hpreview.as_deref().is_some_and(|p| p.contains("\tlines\t2\t")));
        let p = s.hpreview.unwrap();
        assert!(p.contains("b.txt（文件）（已失效）") && p.contains("a.txt（文件） |"), "CI-06: {p}");
        // CI-07.
        chord(VK_CONTROL, VK_RETURN);
        l.wait_hidden("CI-07 hidden");
        l.wait_notice("CI-07 notice", "略过了 1 项");
        assert!(wait_until(Duration::from_secs(10), || out.join("a.txt").exists()), "CI-07: a copy of a.txt in out");
        assert!(t.join("a.txt").exists(), "CI-07: a.txt stays");
        // CI-08.
        std::fs::remove_file(t.join("a.txt")).unwrap();
        let seq = set_private_clipboard();
        let s = rows_now(&l, "one row again", 1);
        let before: Vec<String> = row_texts(&s).iter().map(|x| x.to_string()).collect();
        press(VK_RETURN);
        let s = l.wait_notice("CI-08 notice", "都已不存在");
        assert!(l.shown(), "CI-08: the window stays");
        assert!(private_clipboard_kept(seq), "CI-08: the clipboard is unchanged");
        assert_eq!(row_texts(&s), before, "CI-08: the item where it was");
        press(VK_ESCAPE);
    }

    /// CI-09 and CI-10 (REQ-243): a long text whose kept file was damaged is listed with its summary until the
    /// preview finds it; then a notice says so, the item goes, and the rest works. The way the test damages it:
    /// one byte flipped in the text's own file in `clipboard\blobs` (a text over 8 KiB is kept there).
    #[test]
    fn ci_09_ci_10_a_damaged_long_text() {
        let _one = serial();
        let _clip = Clipboard::save();
        let desk = Desk::new();
        let setup = Setup::new("ci09");
        let mut l = start(&setup);
        let long = format!("CI09 {}", "长文本".repeat(2_000));
        copy_all(&[&long, "c"]);
        desk.focus_editor();
        let s = rows_now(&l, "two rows", 2);
        let summary = s.hrows[1].text.clone();
        assert!(summary.starts_with("CI09 长文本"), "{summary}");
        press(VK_ESCAPE);
        l.wait_hidden("hidden");
        let txt = blob_files(&setup, "txt");
        assert_eq!(txt.len(), 1, "L's own file");
        damage(&txt[0], 100);
        let seq = set_private_clipboard();
        // CI-09.
        let s = rows_now(&l, "CI-09 rows", 2);
        assert_eq!(s.hselected, Some(0), "CI-09: the highlight on c");
        assert_eq!(s.hrows[1].text, summary, "CI-09: the summary it had");
        assert_eq!(s.hreadouts[0], 2);
        assert_eq!(s.notice, None, "CI-09: no notice");
        // CI-10: the preview finds it, so no Enter is pressed.
        press(VK_DOWN);
        l.wait_notice("CI-10 notice", "已损坏");
        let s = l.wait("CI-10 L gone", |t| row_texts(t) == vec!["c"] && t.hreadouts.first() == Some(&1));
        assert_eq!(s.hreadouts[0], 1, "CI-10: the total one less");
        assert!(l.shown(), "CI-10: the window stays");
        assert!(private_clipboard_kept(seq), "CI-10: the clipboard is unchanged");
        assert_eq!(desk.editor_text(), "", "CI-10: E1 unchanged");
        l.wait("CI-10 c previews", |t| t.hpreview.as_deref().is_some_and(|p| p.ends_with("\tlines\t1\tc")));
        press(VK_RETURN);
        l.wait_hidden("CI-10 c taken");
        assert!(wait_until(WAIT, || desk.editor_text() == "c"), "CI-10: c takes");
        assert!(l.alive());
    }

    /// CI-09 and CI-10 across a restart (REQ-243): L's own file is damaged while the program is not running.
    /// After the start L is listed with the summary it had, kept in its record, and no notice shows. The preview
    /// then finds the damage, and the notice and the removal follow as in CI-10.
    #[test]
    fn ci_09_ci_10_a_long_text_damaged_while_the_program_was_stopped() {
        let _one = serial();
        let _clip = Clipboard::save();
        let desk = Desk::new();
        let setup = Setup::new("ci09r");
        let l = start(&setup);
        let long = format!("CI09R {}", "长文本".repeat(2_000));
        copy_all(&[&long, "c"]);
        desk.focus_editor();
        let s = rows_now(&l, "two rows", 2);
        let summary = s.hrows[1].text.clone();
        assert!(summary.starts_with("CI09R 长文本"), "{summary}");
        press(VK_ESCAPE);
        l.wait_hidden("hidden");
        l.quit();
        let txt = blob_files(&setup, "txt");
        assert_eq!(txt.len(), 1, "L's own file");
        damage(&txt[0], 100);
        let l = start(&setup);
        let seq = set_private_clipboard();
        desk.focus_editor();
        let s = rows_now(&l, "two rows after the restart", 2);
        assert_eq!(s.hselected, Some(0), "the highlight on c");
        assert_eq!(s.hrows[1].text, summary, "CI-09 after a restart: the summary it had");
        assert_eq!(s.hreadouts[0], 2);
        assert_eq!(s.notice, None, "no notice before the damage is found");
        press(VK_DOWN);
        l.wait_notice("CI-10 after a restart: notice", "已损坏");
        l.wait("L gone", |t| row_texts(t) == vec!["c"] && t.hreadouts.first() == Some(&1));
        assert!(l.shown(), "the window stays");
        assert!(private_clipboard_kept(seq), "the clipboard is unchanged");
        assert_eq!(desk.editor_text(), "", "E1 unchanged");
    }

    // ---------------------------------------------------------------------------------------- 4.10 zones

    /// CT-01 to CT-10 (REQ-288 to REQ-295), in order: pin, a restart, unpin, delete, copy only then delete, and
    /// the clear dialog cancelled, confirmed, and confirmed with 同时移除置顶项.
    #[test]
    fn ct_01_to_ct_10_pin_delete_and_clear() {
        let _one = serial();
        let _clip = Clipboard::save();
        let _desk = Desk::new();
        let setup = Setup::new("ct");
        let f1 = setup.root.dir("t").join("f1.txt");
        std::fs::write(&f1, b"f1").unwrap();
        let l = start(&setup);
        copy_all(&["A", "B", "C"]);
        copy_picture(32, 24, 3);
        copy_files(&[&f1.display().to_string()]);
        let pick = |l: &Launcher, name: &str| {
            let s = l.wait("rows", |s| !s.hrows.is_empty() && s.hselected.is_some());
            let (p, n) = zones(&s);
            let at = p.iter().chain(&n).position(|x| x == name).unwrap_or_else(|| panic!("{name} in {p:?} {n:?}"));
            highlight(l, at);
        };
        let expect = |l: &Launcher, what: &str, pinned: &[&str], normal: &[&str]| l.wait(what, |s| zones(s) == (strs(pinned), strs(normal)));
        rows_now(&l, "five rows", 5);
        expect(&l, "start", &[], &["F1", "I1", "C", "B", "A"]);
        pick(&l, "A");
        ctrl(b'P');
        expect(&l, "CT-01", &["A"], &["F1", "I1", "C", "B"]);
        pick(&l, "C");
        ctrl(b'P');
        expect(&l, "CT-02", &["A", "C"], &["F1", "I1", "B"]);
        press(VK_ESCAPE);
        l.wait_hidden("hidden");
        l.quit();
        let l = start(&setup);
        rows_now(&l, "five rows after the restart", 5);
        expect(&l, "CT-03", &["A", "C"], &["F1", "I1", "B"]);
        pick(&l, "A");
        ctrl(b'P');
        expect(&l, "CT-04", &["C"], &["A", "F1", "I1", "B"]);
        assert_eq!(blob_files(&setup, "px").len(), 1);
        pick(&l, "I1");
        ctrl(b'D');
        expect(&l, "CT-05", &["C"], &["A", "F1", "B"]);
        assert!(
            wait_until(Duration::from_secs(2), || blob_files(&setup, "px").is_empty() && blob_files(&setup, "th").is_empty()),
            "CT-05: I1's files gone within the declared 2 s"
        );
        pick(&l, "B");
        chord(VK_SHIFT, VK_RETURN);
        l.wait_hidden("CT-06 copied");
        assert!(wait_until(WAIT, || clipboard_text().as_deref() == Some("B")));
        rows_now(&l, "four rows", 4);
        pick(&l, "B");
        ctrl(b'D');
        expect(&l, "CT-06", &["C"], &["A", "F1"]);
        assert_eq!(clipboard_text().as_deref(), Some("B"), "CT-06: the clipboard still holds B");
        std::thread::sleep(Duration::from_millis(1_000));
        expect(&l, "CT-06 B stays gone", &["C"], &["A", "F1"]);
        // CT-07: 取消, the default on every path (04-preferences' D1): Enter on the check box cancels.
        l.choose_clear("清空文件");
        press(VK_RETURN);
        l.wait("CT-07 dialog closed", |s| s.dialog.is_none());
        assert!(l.shown(), "CT-07: the history stays");
        expect(&l, "CT-07", &["C"], &["A", "F1"]);
        // CT-08 to CT-10: 清空, reached with Tab from the check box (D1).
        l.choose_clear("清空文件");
        press(VK_TAB);
        press(VK_RETURN);
        expect(&l, "CT-08", &["C"], &["A"]);
        l.choose_clear("清空全部");
        press(VK_TAB);
        press(VK_RETURN);
        expect(&l, "CT-09", &["C"], &[]);
        l.choose_clear("清空全部");
        press(VK_SPACE);
        press(VK_TAB);
        press(VK_RETURN);
        expect(&l, "CT-10", &[], &[]);
        press(VK_ESCAPE);
        l.wait_hidden("hidden");
        let s = l.history();
        let s = l.wait("CT-10 empty state", |t| t.hstatus.is_some() && t.hplace == s.hplace);
        assert_eq!(s.hstatus.as_deref(), Some("剪贴板历史为空"));
        assert_eq!(clipboard_text().as_deref(), Some("B"), "REQ-295: the clipboard is not changed by a clear");
        press(VK_ESCAPE);
    }

    // ------------------------------------------------------------------------- 4.1, 4.5 and 4.7 with a take

    /// CK-02 (REQ-215, REQ-281): plain text with rich and web formats beside it is taken as plain text: a rich
    /// edit box that applies no style gets `标题` with no bold and no link.
    #[test]
    fn ck_02_rich_text_is_taken_as_plain_text() {
        let _one = serial();
        let _clip = Clipboard::save();
        let _desk = Desk::new();
        let e1 = ProbeEditor::new("richedit", "e1", 140, 160);
        let setup = Setup::new("ck02");
        let l = start(&setup);
        let text: Vec<u8> = "标题".encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
        // Bold and a link; the two characters as RTF's decimal escapes of U+6807 and U+9898.
        let rtf = format!(
            r#"{{\rtf1\ansi{{\field{{\*\fldinst HYPERLINK "https://example.invalid/"}}{{\fldrslt{{\b \u{}?\u{}?}}}}}}}}"#,
            0x6807, 0x9898
        )
        .into_bytes();
        let fragment = r#"<a href="https://example.invalid/"><b>标题</b></a>"#;
        let head = |a: usize, b: usize, c: usize, d: usize| format!("Version:0.9\r\nStartHTML:{a:010}\r\nEndHTML:{b:010}\r\nStartFragment:{c:010}\r\nEndFragment:{d:010}\r\n");
        let head_len = head(0, 0, 0, 0).len();
        let start_frag = head_len + "<html><body><!--StartFragment-->".len();
        let end_frag = start_frag + fragment.len();
        let end = end_frag + "<!--EndFragment--></body></html>".len();
        let html = format!("{}<html><body><!--StartFragment-->{fragment}<!--EndFragment--></body></html>", head(head_len, end, start_frag, end_frag));
        set_clipboard_formats(&[(13, text), (register_format("Rich Text Format"), rtf), (register_format("HTML Format"), html.into_bytes())]);
        std::thread::sleep(Duration::from_millis(300));
        e1.focus();
        let s = rows_now(&l, "CK-02 one row", 1);
        assert_eq!((s.hrows[0].kind.as_str(), s.hrows[0].text.as_str()), ("文本", "标题"), "CK-02: a text item");
        press(VK_RETURN);
        l.wait_hidden("CK-02 hidden");
        assert!(wait_until(WAIT, || e1.text().trim_end() == "标题"), "CK-02: 标题 pasted; it has {:?}", e1.text());
        assert_eq!(e1.rich_report(), 0, "CK-02: no bold and no link");
    }

    /// CG-01 and CG-02 (REQ-240): 1,048,576 letters are kept, previewed to the end and pasted whole; one more is
    /// not kept, and a paste by hand still gets them all.
    #[test]
    fn cg_01_cg_02_the_largest_text() {
        let _one = serial();
        let _clip = Clipboard::save();
        let _desk = Desk::new();
        let e1 = ProbeEditor::new("raw", "e1", 140, 160);
        let setup = Setup::new("cg01");
        let l = start(&setup);
        const MAX: usize = 1_048_576;
        set_clipboard_units(Some(&vec![u16::from(b'a'); MAX]));
        std::thread::sleep(Duration::from_millis(1_000));
        e1.focus();
        let s = rows_now(&l, "CG-01 kept", 1);
        assert_eq!(s.hreadouts[0], 1);
        let s = l.wait_for(Duration::from_secs(10), "CG-01 preview", |t| t.hscroll.len() == 3);
        let pieces = s.hscroll[1];
        assert_eq!(s.hscroll[2], MAX - (pieces - 1) * 4_096, "the last piece's length");
        let rc = rect_of(l.hwnd);
        // The wheel's delta is 16 bits wide: at most 273 notches in one event.
        for _ in 0..400 {
            if l.state().hscroll.first() == Some(&(pieces - 1)) {
                break;
            }
            wheel_at(rc.right - 120, (rc.top + rc.bottom) / 2, -270);
        }
        l.wait_for(Duration::from_secs(1), "CG-01: the preview scrolls to its last line", |t| t.hscroll.first() == Some(&(pieces - 1)));
        chord(VK_CONTROL, VK_RETURN);
        l.wait_hidden("CG-01 hidden");
        assert!(wait_until(Duration::from_secs(10), || e1.units().len() == MAX), "CG-01: the whole text pasted; {} units", e1.units().len());
        assert!(e1.units().iter().all(|u| *u == u16::from(b'a')));
        // CG-02.
        send_to(e1.text_box, 0x000C, 0);
        set_clipboard_units(Some(&vec![u16::from(b'a'); MAX + 1]));
        std::thread::sleep(Duration::from_millis(1_500));
        ctrl(b'V');
        assert!(wait_until(Duration::from_secs(10), || e1.units().len() == MAX + 1), "CG-02: the clipboard still gives every character");
        let s = rows_now(&l, "CG-02 not kept", 1);
        assert_eq!(s.hreadouts[0], 1, "CG-02: nothing added, no placeholder");
        press(VK_ESCAPE);
    }

    /// CQ-33 (REQ-220): an unpaired surrogate shows as U+FFFD, is found by it, and is taken as it was.
    #[test]
    fn cq_33_an_unpaired_surrogate_is_taken_as_it_was() {
        let _one = serial();
        let _clip = Clipboard::save();
        let _desk = Desk::new();
        let setup = Setup::new("cq33");
        let l = start(&setup);
        let item = [0x61u16, 0xD800, 0x62];
        set_clipboard_units(Some(&item));
        std::thread::sleep(Duration::from_millis(300));
        put_uncollected_text("other");
        let s = rows_now(&l, "CQ-33 one row", 1);
        assert_eq!(s.hrows[0].text, "a\u{FFFD}b", "CQ-33: the row");
        l.wait("CQ-33 preview", |t| t.hpreview.as_deref().is_some_and(|p| p.ends_with("\tlines\t1\ta\u{FFFD}b")));
        let s = l.history_search("a\u{FFFD}b");
        assert_eq!(s.hrows.len(), 1, "CQ-33: found");
        chord(VK_SHIFT, VK_RETURN);
        l.wait_hidden("CQ-33 copied");
        assert!(wait_until(WAIT, || clipboard_units().as_deref() == Some(&item[..])), "CQ-33: {:?}", clipboard_units());
    }

    /// CQ-34 (REQ-260, REQ-220): the six other line breaks show as spaces in the row and are taken unchanged.
    #[test]
    fn cq_34_other_line_breaks_are_taken_unchanged() {
        let _one = serial();
        let _clip = Clipboard::save();
        let _desk = Desk::new();
        let setup = Setup::new("cq34");
        let l = start(&setup);
        let item = units("a\u{B}b\u{C}c\u{85}d\u{2028}e\u{2029}f\ng");
        set_clipboard_units(Some(&item));
        std::thread::sleep(Duration::from_millis(300));
        put_uncollected_text("other");
        let s = rows_now(&l, "CQ-34 one row", 1);
        assert_eq!(s.hrows[0].text, "a b c d e f g", "CQ-34: the row");
        let s = l.history_search("g");
        assert_eq!(s.hrows.len(), 1, "CQ-34: found");
        chord(VK_SHIFT, VK_RETURN);
        l.wait_hidden("CQ-34 copied");
        assert!(wait_until(WAIT, || clipboard_units().as_deref() == Some(&item[..])), "CQ-34: {:?}", clipboard_units());
    }

    // ------------------------------------------------------------------------------------ menus and keys

    /// REQ-276, REQ-277: a right-click on a row highlights it and opens its item menu with each entry's key; Esc
    /// closes it with the history still in front; the menu's 置顶, 取消置顶 and 删除 act.
    #[test]
    fn req_276_the_item_menu_by_right_click_and_from_the_keyboard() {
        let _one = serial();
        let _clip = Clipboard::save();
        let _desk = Desk::new();
        let setup = Setup::new("r276");
        let l = start(&setup);
        copy_all(&["two", "one"]);
        let s = rows_now(&l, "two rows", 2);
        let dpi = ft_launcher_win::monitors::enumerate().infos[s.hplace[0] as usize].dpi;
        click_client(l.hwnd, dpi.px(120), dpi.px(56 + 44 + 22), true);
        let s = l.wait("the item menu", |t| t.menu.is_some());
        assert_eq!(s.hselected, Some(1), "the right-clicked row is highlighted");
        assert_eq!(s.menu.unwrap(), strs(&["粘贴  Ctrl+Enter", "仅复制  Shift+Enter", "置顶  Ctrl+P", "删除  Ctrl+D"]));
        press(VK_ESCAPE);
        l.wait("menu closed", |t| t.menu.is_none());
        assert!(l.shown() && wait_until(WAIT, || foreground() == l.hwnd), "the history stays in front");
        l.choose_history("置顶");
        l.wait("pinned from the menu", |t| zones(t) == (strs(&["two"]), strs(&["one"])));
        let items = l.choose_history("取消置顶");
        assert!(items.contains(&"取消置顶  Ctrl+P".to_string()), "{items:?}");
        l.wait("unpinned", |t| zones(t) == (strs(&[]), strs(&["two", "one"])));
        l.choose_history("删除");
        l.wait("deleted", |t| row_texts(t) == vec!["one"]);
        press(VK_ESCAPE);
    }
}

/// 03's actions in the result area (K-06 to K-11, spec 2.8). The test build hands no address to a browser and no
/// network path to Explorer: it records them, and the state file reports them as `opened` and `explorer` lines.
/// Only K-09 opens real file manager windows, on the test's own folder, and closes them.
mod actions {
    use super::*;
    use ft_launcher_core::placement::Dpi;
    use ft_launcher_win::windows::Win32::UI::HiDpi::GetDpiForWindow;
    use ft_launcher_win::windows::Win32::UI::Input::KeyboardAndMouse::VK_DOWN;

    const SEARCHES: [&str; 3] = ["用必应搜索", "用Google搜索", "用百度搜索"];

    fn action_names(s: &State) -> Vec<&str> {
        s.actions.iter().map(|a| a.name.as_str()).collect()
    }

    fn pick(list: &str, index: usize) -> Option<(String, usize)> {
        Some((list.to_string(), index))
    }

    /// The text a percent-encoded query value stands for.
    fn decoded(value: &str) -> String {
        let b = value.as_bytes();
        let mut out = Vec::new();
        let mut i = 0;
        while i < b.len() {
            if b[i] == b'%' && i + 2 < b.len() {
                out.push(u8::from_str_radix(&value[i + 1..i + 3], 16).expect("two hex digits after %"));
                i += 3;
            } else {
                out.push(b[i]);
                i += 1;
            }
        }
        String::from_utf8(out).expect("UTF-8")
    }

    /// K-06: the address, with `https://` added, is handed over once Enter has hidden the window.
    #[test]
    fn k06_open_url_hands_the_address_over() {
        let _one = serial();
        let _desk = Desk::new();
        let setup = Setup::new("k06");
        let l = setup.start();
        l.summon();
        let s = l.search("github.com/rust-lang");
        assert_eq!(s.actions.first().map(|a| (a.kind.as_str(), a.target.as_str())), Some(("open-url", "https://github.com/rust-lang")), "K-06: {:?}", s.actions);
        assert_eq!(s.pick, pick("action", 0), "REQ-301: the first line is selected");
        press(VK_RETURN);
        l.wait_hidden("K-06: Enter hides the window");
        let s = l.wait("K-06: the address handed over", |s| !s.opened.is_empty());
        assert_eq!(s.opened, ["https://github.com/rust-lang"]);
        assert!(!l.notice_shown(), "no failure");
    }

    /// K-07: a number, a version and text with a space are not addresses; each gets the three web searches.
    #[test]
    fn k07_no_open_url_for_numbers_versions_and_spaces() {
        let _one = serial();
        let _desk = Desk::new();
        let setup = Setup::new("k07");
        let l = setup.start();
        l.summon();
        for q in ["3.14", "v1.2", "hello world.com"] {
            l.clear();
            let s = l.search(q);
            assert!(s.actions.iter().all(|a| a.section == "WebSearch" && a.kind == "web-search"), "K-07 {q}: {:?}", s.actions);
            assert_eq!(action_names(&s), SEARCHES, "K-07 {q}");
            assert!(s.actions.iter().all(|a| a.target == q), "K-07 {q}: each searches the text");
        }
    }

    /// K-08: the entry comes first and is selected; open URL is the next line down.
    #[test]
    fn k08_the_entry_comes_before_open_url() {
        let _one = serial();
        let _desk = Desk::new();
        let setup = Setup::new("k08");
        let file = setup.root.dir("docs").join("readme.txt");
        std::fs::write(&file, b"K-08").unwrap();
        setup.write_user_data(&user_with(&[(&file, false)]));
        let l = setup.start();
        l.summon();
        let s = l.search("readme.txt");
        assert_eq!(s.names(), ["readme.txt"], "K-08: the entry");
        assert_eq!(s.pick, pick("row", 0), "K-08: the entry is the first line, selected");
        assert_eq!(s.actions.first().map(|a| a.name.as_str()), Some("打开网址"), "{:?}", s.actions);
        press(VK_DOWN);
        l.wait("K-08: open URL right after the entry", |s| s.pick == pick("action", 0));
    }

    /// K-09: a folder opens in the file manager; a file opens its folder with the file selected. On the test's own
    /// folder, since `D:` may not exist on the desk; every file manager window the test opened there is closed, also
    /// when an assertion fails midway.
    #[test]
    fn k09_go_to_path_opens_a_folder_and_selects_a_file() {
        let _one = serial();
        let _desk = Desk::new();
        let setup = Setup::new("k09");
        let folder = setup.root.dir("资料");
        let file = folder.join("周报.txt");
        std::fs::write(&file, b"K-09").unwrap();
        let opened_here = OpenedOn::new(&folder);
        let before = &opened_here.before;
        let l = setup.start();
        l.summon();
        let s = l.search(&folder.display().to_string());
        assert_eq!(s.actions.first().map(|a| a.kind.as_str()), Some("go-to-path"), "{:?}", s.actions);
        press(VK_RETURN);
        l.wait_hidden("K-09: Enter hides the window");
        let mut seen = Vec::new();
        let opened = wait_until(Duration::from_secs(10), || {
            seen = new_folder_windows(before, &folder);
            !seen.is_empty()
        });
        let mut selected = false;
        if opened {
            l.summon();
            l.clear();
            l.search(&file.display().to_string());
            press(VK_RETURN);
            l.wait_hidden("K-09: Enter hides the window");
            selected = wait_until(Duration::from_secs(10), || {
                seen = new_folder_windows(before, &folder);
                seen.iter().any(|w| w.selected.len() == 1 && same_path(&w.selected[0], &file))
            });
        }
        assert!(opened, "K-09: the folder opens in the file manager");
        assert!(selected, "K-09: the file's folder opens with the file selected; got {seen:?}");
        assert!(!l.notice_shown(), "no failure");
    }

    /// K-10: a path that does not exist gives a notice, records nothing, and the focus goes back to the window in
    /// front at summon (REQ-306), since nothing opened.
    #[test]
    fn k10_a_missing_path_fails_visibly_and_records_nothing() {
        let _one = serial();
        let desk = Desk::new();
        let setup = Setup::new("k10");
        let missing = setup.root.0.join("不存在");
        let l = setup.start();
        l.summon();
        let s = l.search(&missing.display().to_string());
        assert_eq!(s.actions.first().map(|a| a.kind.as_str()), Some("go-to-path"), "{:?}", s.actions);
        press(VK_RETURN);
        l.wait_hidden("K-10: Enter hides the window");
        l.wait_notice("K-10: the failure notice", "无法前往");
        assert!(l.notice_shown(), "K-10: the notice is on screen");
        assert!(
            wait_until(WAIT, || foreground() == desk.editor),
            "REQ-306: the editor has the focus back after the failure; {}\n{}\ntimeline:\n{}",
            person_report(),
            desk_report(),
            timeline()
        );
        l.summon();
        l.clear();
        let s = l.wait_shown("the empty view", |s| s.text.is_empty());
        assert!(s.section("Recent").is_empty(), "K-10: nothing new in the recent area: {:?}", s.rows);
        assert!(s.opened.is_empty() && s.explorer.is_empty(), "nothing handed over");
    }

    /// K-11 and REQ-304: a click on 用必应搜索 searches the whole text; the query value decodes to it, and the
    /// address has no other parameter.
    #[test]
    fn k11_web_search_encodes_the_whole_text() {
        let _one = serial();
        let _desk = Desk::new();
        let setup = Setup::new("k11");
        let l = setup.start();
        l.summon();
        let text = "a&b #1 中文";
        let s = l.search(text);
        assert!(s.rows.is_empty(), "no entry above the actions: {:?}", s.rows);
        assert_eq!(action_names(&s), SEARCHES, "K-11: the web searches only");
        // SAFETY: plain query on the launcher's window.
        let dpi = Dpi(unsafe { GetDpiForWindow(l.hwnd) });
        click_client(l.hwnd, dpi.px(200), dpi.px(56 + 22), false);
        l.wait_hidden("REQ-304: a click runs the action and hides the window");
        let s = l.wait("K-11: the address handed over", |s| !s.opened.is_empty());
        assert_eq!(s.opened.len(), 1, "{:?}", s.opened);
        let address = &s.opened[0];
        let value = address.strip_prefix("https://www.bing.com/search?q=").unwrap_or_else(|| panic!("K-11: {address}"));
        assert!(!value.contains(['&', '#', ' ', '?']), "K-11: no other parameter or fragment: {address}");
        assert_eq!(decoded(value), text, "K-11: {address}");
    }

    /// Spec 2.8 and the operator's decision 7.3: `actions.json` applies while the window shows; a file that does not
    /// parse leaves the last good settings in force.
    #[test]
    fn actions_json_applies_while_running() {
        let _one = serial();
        let _desk = Desk::new();
        let setup = Setup::new("actions-json");
        let l = setup.start();
        l.summon();
        let s = l.search("abc");
        assert_eq!(action_names(&s), SEARCHES);
        setup.write_actions_json(
            r#"{ "v": 1, "data": { "engines": [
                { "name": "必应", "template": "https://www.bing.com/search?q={q}", "enabled": false },
                { "name": "Google", "template": "https://www.google.com/search?q={q}", "enabled": true },
                { "name": "百度", "template": "https://www.baidu.com/s?wd={q}", "enabled": false } ] } }"#,
        );
        l.wait_shown("only Google's search", |s| action_names(s) == ["用Google搜索"]);
        setup.write_actions_json(r#"{ "v": 1, "data": { "disabled": ["web-search", "open-url"] } }"#);
        let s = l.wait_shown("no action line", |s| s.actions.is_empty());
        assert!(s.status.is_some(), "no match shows: {:?}", s.status);
        setup.write_actions_json("{ broken");
        assert!(wait_until(WAIT, || l.log_text().contains("action settings file changed but could not be used")), "the bad file is logged");
        let s = l.state();
        assert!(s.actions.is_empty(), "the last good settings stay: {:?}", s.actions);
        assert!(l.shown());
    }
}

/// 03's named actions on the real window, in a desktop-tests build: power actions reach the build's recorder
/// (`ran`), never the system. Every test proves the build before any input.
mod named_actions {
    use super::*;
    use ft_launcher_core::placement::Dpi;
    use ft_launcher_win::windows::Win32::UI::HiDpi::GetDpiForWindow;
    use ft_launcher_win::windows::Win32::UI::Input::KeyboardAndMouse::VK_DOWN;

    fn pinned(ids: &[&str]) -> UserData {
        UserData { pinned: ids.iter().map(|id| EntryKey::new(format!("action|{id}"))).collect(), ..UserData::default() }
    }

    /// The section and id of every action line.
    fn named(s: &State) -> Vec<(&str, &str)> {
        s.actions.iter().map(|a| (a.section.as_str(), a.kind.as_str())).collect()
    }

    /// The client point in the middle of the `line`-th line of the view, counted from the first shown.
    fn line_point(l: &Launcher, line: usize) -> (i32, i32) {
        // SAFETY: plain query on the launcher's window.
        let dpi = Dpi(unsafe { GetDpiForWindow(l.hwnd) });
        (dpi.px(200), dpi.px(56 + 44 * line as u32 + 22))
    }

    /// The line of the view an action's line is on.
    fn line_of(s: &State, kind: &str) -> usize {
        let j = s.actions.iter().position(|a| a.kind == kind).unwrap_or_else(|| panic!("{kind} in {:?}", s.actions));
        s.lines.iter().enumerate().filter(|(_, k)| *k == "action").nth(j).map(|(i, _)| i).expect("its line")
    }

    /// K-01: `suoping` finds 锁屏 first; Enter hides, gives the focus back and locks, with no confirm step. 锁屏 is
    /// recent afterwards.
    #[test]
    fn k01_suoping_locks_and_gives_the_focus_back() {
        let _one = serial();
        let mut setup = Setup::new("k01");
        // Summoned again, the window shows the recent area, not the last text.
        setup.settings.input_retention = InputRetention::Immediately;
        let l = setup.start_test_build();
        // The build marker is checked above, before the editor probe's click or any other input.
        let desk = Desk::new();
        l.summon();
        let s = l.search("suoping");
        assert_eq!(named(&s).first(), Some(&("Results", "lock")), "K-01: {:?}", s.actions);
        assert_eq!(s.pick, Some(("action".to_string(), 0)), "the first line is selected");
        press(VK_RETURN);
        l.wait_hidden("K-01: Enter hides the window");
        let s = l.wait("K-01: locked", |s| !s.ran.is_empty());
        assert_eq!(s.ran, ["lock"]);
        assert_eq!(s.confirm, None, "no confirm step");
        assert!(wait_until(WAIT, || foreground() == desk.editor), "K-01: the focus goes back");
        l.summon();
        let s = l.wait_shown("锁屏 recent", |s| named(s).contains(&("Recent", "lock")));
        assert_eq!(s.ran, ["lock"], "nothing more ran");
    }

    /// K-02: Enter on 关机 shows the step with Cancel selected; Esc closes it, nothing runs, and 01's rule follows.
    #[test]
    fn k02_shut_down_asks_and_escape_cancels() {
        let _one = serial();
        let setup = Setup::new("k02");
        let l = setup.start_test_build();
        // The build marker is checked above, before the editor probe's click or any other input.
        let _desk = Desk::new();
        l.summon();
        l.search("关机");
        press(VK_RETURN);
        let s = l.wait_step("K-02: the step");
        assert_eq!(s.confirm, Some(("shut-down".to_string(), "cancel".to_string())), "K-02: Cancel selected");
        assert!(s.ran.is_empty());
        press(VK_ESCAPE);
        let s = l.wait_shown("K-02: Esc closes the step and clears the text", |s| s.confirm.is_none() && s.text.is_empty());
        assert!(s.ran.is_empty(), "K-02: nothing ran");
        std::thread::sleep(Duration::from_millis(500));
        assert!(l.state().ran.is_empty() && l.shown());
    }

    /// K-03: Enter held down for two seconds opens the step and stays there: no repeat confirms.
    #[test]
    fn k03_a_held_enter_stays_at_the_confirm() {
        let _one = serial();
        let setup = Setup::new("k03");
        let l = setup.start_test_build();
        // The build marker is checked above, before the editor probe's click or any other input.
        let _desk = Desk::new();
        l.summon();
        l.search("关机");
        hold(VK_RETURN, Duration::from_secs(2));
        let s = l.wait_step("K-03: the step");
        assert_eq!(s.confirm, Some(("shut-down".to_string(), "cancel".to_string())), "K-03: still on Cancel");
        std::thread::sleep(Duration::from_millis(500));
        let s = l.state();
        assert!(s.ran.is_empty() && l.shown(), "K-03: nothing ran: {:?}", s.ran);
        press(VK_ESCAPE);
        l.wait("closed", |s| s.confirm.is_none());
    }

    /// K-04: a pinned 重启 asks from the pinned area too; Down, then Enter runs it.
    #[test]
    fn k04_a_pinned_restart_asks_from_the_pinned_area() {
        let _one = serial();
        let setup = Setup::new("k04");
        setup.write_user_data(&pinned(&["restart"]));
        let l = setup.start_test_build();
        // The build marker is checked above, before the editor probe's click or any other input.
        let _desk = Desk::new();
        let s = l.summon();
        assert_eq!(named(&s), [("Pinned", "restart")], "K-04");
        assert_eq!(s.pick, Some(("action".to_string(), 0)));
        press(VK_RETURN);
        let s = l.wait_step("K-04: the step");
        assert_eq!(s.confirm, Some(("restart".to_string(), "cancel".to_string())));
        assert!(s.ran.is_empty(), "K-04: not before the confirm");
        press(VK_DOWN);
        l.wait("Proceed selected", |s| s.confirm.as_ref().is_some_and(|c| c.1 == "proceed"));
        press(VK_RETURN);
        l.wait_hidden("K-04: confirmed");
        let s = l.wait("K-04: restarted", |s| !s.ran.is_empty());
        assert_eq!(s.ran, ["restart"]);
    }

    /// K-05: 注销 runs only after the confirm, and only once what was saved before is on disk: the pin made just
    /// before is in the data file when the action is recorded.
    #[test]
    fn k05_sign_out_runs_only_after_confirm_with_state_on_disk() {
        let _one = serial();
        let setup = Setup::new("k05");
        let l = setup.start_test_build();
        // The build marker is checked above, before the editor probe's click or any other input.
        let _desk = Desk::new();
        l.summon();
        let s = l.search("注销");
        assert_eq!(named(&s).first(), Some(&("Results", "sign-out")));
        let items = l.choose("固定");
        assert_eq!(items, ["固定"], "a named row's menu");
        l.wait_shown("pinned", |s| s.menu.is_none());
        press(VK_RETURN);
        let s = l.wait_step("K-05: the step");
        assert_eq!(s.confirm, Some(("sign-out".to_string(), "cancel".to_string())));
        assert!(s.ran.is_empty(), "K-05: not before the confirm");
        press(VK_DOWN);
        press(VK_RETURN);
        l.wait_hidden("K-05: confirmed");
        l.wait("K-05: signed out", |s| s.ran == ["sign-out"]);
        let disk = std::fs::read_to_string(setup.data.join(ft_launcher_core::persist::USER_DATA_FILE)).expect("the data file");
        assert!(disk.contains("action|sign-out"), "K-05: the pin is on disk when the action runs: {disk}");
    }

    /// K-25: with 关机 switched off it is gone from the results, the pinned area and the recent area alike. A pinned
    /// entry stays out of the recent area, so 关机 starts recent, then is pinned by its menu.
    #[test]
    fn k25_a_switched_off_shut_down_is_hidden_everywhere() {
        let _one = serial();
        let setup = Setup::new("k25");
        let recent = |ids: &[&str]| -> Vec<EntryKey> { ids.iter().map(|id| EntryKey::new(format!("action|{id}"))).collect() };
        setup.write_user_data(&UserData { recents: recent(&["shut-down", "lock"]), ..pinned(&["restart"]) });
        setup.write_actions_json(r#"{ "v": 1, "data": { "disabled": ["shut-down"] } }"#);
        let l = setup.start_test_build();
        // The build marker is checked above, before the editor probe's click or any other input.
        let _desk = Desk::new();
        let s = l.summon();
        assert_eq!(named(&s), [("Pinned", "restart"), ("Recent", "lock")], "K-25: not recent any more on screen");
        for q in ["关机", "Shutdown", "guanji"] {
            l.clear();
            let s = l.search(q);
            assert!(s.actions.iter().all(|a| a.kind != "shut-down"), "K-25 {q}: {:?}", s.actions);
        }
        setup.write_actions_json(r#"{ "v": 1, "data": { "disabled": [] } }"#);
        l.clear();
        l.wait_shown("switched on again, it is recent again", |s| named(s).contains(&("Recent", "shut-down")));
        let s = l.search("关机");
        assert_eq!(named(&s).first(), Some(&("Results", "shut-down")));
        assert_eq!(l.choose("固定"), ["固定"], "a named row's menu");
        l.wait_shown("pinned", |s| s.menu.is_none());
        l.clear();
        l.wait_shown("pinned, not recent", |s| named(s).contains(&("Pinned", "shut-down")) && !named(s).contains(&("Recent", "shut-down")));
        setup.write_actions_json(r#"{ "v": 1, "data": { "disabled": ["shut-down"] } }"#);
        l.wait_shown("K-25: not pinned any more on screen", |s| named(s) == [("Pinned", "restart"), ("Recent", "lock")]);
        assert!(l.state().ran.is_empty());
    }

    /// 清空使用历史 asks first; confirmed, the recent area is empty and the pins stay.
    #[test]
    fn clear_usage_history_confirms_then_clears() {
        let _one = serial();
        let mut setup = Setup::new("clear-usage");
        setup.settings.input_retention = InputRetention::Immediately;
        setup.write_user_data(&pinned(&["restart"]));
        let l = setup.start_test_build();
        // The build marker is checked above, before the editor probe's click or any other input.
        let _desk = Desk::new();
        l.summon();
        l.search("锁屏");
        press(VK_RETURN);
        l.wait("locked", |s| s.ran == ["lock"]);
        l.summon();
        l.wait_shown("锁屏 recent", |s| named(s).contains(&("Recent", "lock")));
        l.search("清空使用历史");
        press(VK_RETURN);
        let s = l.wait_step("the step");
        assert_eq!(s.confirm, Some(("clear-usage-history".to_string(), "cancel".to_string())));
        press(VK_DOWN);
        press(VK_RETURN);
        l.wait_hidden("confirmed: the window hides");
        l.summon();
        let s = l.wait_shown("cleared", |s| !named(s).iter().any(|(section, _)| *section == "Recent"));
        assert_eq!(named(&s), [("Pinned", "restart")], "the pins stay");
        assert_eq!(s.ran, ["lock"], "clearing is no power action");
    }

    /// SAFE-301: a step is void once the window hides; summoned again, Enter starts over at Cancel.
    #[test]
    fn safe301_a_confirm_is_void_after_hide_and_summon() {
        let _one = serial();
        let setup = Setup::new("safe301");
        setup.write_user_data(&pinned(&["restart"]));
        let l = setup.start_test_build();
        // The build marker is checked above, before the editor probe's click or any other input.
        let _desk = Desk::new();
        l.summon();
        press(VK_RETURN);
        l.wait_step("the step");
        press(VK_DOWN);
        l.wait("Proceed selected", |s| s.confirm.as_ref().is_some_and(|c| c.1 == "proceed"));
        hotkey();
        l.wait_hidden("the hotkey hides it");
        let s = l.summon();
        assert_eq!(s.confirm, None, "SAFE-301: the step is void");
        press(VK_RETURN);
        let s = l.wait_step("a new step");
        assert_eq!(s.confirm, Some(("restart".to_string(), "cancel".to_string())), "SAFE-301: from Cancel again");
        press(VK_RETURN);
        let s = l.wait_shown("Enter on Cancel closes it", |s| s.confirm.is_none());
        assert!(s.ran.is_empty(), "SAFE-301: nothing ran: {:?}", s.ran);
    }

    /// REQ-311 by mouse: a double-click on 关机 opens nothing; a press elsewhere voids a step; only a plain click on
    /// the proceed line, at least the double-click time after the step opened, runs it.
    #[test]
    fn clicks_never_slip_through() {
        let _one = serial();
        let setup = Setup::new("clicks");
        setup.write_user_data(&pinned(&["restart", "shut-down"]));
        let l = setup.start_test_build();
        // The build marker is checked above, before the editor probe's click or any other input.
        let _desk = Desk::new();
        let s = l.summon();
        assert_eq!(named(&s), [("Pinned", "restart"), ("Pinned", "shut-down")]);
        let (x, y) = line_point(&l, line_of(&s, "shut-down"));
        double_click_client(l.hwnd, x, y);
        std::thread::sleep(double_click_time() + Duration::from_millis(200));
        let s = l.state();
        assert_eq!((s.confirm.clone(), s.ran.clone()), (None, Vec::new()), "a double-click opens nothing");
        assert!(l.shown());
        l.search("关机");
        press(VK_RETURN);
        l.wait_step("the step");
        std::thread::sleep(double_click_time() + Duration::from_millis(200));
        // SAFETY: plain query on the launcher's window.
        let dpi = Dpi(unsafe { GetDpiForWindow(l.hwnd) });
        click_client(l.hwnd, dpi.px(8), dpi.px(28), false);
        l.wait_shown("a press on the input row voids the step", |s| s.confirm.is_none());
        press(VK_RETURN);
        l.wait_step("the step again");
        press(VK_DOWN);
        l.wait("Proceed selected", |s| s.confirm.as_ref().is_some_and(|c| c.1 == "proceed"));
        assert!(l.state().ran.is_empty());
        std::thread::sleep(double_click_time() + Duration::from_millis(200));
        let (x, y) = line_point(&l, 2);
        click_client(l.hwnd, x, y, false);
        l.wait_hidden("a deliberate click on the proceed line");
        let s = l.wait("shut down", |s| !s.ran.is_empty());
        assert_eq!(s.ran, ["shut-down"]);
    }
}

/// 03's attached content on the real window, in a desktop-tests build (REQ-325 to REQ-330, SAFE-303, K-12 to K-16).
/// Copies come from the kit's `Copier`, a window of the test process that owns what it copies as a real program
/// does; the kit's `copy_text` and `copy_files` copy with no owner, and are used only where bring-in is off. Every
/// test proves the build before any input.
mod attached_content {
    use super::*;
    use ft_launcher_win::windows::Win32::UI::HiDpi::GetDpiForWindow;
    use ft_launcher_win::windows::Win32::UI::Input::KeyboardAndMouse::{VIRTUAL_KEY, VK_BACK, VK_SHIFT};

    const SEARCHES: [&str; 3] = ["用必应搜索", "用Google搜索", "用百度搜索"];
    const BRING_IN_OFF: &str = r#"{ "v": 1, "data": { "bring_in_seconds": 0 } }"#;

    /// [`Setup::start_test_build`], then time for the clipboard thread to begin listening.
    fn start(setup: &Setup) -> Launcher {
        let l = setup.start_test_build();
        std::thread::sleep(Duration::from_millis(400));
        l
    }

    fn action_names(s: &State) -> Vec<&str> {
        s.actions.iter().map(|a| a.name.as_str()).collect()
    }

    fn text_line(text: &str) -> AttachedLine {
        AttachedLine { kind: "text".into(), count: text.chars().count(), label: text.into(), age_ms: None }
    }

    /// The attached line without its age.
    fn without_age(s: &State) -> Option<AttachedLine> {
        s.attached.clone().map(|a| AttachedLine { age_ms: None, ..a })
    }

    /// Summons the launcher and waits for the view of this showing, then a moment more: what a summon brings in is
    /// reported with the view of that summon, so a state read now has it or never will.
    fn summon_settled(l: &Launcher) -> State {
        l.summon();
        l.wait_shown("the launcher's view", |s| s.mode == "launcher");
        std::thread::sleep(Duration::from_millis(300));
        l.state()
    }

    /// What a view shows (its lines, rows, actions, status and pick), to compare one with another.
    fn view(s: &State) -> String {
        format!("{:#?}", (&s.lines, s.names(), &s.actions, &s.status, &s.pick))
    }

    fn hide(l: &Launcher) {
        press(VK_ESCAPE);
        l.wait_hidden("Esc on an empty box hides the window");
    }

    fn ctrl(letter: u8) {
        chord(VK_CONTROL, VIRTUAL_KEY(u16::from(letter)));
    }

    /// Every file under the test's folder (data, state file, log, stores) holding `needle` as UTF-8 or UTF-16, read
    /// once the launcher has ended. A folder or file that cannot be read fails the test: the scan never passes by
    /// not looking. It must have read the state file and the log.
    fn traces(setup: &Setup, needle: &str) -> Vec<String> {
        let forms: [Vec<u8>; 2] = [needle.as_bytes().to_vec(), needle.encode_utf16().flat_map(u16::to_le_bytes).collect()];
        let mut found = Vec::new();
        let mut read = Vec::new();
        let mut dirs = vec![setup.root.0.clone()];
        while let Some(dir) = dirs.pop() {
            let entries = std::fs::read_dir(&dir).unwrap_or_else(|e| panic!("the scan could not read {}: {e}", dir.display()));
            for e in entries {
                let path = e.unwrap_or_else(|e| panic!("the scan could not read an entry of {}: {e}", dir.display())).path();
                if path.is_dir() {
                    dirs.push(path);
                    continue;
                }
                let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("the scan could not read {}: {e}", path.display()));
                if forms.iter().any(|f| bytes.windows(f.len()).any(|w| w == f.as_slice())) {
                    found.push(path.display().to_string());
                }
                read.push(path);
            }
        }
        for must in [setup.state_file(), setup.data.join("launcher.log")] {
            assert!(read.iter().any(|p| same_path(p, &must)), "the scan did not read {}", must.display());
        }
        found
    }

    /// Closes the windows of the tool a test opened when dropped, also when an assertion fails first. The tool
    /// writes its record before its window appears, so the guard looks again for up to two seconds: it stops once
    /// it has closed a window and none is left, and otherwise when the two seconds are up.
    struct CloseTargets;

    impl Drop for CloseTargets {
        fn drop(&mut self) {
            let end = Instant::now() + Duration::from_secs(2);
            let mut closed = false;
            loop {
                let open: Vec<_> = windows_of("FtProbe", "ft-probe target").into_iter().filter(|&h| driven(h)).collect();
                if open.is_empty() && closed {
                    return;
                }
                for &h in &open {
                    close(h);
                }
                closed |= !open.is_empty();
                if Instant::now() >= end {
                    return;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        }
    }

    /// The screen's pixels in this rectangle (screen coordinates), as 32-bit pixels. A capture that fails panics
    /// saying so, never with pixels that are not the screen's.
    fn screen_pixels(x: i32, y: i32, w: i32, h: i32) -> Vec<u8> {
        use ft_launcher_win::windows::Win32::Graphics::Gdi::{
            BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC, GetDIBits, ReleaseDC, SelectObject, BITMAPINFO,
            BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, SRCCOPY,
        };
        assert!(w > 0 && h > 0, "an empty rectangle: {w} x {h}");
        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut buf = vec![0u8; (w * h * 4) as usize];
        // SAFETY: device contexts and a bitmap made and released here; the buffer is sized for the bitmap, which is
        // out of its device context when its bits are read, as `GetDIBits` requires.
        let (made, copied, lines) = unsafe {
            let screen = GetDC(None);
            let mem = CreateCompatibleDC(Some(screen));
            let bmp = CreateCompatibleBitmap(screen, w, h);
            let made = !screen.is_invalid() && !mem.is_invalid() && !bmp.is_invalid();
            let mut copied = false;
            let mut lines = 0;
            if made {
                let old = SelectObject(mem, bmp.into());
                copied = BitBlt(mem, 0, 0, w, h, Some(screen), x, y, SRCCOPY).is_ok();
                SelectObject(mem, old);
                lines = GetDIBits(mem, bmp, 0, h as u32, Some(buf.as_mut_ptr() as *mut _), &mut info, DIB_RGB_COLORS);
            }
            if !bmp.is_invalid() {
                let _ = DeleteObject(bmp.into());
            }
            if !mem.is_invalid() {
                let _ = DeleteDC(mem);
            }
            ReleaseDC(None, screen);
            (made, copied, lines)
        };
        assert!(made, "the screen capture failed: no device context or bitmap for {w} x {h}");
        assert!(copied, "the screen capture failed: BitBlt of {w} x {h} at ({x}, {y})");
        assert_eq!(lines, h, "the screen capture failed: GetDIBits read {lines} of {h} lines");
        buf
    }

    /// [`screen_pixels`] once two captures 150 ms apart agree.
    fn settled_pixels(x: i32, y: i32, w: i32, h: i32) -> Vec<u8> {
        let mut last = screen_pixels(x, y, w, h);
        for _ in 0..20 {
            std::thread::sleep(Duration::from_millis(150));
            let now = screen_pixels(x, y, w, h);
            if now == last {
                return now;
            }
            last = now;
        }
        panic!("the input row did not settle");
    }

    /// How many different colours these pixels hold.
    fn colours(pixels: &[u8]) -> usize {
        let mut seen: Vec<&[u8]> = pixels.chunks(4).collect();
        seen.sort_unstable();
        seen.dedup();
        seen.len()
    }

    /// K-12 and amendment 4: `hello` copied by a program and the window summoned within a second shows it as the
    /// chip, with only the three web searches, each on `hello`. The age the tap gave the copy agrees with this
    /// test's clock between the copy and the hotkey. Typing `bing` leaves 用必应搜索, and Enter searches `hello`.
    #[test]
    fn k12_brought_in_text_searches_with_bing() {
        let _one = serial();
        let _clip = Clipboard::save();
        let setup = Setup::new("k12");
        let l = start(&setup);
        // The build marker is checked above, before the editor probe's click or any other input.
        let _desk = Desk::new();
        let copier = Copier::new();
        let (before_copy, after_copy) = copier.copy_timed("hello");
        // The launcher's read of the copy lands within a few ms; the summon comes after it (REQ-325's 0 ≤ age).
        std::thread::sleep(Duration::from_millis(100));
        front_editor_if_needed();
        let before_hotkey = Instant::now();
        hotkey();
        let after_hotkey = Instant::now();
        let s = l.wait_shown("K-12: summoned with the copy", |s| s.attached.is_some());
        assert!(after_hotkey - before_copy < Duration::from_secs(1), "K-12: summoned within a second of the copy");
        assert_eq!(without_age(&s), Some(text_line("hello")), "K-12: the chip");
        // The copy's update was posted between `before_copy` and `after_copy`, the hotkey's between `before_hotkey`
        // and `after_hotkey`; both message times are tick counts, each up to one tick (at most 16 ms) behind the
        // moment, so their difference is off by less than one tick either way. Two ticks of tolerance.
        let age = i128::from(s.attached.as_ref().and_then(|a| a.age_ms).expect("amendment 4: the age at the summon"));
        let ms = |d: Duration| d.as_millis() as i128;
        let low = ms(before_hotkey - after_copy) - 32;
        let high = ms(after_hotkey - before_copy) + 32;
        assert!((low..=high).contains(&age), "amendment 4: the tap's age {age} ms is not within [{low}, {high}] ms of this test's clock");
        assert!(s.rows.is_empty(), "K-12: only content actions: {:?}", s.names());
        assert_eq!(action_names(&s), SEARCHES, "K-12: the three web searches");
        assert!(s.actions.iter().all(|a| a.kind == "web-search" && a.target == "hello"), "K-12: each on hello: {:?}", s.actions);
        let s = l.search("bing");
        assert_eq!(action_names(&s), ["用必应搜索", "取色"], "K-12: bing");
        assert_eq!(s.actions[0].target, "hello", "K-12: it searches the attached text");
        assert_eq!(s.pick, Some(("action".to_string(), 0)));
        press(VK_RETURN);
        l.wait_hidden("K-12: Enter hides the window");
        let s = l.wait("K-12: the address handed over", |s| !s.opened.is_empty());
        assert_eq!(s.opened, ["https://www.bing.com/search?q=hello"], "K-12: the search is for hello, not bing");
        assert!(!l.notice_shown(), "no failure");
    }

    /// K-12: with the chip, a name typed finds the entry and Enter opens it; Backspace in typed text removes a
    /// character and keeps the chip; on an empty box it removes the chip, and the view is the one without it. The
    /// chip is drawn: where it is, right of the caret's place in the plain box, the row is not plain background
    /// while it is attached, and is after Backspace.
    #[test]
    fn k12_names_backspace_and_the_areas() {
        let _one = serial();
        let _clip = Clipboard::save();
        let setup = Setup::new("k12-names");
        let tools = setup.root.dir("Tools");
        let exe = tools.join("tool.exe");
        probe_copy(&exe);
        setup.write_user_data(&user_with(&[(&exe, false)]));
        let l = start(&setup);
        // The build marker is checked above, before the editor probe's click or any other input.
        let _desk = Desk::new();
        let _tool = CloseTargets;
        let base = summon_settled(&l);
        assert_eq!(base.attached, None);
        let plain_box = rect_of(l.edit());
        hide(&l);
        let copier = Copier::new();
        copier.copy("hello");
        let s = summon_settled(&l);
        assert_eq!(without_age(&s), Some(text_line("hello")), "K-12: the chip");
        let chip_box = rect_of(l.edit());
        // SAFETY: plain query on the launcher's window.
        let caret = 12 * unsafe { GetDpiForWindow(l.hwnd) } as i32 / 96;
        let (x, y) = (plain_box.left + caret, chip_box.top + 2);
        let (w, h) = (chip_box.left - 2 - x, chip_box.bottom - 2 - y);
        assert!(w > 4 && h > 4, "the box moved right of the chip: {plain_box:?} → {chip_box:?}");
        let with_chip = settled_pixels(x, y, w, h);
        assert!(colours(&with_chip) > 1, "K-12: the chip is drawn left of the box");
        let s = l.search("tool");
        assert!(s.names().first().is_some_and(|n| n.starts_with("tool")), "K-12: the name is found: {:?}", s.names());
        press(VK_BACK);
        let s = l.wait("Backspace in typed text removes a character", |s| s.text == "too");
        assert!(s.attached.is_some(), "REQ-330: the chip stays while the box has text");
        press(VK_ESCAPE);
        let s = l.wait_shown("Esc clears the text", |s| s.text.is_empty());
        assert!(s.attached.is_some(), "Esc on typed text keeps the chip");
        assert_eq!(action_names(&s), SEARCHES);
        press(VK_BACK);
        let s = l.wait_shown("K-12: Backspace on the empty box removes the chip", |s| s.attached.is_none());
        assert_eq!(view(&s), view(&base), "K-12: the view without the chip");
        assert!(wait_until(WAIT, || rect_of(l.edit()) == plain_box), "the box is back where it was: {:?}", rect_of(l.edit()));
        let plain = settled_pixels(x, y, w, h);
        let background = screen_pixels(plain_box.right - caret, y, 1, 1);
        assert_eq!(colours(&plain), 1, "K-12: no chip drawn after Backspace");
        assert_eq!(&plain[..4], &background[..], "K-12: the row there is its plain background");
        assert_ne!(with_chip, plain);
        hide(&l);
        copier.copy("hello again");
        let s = summon_settled(&l);
        assert_eq!(without_age(&s), Some(text_line("hello again")));
        l.search("tool");
        press(VK_RETURN);
        assert!(wait_until(Duration::from_secs(5), || record(&setup).is_some()), "K-12: the entry opens with the chip shown");
        l.wait_hidden("hidden by the launch");
    }

    /// The same text copied again by a program is a new copy and is brought in again (the deliberate re-copy).
    #[test]
    fn k12_a_deliberate_recopy_is_brought_in_again() {
        let _one = serial();
        let _clip = Clipboard::save();
        let setup = Setup::new("k12-recopy");
        let l = start(&setup);
        // The build marker is checked above, before the editor probe's click or any other input.
        let _desk = Desk::new();
        let copier = Copier::new();
        copier.copy("same");
        assert_eq!(without_age(&summon_settled(&l)), Some(text_line("same")));
        hide(&l);
        copier.copy("same");
        assert_eq!(without_age(&summon_settled(&l)), Some(text_line("same")), "the re-copy is brought in");
    }

    /// K-13: hidden and summoned again at once, nothing is brought in again.
    #[test]
    fn k13_brought_in_once() {
        let _one = serial();
        let _clip = Clipboard::save();
        let setup = Setup::new("k13");
        let l = start(&setup);
        // The build marker is checked above, before the editor probe's click or any other input.
        let _desk = Desk::new();
        let copier = Copier::new();
        copier.copy("hello");
        assert_eq!(without_age(&summon_settled(&l)), Some(text_line("hello")));
        hide(&l);
        let s = summon_settled(&l);
        assert_eq!(s.attached, None, "K-13: not brought in again");
    }

    /// Risk 2 and the once-rule: the source's exit renders what it still owns, which gives an update with no
    /// owner; the content is the copy brought in already, and a summon right after brings nothing.
    #[test]
    fn k13_an_exit_render_is_the_same_copy() {
        let _one = serial();
        let _clip = Clipboard::save();
        let setup = Setup::new("k13-exit");
        let l = start(&setup);
        // The build marker is checked above, before the editor probe's click or any other input.
        let _desk = Desk::new();
        let copier = Copier::new();
        copier.copy_delayed("late");
        assert_eq!(without_age(&summon_settled(&l)), Some(text_line("late")), "a delayed copy is brought in");
        hide(&l);
        let before = clipboard_seq();
        copier.exit();
        assert!(
            wait_until(Duration::from_secs(1), || clipboard_seq() != before),
            "risk 2: the copier's exit changed nothing on the clipboard, so this test proves nothing"
        );
        std::thread::sleep(Duration::from_millis(150));
        let s = summon_settled(&l);
        assert_eq!(s.attached, None, "the exit render is the copy brought in already");
    }

    /// K-14: five seconds after the copy, past the default three, nothing is brought in.
    #[test]
    fn k14_five_seconds_later_nothing() {
        let _one = serial();
        let _clip = Clipboard::save();
        let setup = Setup::new("k14");
        let l = start(&setup);
        // The build marker is checked above, before the editor probe's click or any other input.
        let _desk = Desk::new();
        let copier = Copier::new();
        copier.copy("hello");
        std::thread::sleep(Duration::from_secs(5));
        let s = summon_settled(&l);
        assert_eq!(s.attached, None, "K-14");
    }

    /// K-15 and SAFE-303: a copy with 02's exclusion mark is not brought in, and its text is nowhere: not on the
    /// window (the state file reports it), not in the log, not in any file under the test's folder.
    #[test]
    fn k15_a_marked_copy_leaves_no_trace() {
        let _one = serial();
        let _clip = Clipboard::save();
        let setup = Setup::new("k15");
        let l = start(&setup);
        // The build marker is checked above, before the editor probe's click or any other input.
        let _desk = Desk::new();
        let copier = Copier::new();
        copier.copy_excluded("Pa55-示例");
        let s = summon_settled(&l);
        assert_eq!(s.attached, None, "K-15: not brought in");
        hide(&l);
        assert!(!l.log_text().contains("Pa55"), "K-15: the log");
        // Ended, so every file it wrote is complete and can be read.
        l.quit();
        assert_eq!(traces(&setup, "Pa55"), Vec::<String>::new(), "K-15: files holding the text");
    }

    /// K-15 with clipboard history recording off (REQ-327).
    #[test]
    fn k15_with_recording_off_too() {
        let _one = serial();
        let _clip = Clipboard::save();
        let mut setup = Setup::new("k15-off");
        setup.recording_off = true;
        let l = start(&setup);
        // The build marker is checked above, before the editor probe's click or any other input.
        let _desk = Desk::new();
        let copier = Copier::new();
        copier.copy_excluded("Pa55-示例");
        let s = summon_settled(&l);
        assert_eq!(s.attached, None, "K-15: not brought in");
        hide(&l);
        assert!(!l.log_text().contains("Pa55"), "K-15: the log");
        // Ended, so every file it wrote is complete and can be read.
        l.quit();
        assert_eq!(traces(&setup, "Pa55"), Vec::<String>::new(), "K-15: files holding the text");
    }

    /// K-16: 仅复制 of the history's `old`, then a summon at once: the take is this program's and is not brought in.
    /// `old` and then `other` were copied past the limit before, so only the take could be; the clipboard holds
    /// `other` until the take puts `old` there, so a take that did nothing fails the test.
    #[test]
    fn k16_copy_only_is_not_brought_in() {
        let _one = serial();
        let _clip = Clipboard::save();
        let setup = Setup::new("k16");
        let l = start(&setup);
        // The build marker is checked above, before the editor probe's click or any other input.
        let _desk = Desk::new();
        let copier = Copier::new();
        copier.copy("old");
        copier.copy("other");
        std::thread::sleep(Duration::from_millis(3200));
        l.history();
        let s = l.wait("the history's rows", |s| s.hrows.len() == 2 && s.hselected == Some(0));
        assert_eq!(s.hrows.iter().map(|r| r.text.as_str()).collect::<Vec<_>>(), ["other", "old"]);
        assert_eq!(clipboard_text().as_deref(), Some("other"));
        press(VK_DOWN);
        l.wait("old highlighted", |s| s.hselected == Some(1));
        let before = clipboard_seq();
        chord(VK_SHIFT, VK_RETURN);
        l.wait_hidden("K-16: the take hides the history");
        assert!(wait_until(WAIT, || clipboard_text().as_deref() == Some("old")), "K-16: the take put old on the clipboard");
        assert_ne!(clipboard_seq(), before, "K-16: the take wrote");
        let s = summon_settled(&l);
        assert_eq!(s.attached, None, "K-16: the take is not brought in");
    }

    /// REQ-327: with recording off, a copy is still brought in, and the history gets nothing.
    #[test]
    fn bring_in_works_with_recording_off() {
        let _one = serial();
        let _clip = Clipboard::save();
        let mut setup = Setup::new("bring-in-record-off");
        setup.recording_off = true;
        let l = start(&setup);
        // The build marker is checked above, before the editor probe's click or any other input.
        let _desk = Desk::new();
        let copier = Copier::new();
        copier.copy("hello");
        assert_eq!(without_age(&summon_settled(&l)), Some(text_line("hello")), "REQ-327: brought in");
        hide(&l);
        l.history();
        std::thread::sleep(Duration::from_millis(300));
        assert!(l.state().hrows.is_empty(), "recording off: no history row");
        press(VK_ESCAPE);
        l.wait_hidden("the history hidden");
    }

    /// Bring-in off: a copy changes nothing; the view after it is the view before it, as on `main`.
    #[test]
    fn bring_in_off_is_mains() {
        let _one = serial();
        let _clip = Clipboard::save();
        let setup = Setup::new("bring-in-off");
        setup.write_actions_json(BRING_IN_OFF);
        let l = start(&setup);
        // The build marker is checked above, before the editor probe's click or any other input.
        let _desk = Desk::new();
        let base = summon_settled(&l);
        hide(&l);
        let copier = Copier::new();
        copier.copy("hello");
        let s = summon_settled(&l);
        assert_eq!(s.attached, None, "off: nothing brought in");
        assert_eq!(view(&s), view(&base), "off: the view as before the copy");
    }

    /// REQ-328: Ctrl+V with files on the clipboard attaches them: the chip, the status line, the box moved right of
    /// the chip and still taking text. Bring-in is off, so only the paste attaches.
    #[test]
    fn ctrl_v_of_files_attaches_them() {
        let _one = serial();
        let _clip = Clipboard::save();
        let setup = Setup::new("paste-files");
        setup.write_actions_json(BRING_IN_OFF);
        let dir = setup.root.dir("资料");
        let l = start(&setup);
        // The build marker is checked above, before the editor probe's click or any other input.
        let _desk = Desk::new();
        copy_files(&[&dir.display().to_string()]);
        let s = summon_settled(&l);
        assert_eq!(s.attached, None);
        let before = rect_of(l.edit());
        ctrl(b'V');
        let s = l.wait_shown("REQ-328: the files attached", |s| s.attached.is_some());
        let files = AttachedLine { kind: "files".into(), count: 1, label: "资料".into(), age_ms: None };
        assert_eq!(s.attached, Some(files), "REQ-328: the chip");
        assert_eq!(s.text, "", "nothing pasted into the box");
        assert_eq!(action_names(&s), ["复制路径", "在终端打开"], "REQ-331, REQ-332: the file actions");
        assert_eq!(s.status, None, "no status line");
        let after = rect_of(l.edit());
        assert!(after.left > before.left, "the box moved right of the chip: {before:?} → {after:?}");
        type_text("ab");
        let s = l.wait("the box takes text", |s| s.text == "ab");
        assert!(s.attached.is_some());
    }

    /// Ctrl+V with text on the clipboard pastes into the box, and Ctrl+Z takes it back, as on `main`.
    #[test]
    fn ctrl_v_of_text_inserts_and_undoes_as_before() {
        let _one = serial();
        let _clip = Clipboard::save();
        let setup = Setup::new("paste-text");
        setup.write_actions_json(BRING_IN_OFF);
        let l = start(&setup);
        // The build marker is checked above, before the editor probe's click or any other input.
        let _desk = Desk::new();
        copy_text("xyz");
        assert_eq!(summon_settled(&l).attached, None);
        ctrl(b'V');
        let s = l.wait_shown("the text pasted", |s| s.text == "xyz");
        assert_eq!(s.attached, None, "text is never attached by a paste");
        ctrl(b'Z');
        l.wait_shown("Ctrl+Z undoes the paste", |s| s.text.is_empty());
    }

    /// Hiding drops what is attached even when the typed text is kept (input retention never).
    #[test]
    fn hiding_drops_it_even_when_the_input_is_kept() {
        let _one = serial();
        let _clip = Clipboard::save();
        let mut setup = Setup::new("hide-drops");
        setup.settings.input_retention = InputRetention::Never;
        let l = start(&setup);
        // The build marker is checked above, before the editor probe's click or any other input.
        let _desk = Desk::new();
        let copier = Copier::new();
        copier.copy("hello");
        assert_eq!(without_age(&summon_settled(&l)), Some(text_line("hello")));
        l.search("ab");
        hotkey();
        l.wait_hidden("the hotkey hides the window");
        let s = summon_settled(&l);
        assert_eq!(s.text, "ab", "the typed text is kept");
        assert_eq!(s.attached, None, "the chip is not");
    }
}

/// 03's file actions and the window in front (REQ-303, REQ-331 to REQ-333, SAFE-302, SAFE-305; K-17 to K-20, K-26).
/// Run with `cargo test --features desktop-tests --test desktop -- --test-threads=1 front_and_files::`, only in a
/// cleared slot. Terminal starts reach only the test's own probe copies (`Setup::helpers`); every other start is
/// recorded and starts nothing. The three tests that write the clipboard save its text and put it back.
mod front_and_files {
    use super::*;
    use ft_launcher_win::windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY;
    use std::path::{Path, PathBuf};

    const COPY: &str = "复制路径";
    const TERMINAL: &str = "在终端打开";

    /// A JSON string holding `s`.
    fn json_text(s: &str) -> String {
        let mut out = String::from('"');
        for c in s.chars() {
            match c {
                '"' => out.push_str("\\\""),
                '\\' => out.push_str("\\\\"),
                c => out.push(c),
            }
        }
        out.push('"');
        out
    }

    /// `actions.json` with bring-in off (a folder is attached only by a paste) and this terminal setting.
    fn actions_json(terminal: &str, custom: &str) -> String {
        format!(r#"{{ "v": 1, "data": {{ "bring_in_seconds": 0, "terminal": "{terminal}", "custom_command": {} }} }}"#, json_text(custom))
    }

    /// A path as the file system spells it, without the `\\?\` prefix.
    fn plain(p: &Path) -> String {
        let c = std::fs::canonicalize(p).unwrap().display().to_string();
        c.strip_prefix(r"\\?\").map(str::to_owned).unwrap_or(c)
    }

    /// A copy of the probe as the custom terminal, the only file this test's starts may run.
    fn helper(setup: &mut Setup) -> PathBuf {
        let exe = setup.root.dir("helpers").join("term.exe");
        probe_copy(&exe);
        setup.helpers = vec![exe.clone()];
        setup.write_actions_json(&actions_json("custom", &format!("\"{}\" {{path}}", plain(&exe))));
        exe
    }

    /// [`Setup::start_test_build`], before any input, then time for the clipboard thread to begin listening.
    fn start(setup: &Setup) -> Launcher {
        let l = setup.start_test_build();
        std::thread::sleep(Duration::from_millis(400));
        l
    }

    fn action_names(s: &State) -> Vec<&str> {
        s.actions.iter().map(|a| a.name.as_str()).collect()
    }

    /// Summons the launcher and attaches `folder` with a paste of files (REQ-328).
    fn attach(l: &Launcher, folder: &Path) -> State {
        copy_files(&[&folder.display().to_string()]);
        l.summon();
        l.wait_shown("the launcher's view", |s| s.mode == "launcher");
        chord(ft_launcher_win::windows::Win32::UI::Input::KeyboardAndMouse::VK_CONTROL, VIRTUAL_KEY(u16::from(b'V')));
        l.wait_shown("the folder attached", |s| s.attached.as_ref().is_some_and(|a| a.kind == "files" && a.count == 1))
    }

    /// Moves the highlight to the action named `name` and presses Enter; returns once the window hid. At most one
    /// Down per pick in the view and one more: a highlight that never gets there fails the test.
    fn run_action(l: &Launcher, name: &str) {
        let s = l.state();
        let i = s.actions.iter().position(|a| a.name == name).unwrap_or_else(|| panic!("{name} in {:?}", s.actions));
        let most = s.actions.len() + s.rows.len() + 1;
        let mut downs = 0;
        while l.state().pick != Some(("action".to_string(), i)) {
            assert!(downs < most, "the highlight did not reach {name} after {downs} Down presses: {:?}", l.state().pick);
            press(VK_DOWN);
            downs += 1;
            std::thread::sleep(Duration::from_millis(50));
        }
        press(VK_RETURN);
        l.wait_hidden("the action hides the window");
    }

    /// The helpers a test started from its own folder, ended when it ends, pass or fail. Made right after the test's
    /// `Setup`, so it drops before the folder is removed: their windows are closed and the processes waited for; at
    /// 5 s, any still running whose program lies in the test's folder (checked on the handle it is ended and waited
    /// through) is ended. The whole clean-up takes at most 7 s. What fails is said on stderr, naming no path.
    struct Targets(PathBuf);

    impl Targets {
        fn of(setup: &Setup) -> Targets {
            Targets(setup.root.0.clone())
        }
    }

    impl Drop for Targets {
        fn drop(&mut self) {
            let started = Instant::now();
            let (end_at, give_up) = (started + Duration::from_secs(5), started + Duration::from_secs(7));
            loop {
                close_targets();
                let (left, unread) = match own_processes_under(&self.0) {
                    Ok(found) => found,
                    Err(what) => {
                        eprintln!("helper clean-up failed: {what}; the test's helpers may still run");
                        return;
                    }
                };
                if unread > 0 {
                    eprintln!("helper clean-up: the program of {unread} process(es) could not be read; they were left alone");
                }
                if left.is_empty() {
                    return;
                }
                if Instant::now() >= end_at {
                    for p in &left {
                        if !p.end() {
                            eprintln!("helper clean-up: ending one of the test's helpers failed");
                        }
                    }
                    for p in &left {
                        if !p.wait(give_up.saturating_duration_since(Instant::now())) {
                            eprintln!("helper clean-up: one of the test's helpers had not ended within 7 s");
                        }
                    }
                    return;
                }
                drop(left);
                std::thread::sleep(Duration::from_millis(50));
            }
        }
    }

    /// What the helper wrote at its start: its start folder and its arguments.
    fn helper_record(setup: &Setup) -> Option<(String, Vec<String>)> {
        let text = record(setup)?;
        let mut cwd = None;
        let mut args = None;
        for line in text.lines() {
            match line.split_once('\t') {
                Some(("cwd", v)) => cwd = Some(v.to_string()),
                Some(("args", v)) => args = Some(v.split('\t').map(str::to_owned).collect()),
                _ => {}
            }
        }
        Some((cwd?, args?))
    }

    /// K-17: an attached folder whose name holds a space and `&` opens the custom terminal in it, with the folder
    /// as its one argument.
    #[test]
    fn k17_attached_folder_opens_the_custom_terminal_in_it() {
        let _one = serial();
        let _clip = Clipboard::save();
        let mut setup = Setup::new("k17-custom");
        let _targets = Targets::of(&setup);
        helper(&mut setup);
        let folder = setup.root.dir("工程 A&B");
        let l = start(&setup);
        let _desk = Desk::new();
        let s = attach(&l, &folder);
        assert_eq!(action_names(&s), [COPY, TERMINAL], "REQ-331, REQ-332");
        run_action(&l, TERMINAL);
        assert!(wait_until(Duration::from_secs(5), || helper_record(&setup).is_some()), "K-17: the helper started");
        let (cwd, args) = helper_record(&setup).unwrap();
        assert!(same_path(Path::new(&cwd), &folder), "K-17: started in the folder: {cwd}");
        assert_eq!(args, [folder.display().to_string()], "K-26: the folder is one argument");
        let s = l.state();
        assert!(s.started.is_empty(), "the helper was started, not recorded: {:?}", s.started);
        assert!(!l.notice_shown(), "no failure");
    }

    /// K-17: each preset is looked for in its places; the first one installed is asked to start in the folder (the
    /// test build records it and starts nothing). Command Prompt is always there, so the system default always
    /// starts: the first of the three presets before it that was installed. Then the custom line `wt -d {path}`: its
    /// bare name finds the same app execution alias the Windows Terminal preset found. This assumes no other `wt.exe`
    /// lies earlier on `PATH` than the alias's folder.
    #[test]
    fn k17_each_preset_is_found_and_asked_to_start_in_the_folder() {
        let _one = serial();
        let _clip = Clipboard::save();
        let mut desk = None;
        let mut wt_alias = None;
        // What the first three presets started, in their order: the system default's choice is the first.
        let mut installed: Vec<String> = Vec::new();
        let presets: [(&str, &str, &[&str]); 5] = [
            ("windows-terminal", "", &["wt.exe"]),
            ("powershell", "", &["pwsh.exe", "powershell.exe"]),
            ("command-prompt", "", &["cmd.exe"]),
            ("system-default", "", &["wt.exe", "pwsh.exe", "powershell.exe", "cmd.exe"]),
            ("custom", "wt -d {path}", &["wt.exe"]),
        ];
        for (terminal, custom, programs) in presets {
            let setup = Setup::new(&format!("k17-{terminal}"));
            setup.write_actions_json(&actions_json(terminal, custom));
            let folder = setup.root.dir("工程 A&B");
            let l = start(&setup);
            if desk.is_none() {
                desk = Some(Desk::new());
            }
            attach(&l, &folder);
            run_action(&l, TERMINAL);
            let found = wait_until(Duration::from_secs(5), || l.state().started.len() == 1 || l.notice_shown());
            assert!(found, "{terminal}: a start was asked for, or a notice says why not");
            let s = l.state();
            let Some(start) = s.started.first() else {
                assert_ne!(terminal, "command-prompt", "Command Prompt is always installed");
                assert_ne!(terminal, "system-default", "the system default starts the first installed terminal");
                assert!(terminal != "custom" || wt_alias.is_none(), "REQ-333: the bare name wt finds the alias the preset found");
                println!("{terminal}: not installed here");
                continue;
            };
            assert_eq!(s.started.len(), 1, "{terminal}: one start: {:?}", s.started);
            assert_eq!(start.custom, terminal == "custom", "{terminal}: preset or custom");
            let file = Path::new(&start.exe).file_name().unwrap().to_string_lossy().to_lowercase();
            assert!(programs.contains(&file.as_str()), "{terminal}: {file} is one of {programs:?}");
            assert!(Path::new(&start.exe).is_absolute(), "{terminal}: found in its place: {}", start.exe);
            assert!(same_path(Path::new(&start.dir), &folder), "{terminal}: the start folder {}", start.dir);
            let expected: &[&str] = if file == "wt.exe" { &["-d", "."] } else { &[] };
            assert_eq!(start.args, expected, "{terminal}: the folder is in no argument");
            assert!(!l.notice_shown(), "{terminal}: no failure");
            match terminal {
                "windows-terminal" => wt_alias = Some(start.exe.to_lowercase()),
                "custom" => assert_eq!(Some(start.exe.to_lowercase()), wt_alias, "REQ-333: the same alias as the preset"),
                "system-default" => {
                    assert_eq!(installed.first(), Some(&start.exe.to_lowercase()), "REQ-332: the first installed terminal")
                }
                _ => {}
            }
            if matches!(terminal, "windows-terminal" | "powershell" | "command-prompt") {
                installed.push(start.exe.to_lowercase());
            }
        }
    }

    /// K-18: copy path puts the folder on the clipboard exactly and into the history, with the source FinalTools.
    #[test]
    fn k18_copy_path_puts_the_folder_on_the_clipboard_and_in_the_history() {
        let _one = serial();
        let _clip = Clipboard::save();
        let setup = Setup::new("k18-engine");
        setup.write_actions_json(&actions_json("system-default", ""));
        let folder = setup.root.dir("资料 K18");
        let l = start(&setup);
        let _desk = Desk::new();
        attach(&l, &folder);
        run_action(&l, COPY);
        let text = folder.display().to_string();
        assert!(wait_until(Duration::from_secs(3), || clipboard_text().as_deref() == Some(text.as_str())), "K-18: {:?}", clipboard_text());
        assert!(!l.notice_shown(), "no failure");
        let s = l.history();
        let row = s.hrows.iter().find(|r| r.text == text).unwrap_or_else(|| panic!("K-18: the copy in the history: {:?}", s.hrows));
        assert!(row.source.contains("FinalTools"), "REQ-209: the source {:?}", row.source);
        press(VK_ESCAPE);
    }

    /// K-18 without the engine (SAFE-305): the engine never starts, so copy path writes the clipboard itself. A
    /// clipboard held by another program is waited for: the write is seen refused at least once, then lands within
    /// the deadline, owned by the writer's own window.
    #[test]
    fn k18_copy_path_without_the_engine_writes_directly() {
        let _one = serial();
        let _clip = Clipboard::save();
        let mut setup = Setup::new("k18-direct");
        setup.engine_fail = true;
        setup.write_actions_json(&actions_json("system-default", ""));
        let folder = setup.root.dir("资料 直接");
        let l = start(&setup);
        let _desk = Desk::new();
        let s = attach(&l, &folder);
        assert_eq!(s.pick, Some(("action".to_string(), 0)), "copy path is highlighted");
        assert_eq!(action_names(&s), [COPY, TERMINAL]);
        let holder = hold_clipboard(Duration::from_millis(1_500));
        let t = Instant::now();
        press(VK_RETURN);
        l.wait_hidden("Enter hides the window");
        l.wait_for(Duration::from_secs(3), "the direct write found the clipboard held", |s| s.direct_opens_failed >= 1);
        holder.join().unwrap();
        let s = l.wait_for(Duration::from_secs(3), "the direct write's owner seen", |s| s.direct_owner_ok.is_some());
        assert!(t.elapsed() < Duration::from_secs(3), "within the deadline: {:?}", t.elapsed());
        assert_eq!(s.direct_owner_ok, Some(true), "the writer's own window owned the clipboard");
        assert_eq!(clipboard_text(), Some(folder.display().to_string()), "K-18: the folder exactly");
        assert!(!l.notice_shown(), "no failure");
    }

    /// K-19: with File Explorer in front at summon, both rows act on its folder, which their second line shows; the
    /// first row is highlighted and runs once a frame showed it.
    #[test]
    fn k19_a_file_manager_in_front_offers_both_on_its_folder() {
        let _one = serial();
        let _clip = Clipboard::save();
        let setup = Setup::new("k19");
        setup.write_actions_json(&actions_json("system-default", ""));
        let folder = setup.root.dir(&format!("k19 文件夹 {}", std::process::id()));
        let l = start(&setup);
        let _desk = Desk::new();
        let own = OwnExplorer::open(&folder);
        own.focus();
        l.summon();
        let text = folder.display().to_string();
        let s = l.wait_shown("REQ-303: the folder read", |s| s.front.as_ref().is_some_and(|f| f.1 == text));
        assert_eq!(s.front.as_ref().map(|f| f.0.to_lowercase()), Some("explorer.exe".to_string()));
        assert_eq!(action_names(&s), [COPY, TERMINAL], "REQ-303");
        assert!(s.actions.iter().all(|a| a.section == "Front" && a.target == text), "K-19: {:?}", s.actions);
        assert_eq!(s.pick, Some(("action".to_string(), 0)), "the first row is highlighted");
        l.wait_shown("the front rows on the screen", |s| s.front_shown == (true, true));
        // Input in the same tick as the report cannot be ordered against it.
        std::thread::sleep(Duration::from_millis(50));
        press(VK_RETURN);
        l.wait_hidden("Enter hides the window");
        assert!(wait_until(Duration::from_secs(3), || clipboard_text().as_deref() == Some(text.as_str())), "K-19: {:?}", clipboard_text());
        assert!(!l.notice_shown(), "no failure");
    }

    /// K-20: an editor in front gives no window rows.
    #[test]
    fn k20_no_file_manager_no_window_rows() {
        let _one = serial();
        let setup = Setup::new("k20");
        let l = start(&setup);
        let desk = Desk::new();
        desk.focus_editor();
        l.summon();
        let s = l.wait_shown("the editor known as the window in front", |s| s.front.is_some());
        assert_eq!(s.front.as_ref().map(|f| f.1.as_str()), Some("-"), "K-20: not a file manager");
        std::thread::sleep(Duration::from_millis(300));
        let s = l.state();
        assert!(s.actions.is_empty(), "K-20: no window rows: {:?}", s.actions);
    }

    /// K-26: a folder named like a chained command starts the helper alone, with the name as its one argument.
    #[test]
    fn k26_a_chained_name_in_the_folder_starts_nothing_else() {
        let _one = serial();
        let _clip = Clipboard::save();
        let mut setup = Setup::new("k26");
        let _targets = Targets::of(&setup);
        helper(&mut setup);
        let folders = [setup.root.dir("a & ftchain"), setup.root.dir("a&ftchain")];
        let l = start(&setup);
        let _desk = Desk::new();
        for folder in &folders {
            let marked = [setup.root.0.as_path(), folder.as_path()];
            ftchain(&marked);
            let _ = std::fs::remove_file(&setup.record);
            attach(&l, folder);
            run_action(&l, TERMINAL);
            assert!(wait_until(Duration::from_secs(5), || helper_record(&setup).is_some()), "K-26: the helper started");
            let (cwd, args) = helper_record(&setup).unwrap();
            assert!(same_path(Path::new(&cwd), folder), "K-26: started in the folder: {cwd}");
            assert_eq!(args, [folder.display().to_string()], "K-26: one argument, the folder");
            // A run leaves a file that stays, so a short-lived one is seen too.
            assert!(!wait_until(Duration::from_secs(2), || ftchain_ran(&marked)), "K-26: nothing named in the folder started");
            assert!(l.state().started.is_empty(), "one start, the helper's");
            close_targets();
        }
    }
}

/// 03's four tools (REQ-334 to REQ-337), on the real build: the colour picker's frozen picture and its input, window
/// info, the history entry, and screenshot through the recorder. Run with
/// `cargo test --features desktop-tests --test desktop -- --test-threads=1 small_tools::`. Windows on the desk are the
/// editor probe, swatches of the probe, and the launcher's own; no other program's window is clicked or read.
mod small_tools {
    use super::*;
    use ft_launcher_core::placement::Dpi;
    use ft_launcher_win::app::WM_TEST_FRONT;
    use ft_launcher_win::windows::Win32::Foundation::{POINT, RECT};
    use ft_launcher_win::windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_EXTENDED_FRAME_BOUNDS};
    use ft_launcher_win::windows::Win32::Graphics::Gdi::ClientToScreen;
    use ft_launcher_win::windows::Win32::UI::HiDpi::GetDpiForWindow;
    use ft_launcher_win::windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY;
    use ft_launcher_win::windows::Win32::UI::WindowsAndMessaging::{GetAncestor, GetGUIThreadInfo, GA_ROOT, GUITHREADINFO};
    use ft_launcher_win::{info, picker};

    /// What the clipboard holds before a pick: a cancel must leave it.
    const SENTINEL: &str = "ft small tools sentinel";
    /// A path that recognizes as one to go to and does not exist: its failure raises a notice.
    const MISSING: &str = r"C:\ft-desktop-no-such-folder\x";

    fn setup(name: &str) -> Setup {
        let mut setup = Setup::new(name);
        // Summoned again, the window shows the recent area, not the last text.
        setup.settings.input_retention = InputRetention::Immediately;
        setup
    }

    /// The section and id of every action line.
    fn named(s: &State) -> Vec<(&str, &str)> {
        s.actions.iter().map(|a| (a.section.as_str(), a.kind.as_str())).collect()
    }

    /// Types `q` into the shown launcher; the first line must be the action `id`, selected.
    fn find_first(l: &Launcher, q: &str, id: &str) -> State {
        let s = l.search(q);
        let kinds: Vec<&str> = s.actions.iter().map(|a| a.kind.as_str()).collect();
        assert_eq!(kinds.first().copied(), Some(id), "{q}: the lines' actions {kinds:?}");
        assert_eq!(s.pick, Some(("action".to_string(), 0)), "{q}: the first line selected");
        s
    }

    /// Waits until a pick is up and the launcher hid behind it, then past the run's double-click guard, so a press
    /// arms.
    fn picker_up(l: &Launcher, what: &str) {
        l.wait(what, |s| s.picker.as_deref() == Some("up"));
        l.wait_hidden(what);
        assert_eq!(windows_of_process(picker::CLASS, l.pid()).len(), 1, "{what}: one overlay");
        std::thread::sleep(double_click_time() + Duration::from_millis(150));
    }

    /// `quse` and Enter from a shown launcher, then [`picker_up`].
    fn run_picker(l: &Launcher) {
        find_first(l, "quse", "color-picker");
        press(VK_RETURN);
        picker_up(l, "the picker up");
    }

    fn picker_gone(l: &Launcher, what: &str) {
        let pid = l.pid();
        assert!(wait_until(WAIT, || windows_of_process(picker::CLASS, pid).is_empty()), "{what}: the overlay is gone");
        l.wait(what, |s| s.picker.is_none());
    }

    fn info_window(l: &Launcher) -> Option<ft_launcher_win::windows::Win32::Foundation::HWND> {
        windows_of_process(info::CLASS, l.pid()).into_iter().find(|h| is_shown(*h))
    }

    fn info_gone(l: &Launcher, what: &str) {
        let pid = l.pid();
        assert!(wait_until(WAIT, || windows_of_process(info::CLASS, pid).is_empty()), "{what}: window info is gone");
    }

    /// No tool window is left in the launcher's process, and the launcher ends when closed.
    fn ends_clean(mut l: Launcher) {
        let pid = l.pid();
        assert!(
            wait_until(WAIT, || windows_of_process(picker::CLASS, pid).is_empty() && windows_of_process(info::CLASS, pid).is_empty()),
            "no tool window left"
        );
        close(l.hwnd);
        assert!(wait_until(WAIT, || !l.alive()), "the launcher ends when closed");
    }

    /// A swatch beside the desk's editor.
    fn swatch_beside(desk: &Desk, name: &str, rgb: &str) -> Swatch {
        withhold_value(&format!("#{rgb}"));
        let e = rect_of(desk.editor);
        Swatch::new(name, e.right + 40, e.top, rgb, 160)
    }

    fn sentinel() {
        copy_text(SENTINEL);
        assert!(wait_until(WAIT, || clipboard_text().as_deref() == Some(SENTINEL)), "the sentinel on the clipboard");
    }

    /// Text on the clipboard that 02 does not record (the exclusion format beside it).
    /// Confirmed: it returns once the clipboard holds the text and the exclusion format.
    fn put_uncollected_text(s: &str) {
        let bytes: Vec<u8> = s.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
        let exclude = register_format("ExcludeClipboardContentFromMonitorProcessing");
        set_clipboard_formats(&[(13, bytes), (exclude, vec![0])]);
        assert!(
            wait_until(WAIT, || clipboard_text().as_deref() == Some(s) && clipboard_has(exclude)),
            "the uncollected text and its exclusion on the clipboard"
        );
    }

    /// 02's record of exactly `text` in this test's own store: its log (`<data>\clipboard\history.log`) holds the
    /// text as an addition keeps a short text inline, its length in code units (`u32`, little-endian) right before
    /// the units (UTF-16LE), so a longer text that begins with it does not count. An absent or unreadable log is "not
    /// yet", never a baseline. The test reaches no crate of 02's, so it reads those bytes itself.
    fn in_store(setup: &Setup, text: &str) -> bool {
        let Ok(bytes) = std::fs::read(setup.data.join("clipboard").join("history.log")) else { return false };
        let units: Vec<u16> = text.encode_utf16().collect();
        let mut want = (units.len() as u32).to_le_bytes().to_vec();
        want.extend(units.iter().flat_map(|u| u.to_le_bytes()));
        bytes.windows(want.len()).any(|w| w == want.as_slice())
    }

    /// Waits, bounded, until 02 recorded `text` in this test's store.
    fn recorded(setup: &Setup, text: &str, what: &str) {
        assert!(wait_until(WAIT, || in_store(setup, text)), "{what}: 02 recorded the copy in this test's store");
    }

    fn recent(l: &Launcher, id: &str) -> bool {
        named(&l.state()).contains(&("Recent", id))
    }

    /// K-23 (REQ-337): `quse` picks the swatch's colour: `#1E90FF` on the clipboard, a notice with it, nothing reaches
    /// the swatch, the editor gets the foreground back, and 取色 is recent.
    #[test]
    fn k23_quse_picks_the_swatch_into_the_clipboard() {
        let _one = serial();
        let _clip = Clipboard::save();
        // Titles, paths, clipboard and history texts and picked values stay out of failure output.
        let _private = withhold();
        let setup = setup("st01");
        let l = setup.start_test_build();
        // The build marker is checked above, before the editor probe's click or any other input.
        let desk = Desk::new();
        let swatch = swatch_beside(&desk, "k23", "1E90FF");
        sentinel();
        l.summon();
        run_picker(&l);
        let (x, y) = swatch.centre();
        click_at(x, y, false);
        let s = l.wait_notice("K-23: the notice", "已复制颜色值");
        assert!(s.notice.as_deref() == Some("已复制颜色值 #1E90FF"), "K-23: the notice names the picked value");
        assert!(wait_until(WAIT, || clipboard_text().as_deref() == Some("#1E90FF")), "K-23: the picked value on the clipboard");
        picker_gone(&l, "K-23: the pick ends");
        assert_eq!((swatch.presses(), swatch.releases()), (0, 0), "K-23: the click went to the picture, not the swatch");
        assert!(wait_until(WAIT, || foreground() == desk.editor), "K-23: the editor in front again");
        l.summon();
        l.wait_shown("取色 recent", |s| named(s).contains(&("Recent", "color-picker")));
        press(VK_ESCAPE);
        ends_clean(l);
    }

    /// Branch H on this build: the picture has neither the launcher nor a notice in it. Swatch B lies under the
    /// launcher and C under a notice when the pick starts; the picks there give B's and C's colours. The swatches are
    /// not topmost, so the launcher and the notice, which are, lie above them whichever came first; before anything is
    /// meant to cover them, the test shows each swatch clear of the editor probe and uncovered at its centre.
    #[test]
    fn picker_sees_through_the_launcher_and_a_notice() {
        let _one = serial();
        let _clip = Clipboard::save();
        // Titles, paths, clipboard and history texts and picked values stay out of failure output.
        let _private = withhold();
        let setup = setup("st02");
        let l = setup.start_test_build();
        // The build marker is checked above, before the editor probe's click or any other input.
        let desk = Desk::new();
        let notice = || windows_of_process("FinalTools.Notice", l.pid()).into_iter().find(|h| is_shown(*h));
        let fail_once = || {
            l.summon();
            find_first(&l, MISSING, "go-to-path");
            press(VK_RETURN);
            l.wait_hidden("the failing action hides");
            l.wait_notice("its notice", "无法前往");
            notice().expect("the notice window")
        };
        l.summon();
        let launcher = rect_of(l.hwnd);
        press(VK_ESCAPE);
        l.wait_hidden("hidden");
        // A first notice gives the notice's place; a click on it closes it, so nothing covers that place any more.
        let n = rect_of(fail_once());
        click_at((n.left + n.right) / 2, (n.top + n.bottom) / 2, false);
        assert!(wait_until(WAIT, || !l.notice_shown()), "the first notice closes on a click");
        // Inside the launcher's input row, and the middle of the notice.
        withhold_value("#22AA44");
        withhold_value("#AA2244");
        let (bx, by) = ((launcher.left + launcher.right) / 2 - 12, launcher.top + 8);
        let (cx, cy) = ((n.left + n.right) / 2 - 12, (n.top + n.bottom) / 2 - 12);
        // The editor probe is topmost and would lie above a swatch: both places must be clear of it on this screen.
        let editor = rect_of(desk.editor);
        let clear = |x: i32, y: i32| {
            x + 24 <= editor.left || x >= editor.right || y + 24 <= editor.top || y >= editor.bottom
        };
        assert!(
            clear(bx, by) && clear(cx, cy),
            "the screen is too small: a 24 px swatch at B ({bx}, {by}) or C ({cx}, {cy}) overlaps the editor probe \
             at {editor:?}"
        );
        let b = Swatch::plain("b", bx, by, "22AA44", 24);
        let c = Swatch::plain("c", cx, cy, "AA2244", 24);
        let at = |sw: &Swatch| {
            let (x, y) = sw.centre();
            let h = window_at(x, y);
            // SAFETY: plain query.
            unsafe { GetAncestor(h, GA_ROOT) }
        };
        // What is at a swatch's centre, for a failure: handle, process, image and class; never a caption. Then the
        // swatch's handle and rectangle.
        let seen = |sw: &Swatch| {
            format!("at its centre {}; the swatch {:?} at {:?}", describe_window(at(sw)), sw.hwnd, sw.rect)
        };
        // Before the launcher and the notice are meant to cover them, nothing does: each swatch is the window at
        // its centre.
        for (name, sw) in [("B", &b), ("C", &c)] {
            assert!(wait_until(WAIT, || at(sw) == sw.hwnd), "swatch {name} uncovered: {}", seen(sw));
        }
        let n = fail_once();
        // The notice is topmost and C is not: once the notice shows, it covers C.
        assert!(
            wait_until(WAIT, || at(&c) == n),
            "the notice covers C: {}; the notice {n:?} at {:?}",
            seen(&c),
            rect_of(n)
        );
        l.summon();
        find_first(&l, "quse", "color-picker");
        assert!(
            at(&b) == l.hwnd,
            "the launcher covers B: {}; the launcher {:?} at {:?}",
            seen(&b),
            l.hwnd,
            rect_of(l.hwnd)
        );
        assert!(at(&c) == n, "the notice still covers C: {}; the notice {n:?} at {:?}", seen(&c), rect_of(n));
        press(VK_RETURN);
        picker_up(&l, "the first pick up");
        let (x, y) = c.centre();
        click_at(x, y, false);
        assert!(wait_until(WAIT, || clipboard_text().as_deref() == Some("#AA2244")), "C's colour, not the notice's");
        picker_gone(&l, "the first pick ends");
        l.summon();
        find_first(&l, "quse", "color-picker");
        assert!(
            at(&b) == l.hwnd,
            "the launcher covers B again: {}; the launcher {:?} at {:?}",
            seen(&b),
            l.hwnd,
            rect_of(l.hwnd)
        );
        press(VK_RETURN);
        picker_up(&l, "the second pick up");
        let (x, y) = b.centre();
        click_at(x, y, false);
        assert!(wait_until(WAIT, || clipboard_text().as_deref() == Some("#22AA44")), "B's colour, not the launcher's");
        picker_gone(&l, "the second pick ends");
        assert_eq!((b.presses(), c.presses()), (0, 0), "no click reached a swatch");
        ends_clean(l);
    }

    /// REQ-337, SAFE-305: Esc cancels at once, also in the middle of a left press: the clipboard keeps the sentinel,
    /// no press reaches the swatch (the release after the overlay went is the one L5 allows), nothing is said, and
    /// 取色 is not recent.
    #[test]
    fn picker_escape_cancels_at_once() {
        let _one = serial();
        let _clip = Clipboard::save();
        // Titles, paths, clipboard and history texts and picked values stay out of failure output.
        let _private = withhold();
        let setup = setup("st03");
        let l = setup.start_test_build();
        // The build marker is checked above, before the editor probe's click or any other input.
        let desk = Desk::new();
        let swatch = swatch_beside(&desk, "esc", "1E90FF");
        sentinel();
        l.summon();
        run_picker(&l);
        press(VK_ESCAPE);
        picker_gone(&l, "Esc ends the pick");
        assert!(wait_until(WAIT, || foreground() == desk.editor), "Esc gives the foreground back");
        l.summon();
        run_picker(&l);
        let (x, y) = swatch.centre();
        // The guard lets the button go on every way out of this test.
        let held = left_down_at(x, y);
        press(VK_ESCAPE);
        picker_gone(&l, "Esc during a press ends the pick");
        held.release();
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(swatch.presses(), 0, "no press reached the swatch");
        assert!(clipboard_text().as_deref() == Some(SENTINEL), "SAFE-305: the clipboard unchanged");
        assert!(!l.notice_shown(), "nothing is said");
        l.summon();
        assert!(!recent(&l, "color-picker"), "a cancelled pick is not recent");
        press(VK_ESCAPE);
        ends_clean(l);
    }

    /// REQ-337: a right click cancels; nothing reaches the swatch and the clipboard keeps the sentinel.
    #[test]
    fn picker_right_button_cancels() {
        let _one = serial();
        let _clip = Clipboard::save();
        // Titles, paths, clipboard and history texts and picked values stay out of failure output.
        let _private = withhold();
        let setup = setup("st04");
        let l = setup.start_test_build();
        // The build marker is checked above, before the editor probe's click or any other input.
        let desk = Desk::new();
        let swatch = swatch_beside(&desk, "right", "1E90FF");
        sentinel();
        l.summon();
        run_picker(&l);
        let (x, y) = swatch.centre();
        click_at(x, y, true);
        picker_gone(&l, "a right click ends the pick");
        assert_eq!((swatch.presses(), swatch.releases()), (0, 0), "the right click went to the picture");
        assert!(clipboard_text().as_deref() == Some(SENTINEL), "SAFE-305: the clipboard unchanged");
        assert!(wait_until(WAIT, || foreground() == desk.editor), "the foreground given back");
        assert!(!l.notice_shown());
        ends_clean(l);
    }

    /// The key or button that ran the pick picks nothing: a held Enter's repeats, and the second click of a
    /// double-click on the 取色 row.
    #[test]
    fn picker_held_enter_and_a_double_click_on_the_row_pick_nothing() {
        let _one = serial();
        let _clip = Clipboard::save();
        // Titles, paths, clipboard and history texts and picked values stay out of failure output.
        let _private = withhold();
        let setup = setup("st05");
        let l = setup.start_test_build();
        // The build marker is checked above, before the editor probe's click or any other input.
        let desk = Desk::new();
        let swatch = swatch_beside(&desk, "held", "1E90FF");
        sentinel();
        l.summon();
        find_first(&l, "quse", "color-picker");
        hold(VK_RETURN, Duration::from_secs(1));
        picker_up(&l, "a held Enter runs the pick once");
        assert!(clipboard_text().as_deref() == Some(SENTINEL), "the repeats picked nothing");
        press(VK_ESCAPE);
        picker_gone(&l, "Esc ends it");
        l.summon();
        find_first(&l, "quse", "color-picker");
        // SAFETY: plain query on the launcher's window.
        let dpi = Dpi(unsafe { GetDpiForWindow(l.hwnd) });
        // The 取色 row, in screen pixels.
        let mut row = POINT { x: dpi.px(200), y: dpi.px(56 + 22) };
        // SAFETY: plain conversion on the launcher's window.
        unsafe {
            let _ = ClientToScreen(l.hwnd, &mut row);
        }
        // A double-click on the row whose second press can never reach a window behind the launcher: the first
        // press runs the pick; the second goes out only once the overlay covers the row. `click_at` checks the point
        // right before each press. The proof that the second press was tested is the product's own receipt below;
        // `first` only gives the failure messages an upper bound of the time between the presses.
        let log_from = l.log_text().lines().count();
        let first = Instant::now();
        click_at(row.x, row.y, false);
        let pid = l.pid();
        let at_row = || {
            let h = window_at(row.x, row.y);
            // SAFETY: plain query.
            let root = unsafe { GetAncestor(h, GA_ROOT) };
            if root.is_invalid() {
                h
            } else {
                root
            }
        };
        let mut last = None;
        let covered = wait_until(WAIT, || {
            last = l.try_state();
            let w = at_row();
            let up = last.as_ref().is_some_and(|s| s.picker.as_deref() == Some("up"));
            up && class_of(w) == picker::CLASS && pid_of(w) == pid
        });
        assert!(
            covered,
            "the click on the row runs the pick and its overlay covers the row: not reached {} ms after the first press; \
             at the row {}; picker {:?}; the launcher pid {pid}; {}",
            first.elapsed().as_millis(),
            describe_window(at_row()),
            last.map(|s| s.picker),
            desk_report()
        );
        click_at(row.x, row.y, false);
        let span = first.elapsed().as_millis();
        // The receipt (test builds only): after the first click, which the launcher took, the overlay logged a left
        // press with its message time, its guard and whether it armed, and then its release. The first press line
        // after the first click is the second press's. Times and booleans only.
        fn press_of(rest: &str) -> Option<(u32, u32, bool)> {
            let mut parts = rest.split(", ");
            let time = parts.next()?.trim().parse().ok()?;
            let guard = parts.next()?.strip_prefix("guard until ")?.trim().parse().ok()?;
            let armed = parts.next()?.strip_prefix("armed ")?.trim() == "true";
            Some((time, guard, armed))
        }
        let receipt = || {
            let mut press = None;
            let mut release = None;
            for line in l.log_text().lines().skip(log_from) {
                if press.is_none() {
                    press = line.split("picker: left press at ").nth(1).and_then(press_of);
                } else if let Some(rest) = line.split("picker: left release at ").nth(1) {
                    release = rest.rsplit("armed ").next().map(|a| a.trim() == "true");
                    break;
                }
            }
            (press, release)
        };
        let mut seen = (None, None);
        wait_until(WAIT, || {
            seen = receipt();
            seen.0.is_some() && seen.1.is_some()
        });
        let Some((time, guard, armed)) = seen.0 else {
            panic!(
                "the second press did not reach the overlay: no press line in the launcher log within {WAIT:?} (up to \
                 {span} ms after the first press by the test's clock)"
            )
        };
        assert!(
            !armed && (time.wrapping_sub(guard) as i32) <= 0,
            "the second press came after the guard (message time {time}, guard until {guard}, armed {armed}), so the \
             rule was not tested (up to {span} ms after the first press by the test's clock)"
        );
        assert!(
            seen.1 == Some(false),
            "the second press's release did not reach the overlay as an unarmed release (release armed {:?}); the \
             button may be down",
            seen.1
        );
        std::thread::sleep(double_click_time() + Duration::from_millis(150));
        assert_eq!(windows_of_process(picker::CLASS, l.pid()).len(), 1, "the second click did not end it");
        assert!(clipboard_text().as_deref() == Some(SENTINEL), "the second click picked nothing");
        assert_eq!(swatch.presses(), 0);
        press(VK_ESCAPE);
        picker_gone(&l, "Esc ends it");
        ends_clean(l);
    }

    /// Another window of ours coming forward ends the pick and nothing is given back (`WM_TEST_FRONT`, a window of
    /// the launcher's process: it proves the ending, not another program's).
    #[test]
    fn picker_ends_when_another_window_of_ours_comes_forward_and_gives_nothing_back() {
        let _one = serial();
        let _clip = Clipboard::save();
        // Titles, paths, clipboard and history texts and picked values stay out of failure output.
        let _private = withhold();
        let setup = setup("st06");
        let l = setup.start_test_build();
        // The build marker is checked above, before the editor probe's click or any other input.
        let _desk = Desk::new();
        sentinel();
        l.summon();
        run_picker(&l);
        assert_eq!(send_to(l.hwnd, WM_TEST_FRONT, 0), 1);
        picker_gone(&l, "the deactivation ends the pick");
        assert_eq!(class_of(foreground()), "FinalTools.TestFront", "nothing given back");
        assert!(clipboard_text().as_deref() == Some(SENTINEL), "the clipboard unchanged");
        assert!(!l.notice_shown());
        send_to(l.hwnd, WM_TEST_FRONT, 1);
        ends_clean(l);
    }

    /// An allowed hotkey ends the pick and shows the launcher, which has the foreground.
    #[test]
    fn picker_summon_ends_it_and_shows_the_launcher() {
        let _one = serial();
        let _clip = Clipboard::save();
        // Titles, paths, clipboard and history texts and picked values stay out of failure output.
        let _private = withhold();
        let setup = setup("st07");
        let l = setup.start_test_build();
        // The build marker is checked above, before the editor probe's click or any other input.
        let _desk = Desk::new();
        sentinel();
        l.summon();
        run_picker(&l);
        let s = l.summon();
        assert_eq!(s.mode, "launcher");
        picker_gone(&l, "the summon ends the pick");
        assert!(clipboard_text().as_deref() == Some(SENTINEL), "the clipboard unchanged");
        press(VK_ESCAPE);
        ends_clean(l);
    }

    /// A hotkey the summon gate refuses leaves the pick as it is.
    #[test]
    fn picker_stays_through_a_refused_hotkey() {
        let _one = serial();
        let _clip = Clipboard::save();
        // Titles, paths, clipboard and history texts and picked values stay out of failure output.
        let _private = withhold();
        let setup = setup("st08");
        let l = setup.start_test_build();
        // The build marker is checked above, before the editor probe's click or any other input.
        let desk = Desk::new();
        sentinel();
        l.summon();
        run_picker(&l);
        std::fs::write(&setup.gate, "").unwrap();
        hotkey();
        std::thread::sleep(Duration::from_millis(500));
        std::fs::remove_file(&setup.gate).unwrap();
        assert!(!l.shown(), "the launcher did not show");
        assert_eq!(windows_of_process(picker::CLASS, l.pid()).len(), 1, "the pick stays");
        assert_eq!(l.state().picker.as_deref(), Some("up"));
        press(VK_ESCAPE);
        picker_gone(&l, "Esc ends it");
        assert!(wait_until(WAIT, || foreground() == desk.editor));
        assert!(clipboard_text().as_deref() == Some(SENTINEL), "the clipboard unchanged");
        ends_clean(l);
    }

    /// The window info facts the test reads itself: title, frame, process id and program path.
    fn facts_of(w: ft_launcher_win::windows::Win32::Foundation::HWND) -> (String, RECT, u32, String) {
        let mut r = RECT::default();
        // SAFETY: plain query on the probe's window.
        unsafe {
            DwmGetWindowAttribute(w, DWMWA_EXTENDED_FRAME_BOUNDS, &mut r as *mut _ as *mut _, std::mem::size_of::<RECT>() as u32).unwrap();
        }
        let pid = pid_of(w);
        let path = image_of(pid).expect("the probe's program").to_string_lossy().into_owned();
        let title = title_of(w);
        withhold_value(&title);
        withhold_value(&path);
        (title, r, pid, path)
    }

    /// Opens window info from a shown launcher and waits until it is up with the foreground.
    fn run_info(l: &Launcher) -> (State, ft_launcher_win::windows::Win32::Foundation::HWND) {
        find_first(l, "窗口信息", "window-info");
        press(VK_RETURN);
        let s = l.wait("window info up", |s| s.info_up);
        l.wait_hidden("the launcher hides behind window info");
        let w = info_window(l).expect("the window info window");
        assert!(wait_until(WAIT, || foreground() == w), "window info has the foreground");
        (s, w)
    }

    /// REQ-334, spec 4: the editor's seven facts, position and size in physical pixels as the labels say, and the
    /// focus in the first box.
    #[test]
    fn window_info_shows_the_editor_in_physical_pixels() {
        let _one = serial();
        let _clip = Clipboard::save();
        // Titles, paths, clipboard and history texts and picked values stay out of failure output.
        let _private = withhold();
        let setup = setup("st09");
        let l = setup.start_test_build();
        // The build marker is checked above, before the editor probe's click or any other input.
        let desk = Desk::new();
        let (title, r, pid, path) = facts_of(desk.editor);
        l.summon();
        let (s, _) = run_info(&l);
        let name = path.rsplit('\\').next().unwrap().to_string();
        let want: Vec<(String, String)> = [
            ("标题", title),
            ("左上角坐标（物理像素）", format!("{}, {}", r.left, r.top)),
            ("宽（物理像素）", (r.right - r.left).to_string()),
            ("高（物理像素）", (r.bottom - r.top).to_string()),
            ("进程编号", pid.to_string()),
            ("程序名称", name),
            ("程序所在位置", path),
        ]
        .into_iter()
        .map(|(a, b)| (a.to_string(), b))
        .collect();
        // Compared line by line; a failure names the label, never a value (a title or a path).
        assert_eq!(s.info.len(), want.len(), "REQ-334: seven lines");
        for ((label, got), (want_label, want_value)) in s.info.iter().zip(&want) {
            assert_eq!(label, want_label, "REQ-334: the labels in order");
            assert!(got == want_value, "REQ-334: the value of {label} differs from the editor's own");
        }
        let mut gui = GUITHREADINFO { cbSize: std::mem::size_of::<GUITHREADINFO>() as u32, ..Default::default() };
        // SAFETY: plain query about the foreground thread.
        unsafe { GetGUIThreadInfo(0, &mut gui).unwrap() };
        assert_eq!(class_of(gui.hwndFocus), "Edit", "the focus in a box");
        press(VK_ESCAPE);
        info_gone(&l, "Esc closes it");
        assert!(wait_until(WAIT, || foreground() == desk.editor), "Esc gives the foreground back");
        ends_clean(l);
    }

    /// L2: a copy from window info is an ordinary copy of the selected value: the window stays, and 02 records it as
    /// a copy of the program in front (the launcher's executable by its file name), not as FinalTools' own write.
    #[test]
    fn window_info_copy_is_an_ordinary_copy() {
        let _one = serial();
        let _clip = Clipboard::save();
        // Titles, paths, clipboard and history texts and picked values stay out of failure output.
        let _private = withhold();
        let setup = setup("st10");
        let l = setup.start_test_build();
        // The build marker is checked above, before the editor probe's click or any other input.
        let desk = Desk::new();
        let title = title_of(desk.editor);
        withhold_value(&title);
        sentinel();
        l.summon();
        run_info(&l);
        chord(VK_CONTROL, VIRTUAL_KEY(u16::from(b'C')));
        assert!(wait_until(WAIT, || clipboard_text().as_deref() == Some(title.as_str())), "the title copied");
        // 02 reads the program in front when it records: window info stays until the record is there.
        recorded(&setup, &title, "while window info is in front");
        assert!(info_window(&l).is_some(), "the window stays after a copy");
        press(VK_ESCAPE);
        info_gone(&l, "Esc closes it");
        assert!(wait_until(WAIT, || foreground() == desk.editor));
        let exe = image_of(l.pid()).expect("the launcher's program");
        let exe = exe.file_name().expect("a file name").to_string_lossy().into_owned();
        let s = l.history();
        let row = s.hrows.iter().find(|r| r.text == title);
        assert!(row.is_some(), "02 recorded the copy");
        let source = &row.unwrap().source;
        assert!(source != "FinalTools", "an ordinary copy, not FinalTools' own write");
        assert!(*source == exe, "the copy's program is the one in front: the launcher's, by its file name");
        press(VK_ESCAPE);
        l.wait_hidden("Esc hides the history");
        ends_clean(l);
    }

    /// REQ-334: Esc closes it and gives the foreground back; a click on another window closes it and leaves the
    /// foreground there. Neither says anything.
    #[test]
    fn window_info_escape_and_a_click_elsewhere_close_it() {
        let _one = serial();
        let _clip = Clipboard::save();
        // Titles, paths, clipboard and history texts and picked values stay out of failure output.
        let _private = withhold();
        let setup = setup("st11");
        let l = setup.start_test_build();
        // The build marker is checked above, before the editor probe's click or any other input.
        let desk = Desk::new();
        l.summon();
        run_info(&l);
        press(VK_ESCAPE);
        info_gone(&l, "Esc closes it");
        assert!(wait_until(WAIT, || foreground() == desk.editor), "Esc gives the foreground back");
        l.summon();
        let (_, w) = run_info(&l);
        // A point of the editor that window info does not cover.
        let e = rect_of(desk.editor);
        let i = rect_of(w);
        let point = [(e.left + 40, e.top + 60), (e.right - 40, e.top + 60), (e.left + 40, e.bottom - 30), (e.right - 40, e.bottom - 30)]
            .into_iter()
            .find(|&(x, y)| !(i.left..i.right).contains(&x) || !(i.top..i.bottom).contains(&y))
            .expect("a point of the editor outside window info");
        click_at(point.0, point.1, false);
        info_gone(&l, "a click elsewhere closes it");
        assert!(wait_until(WAIT, || foreground() == desk.editor), "the foreground where the click put it");
        assert!(!l.notice_shown(), "nothing is said");
        ends_clean(l);
    }

    /// REQ-334, REQ-307: summoned over a window of FinalTools, there is no window in front at summon: a notice, and
    /// no window info.
    #[test]
    fn window_info_without_a_front_window_gives_a_notice() {
        let _one = serial();
        let _clip = Clipboard::save();
        // Titles, paths, clipboard and history texts and picked values stay out of failure output.
        let _private = withhold();
        let setup = setup("st12");
        let l = setup.start_test_build();
        // The build marker is checked above, before the editor probe's click or any other input.
        let _desk = Desk::new();
        assert_eq!(send_to(l.hwnd, WM_TEST_FRONT, 0), 1);
        let mut front = None;
        wait_until(WAIT, || {
            front = windows_of_process("FinalTools.TestFront", l.pid()).into_iter().find(|h| is_shown(*h));
            front.is_some()
        });
        let front = front.expect("the test window shown");
        // The launcher's process does not hold the foreground here, so Windows refuses its own SetForegroundWindow;
        // a checked click gives the window the foreground, as the kit gives it to the editor.
        click_client(front, 60, 30, false);
        assert!(
            wait_until(WAIT, || class_of(foreground()) == "FinalTools.TestFront"),
            "our own window in front: the foreground {}; the test window {front:?}; {}",
            describe_window(foreground()),
            desk_report()
        );
        let s = l.summon();
        assert_eq!(s.origin, None, "no window in front at summon");
        find_first(&l, "窗口信息", "window-info");
        press(VK_RETURN);
        l.wait_notice("the notice", "无法显示窗口信息");
        l.wait_hidden("the launcher hides");
        assert!(windows_of_process(info::CLASS, l.pid()).is_empty(), "no window info");
        send_to(l.hwnd, WM_TEST_FRONT, 1);
        ends_clean(l);
    }

    /// The history's rows and place, once its list is read.
    fn history_up(l: &Launcher, what: &str) -> State {
        let s = l.wait_shown(what, |s| s.mode == "history" && !s.hrows.is_empty() && s.hselected.is_some());
        assert!(wait_until(WAIT, || foreground() == l.hwnd), "{what}: the history has the foreground");
        s
    }

    /// A copy the history holds, and past 03's bring-in time (3 s), so nothing is attached at the next summon.
    fn history_with(text: &str) {
        copy_text(text);
        std::thread::sleep(Duration::from_millis(3_500));
    }

    /// K-24 (REQ-335): `jtb` opens the history as its hotkey does, and a take lands in the window in front before the
    /// launcher was summoned.
    #[test]
    fn k24_jtb_opens_the_history_and_a_take_lands_in_the_editor() {
        let _one = serial();
        let _clip = Clipboard::save();
        // Titles, paths, clipboard and history texts and picked values stay out of failure output.
        let _private = withhold();
        let setup = setup("st13");
        let l = setup.start_test_build();
        // The build marker is checked above, before the editor probe's click or any other input.
        let desk = Desk::new();
        std::thread::sleep(Duration::from_millis(400));
        history_with("hello k24");
        l.summon();
        find_first(&l, "jtb", "clipboard-history");
        press(VK_RETURN);
        let s = history_up(&l, "K-24: the history");
        assert!(s.hrows[0].text == "hello k24", "K-24: the newest row is the copy");
        press(VK_RETURN);
        l.wait_hidden("K-24: the take hides the history");
        assert!(wait_until(WAIT, || desk.editor_text() == "hello k24"), "K-24: the copy in the editor");
        l.summon();
        l.wait_shown("剪贴板历史 recent", |s| named(s).contains(&("Recent", "clipboard-history")));
        press(VK_ESCAPE);
        ends_clean(l);
    }

    /// The operator's (S): the Enter that ran the entry, held, and the second click of a double-click on its row take
    /// nothing in the history. The history's item differs from what the clipboard holds, a text 02 does not record:
    /// a take would change the clipboard and paste the item.
    #[test]
    fn k24_held_enter_and_a_double_click_take_nothing() {
        let _one = serial();
        let _clip = Clipboard::save();
        // Titles, paths, clipboard and history texts and picked values stay out of failure output.
        let _private = withhold();
        let setup = setup("st14");
        let l = setup.start_test_build();
        // The build marker is checked above, before the editor probe's click or any other input.
        let desk = Desk::new();
        copy_text("item k24");
        recorded(&setup, "item k24", "the history's item");
        put_uncollected_text(SENTINEL);
        // Past the bring-in time: nothing is attached at the summon.
        std::thread::sleep(Duration::from_millis(3_500));
        let seq = clipboard_seq();
        let untouched = |what: &str| {
            assert_eq!(clipboard_seq(), seq, "{what}: the clipboard unchanged");
            assert!(clipboard_text().as_deref() == Some(SENTINEL), "{what}: the clipboard still holds the sentinel");
            assert!(desk.editor_text().is_empty(), "{what}: nothing pasted");
        };
        l.summon();
        find_first(&l, "jtb", "clipboard-history");
        hold(VK_RETURN, Duration::from_millis(1_500));
        let s = history_up(&l, "a held Enter opens the history once");
        assert!(s.hrows.iter().any(|r| r.text == "item k24"), "the item in the history");
        assert!(!s.hrows.iter().any(|r| r.text == SENTINEL), "the sentinel is not recorded");
        std::thread::sleep(Duration::from_millis(500));
        assert!(l.shown() && l.state().mode == "history", "the repeats took nothing: the history stays");
        untouched("a held Enter");
        press(VK_ESCAPE);
        l.wait_hidden("Esc hides the history");
        l.summon();
        find_first(&l, "jtb", "clipboard-history");
        // SAFETY: plain query on the launcher's window.
        let dpi = Dpi(unsafe { GetDpiForWindow(l.hwnd) });
        double_click_client(l.hwnd, dpi.px(200), dpi.px(56 + 22));
        history_up(&l, "the click on the row opens the history");
        std::thread::sleep(Duration::from_millis(500));
        assert!(l.shown() && l.state().mode == "history", "the second click took nothing: the history stays");
        untouched("a double-click");
        press(VK_ESCAPE);
        l.wait_hidden("Esc hides the history");
        ends_clean(l);
    }

    /// 02's CW-14 through the entry: the gate refuses the switch; the launcher stays as it is, nothing is said, and
    /// 剪贴板历史 is not recent.
    #[test]
    fn history_entry_refused_by_the_gate_leaves_the_launcher() {
        let _one = serial();
        let _clip = Clipboard::save();
        // Titles, paths, clipboard and history texts and picked values stay out of failure output.
        let _private = withhold();
        let setup = setup("st15");
        let l = setup.start_test_build();
        // The build marker is checked above, before the editor probe's click or any other input.
        let _desk = Desk::new();
        l.summon();
        find_first(&l, "jtb", "clipboard-history");
        std::fs::write(&setup.gate, "").unwrap();
        press(VK_RETURN);
        std::thread::sleep(Duration::from_millis(500));
        std::fs::remove_file(&setup.gate).unwrap();
        let s = l.state();
        assert!(l.shown(), "the launcher stays");
        assert_eq!(s.mode, "launcher", "the history did not appear");
        assert_eq!(foreground(), l.hwnd, "the focus stayed");
        assert!(!l.notice_shown(), "CW-14: silent");
        press(VK_ESCAPE);
        let s = l.wait_shown("the text cleared", |s| s.text.is_empty());
        assert!(!named(&s).contains(&("Recent", "clipboard-history")), "a refused entry is not recent");
        press(VK_ESCAPE);
        ends_clean(l);
    }

    /// REQ-336, K-22: the launcher hides first, then the run reaches the snipping call, which the test build
    /// records; nothing is said, and 截图 is recent.
    #[test]
    fn screenshot_hides_then_reaches_the_double_through_the_run() {
        let _one = serial();
        let _clip = Clipboard::save();
        // Titles, paths, clipboard and history texts and picked values stay out of failure output.
        let _private = withhold();
        let setup = setup("st16");
        let l = setup.start_test_build();
        // The build marker is checked above, before the editor probe's click or any other input.
        let _desk = Desk::new();
        l.summon();
        find_first(&l, "jietu", "screenshot");
        press(VK_RETURN);
        l.wait_hidden("REQ-336: the launcher hides first");
        let s = l.wait("the snip recorded", |s| s.snipped > 0);
        assert_eq!(s.snipped, 1);
        std::thread::sleep(Duration::from_millis(300));
        assert!(!l.notice_shown(), "K-22: nothing is said");
        l.summon();
        l.wait_shown("截图 recent", |s| named(s).contains(&("Recent", "screenshot")));
        press(VK_ESCAPE);
        ends_clean(l);
    }
}

/// 04-preferences, PR 1: the settings files at start and while running, the startup notice, and hotkeys of a form
/// that is not a hotkey. No input is sent: each test reads the state file, the log, the data folder and the notice
/// window.
mod preferences {
    use super::*;
    use ft_launcher_core::persist::{encode_settings, SETTINGS_FILE};
    use ft_launcher_core::placement::Dpi;
    use ft_launcher_core::settings::Settings;
    use ft_launcher_win::windows::Win32::Foundation::{HWND, POINT, RECT};
    use ft_launcher_win::windows::Win32::UI::Input::KeyboardAndMouse::HOT_KEY_MODIFIERS;
    use ft_prefs_core::groups::{decode, Group, Value};
    use std::path::Path;

    /// A launcher or history hotkey of a form that is not a hotkey: 0x07 is reserved, so no key sends it.
    const BAD: Hotkey = Hotkey { ctrl: true, alt: true, shift: true, win: false, virtual_key: 0x07 };
    const BAD_TEXT: &str = "Ctrl+Alt+Shift+0x07";
    const CTRL_ALT_SHIFT: HOT_KEY_MODIFIERS = HOT_KEY_MODIFIERS(MOD_CONTROL.0 | MOD_ALT.0 | MOD_SHIFT.0);
    const DARK: &str = r#"{"v":1,"data":{"theme":"dark"}}"#;
    /// Bring-in off and 锁定 switched off: not 03's defaults.
    const ACTIONS: &str = r#"{"v":1,"data":{"bring_in_seconds":0,"disabled":["lock"]}}"#;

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

    fn file_value(setup: &Setup, g: Group) -> Value {
        decode(g, &std::fs::read_to_string(setup.data.join(g.file())).unwrap()).unwrap()
    }

    /// The names of the files kept in the data folder, sorted.
    fn kept(data: &Path) -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(data)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
            .filter(|n| n.contains(".unreadable-"))
            .collect();
        v.sort();
        v
    }

    fn write(setup: &Setup, file: &str, text: &str) {
        std::fs::write(setup.data.join(file), text).unwrap();
    }

    /// K-429 (sketch 6.3): an unreadable clipboard.json resets that group alone, is named and kept, and the notice of
    /// the history hotkey placed first is not cut.
    #[test]
    fn k429_unreadable_clipboard_settings() {
        let _one = serial();
        let held = hold_chord(HOT_KEY_MODIFIERS(MOD_ALT.0 | MOD_SHIFT.0), 0x56);
        assert!(held.granted, "the test could take Alt+Shift+V first, so the launcher cannot");
        let setup = Setup::new("k429");
        setup.write_settings();
        write(&setup, "preferences.json", DARK);
        write(&setup, "actions.json", ACTIONS);
        write(&setup, "clipboard.json", "这不是设置 {");
        let l = setup.start_as_written();
        let s = l.wait("K-429 notice", |s| s.notice.as_deref().is_some_and(|n| n.contains("设置无法读取")));
        let notice = s.notice.clone().unwrap();
        for part in ["「剪贴板历史」设置无法读取", "clipboard.json.unreadable-", "Alt+Shift+V 已被其他程序占用"] {
            assert!(notice.contains(part), "K-429: {part:?} in {notice:?}");
        }
        assert!(wait_until(WAIT, || l.notice_shown()), "K-429: the notice is on screen");
        assert_eq!(runs(&s, Group::Clipboard), Value::default_for(Group::Clipboard));
        assert_eq!(runs(&s, Group::Launcher), Value::Launcher(setup.settings.clone()));
        assert_eq!(runs(&s, Group::Actions), file_value(&setup, Group::Actions));
        assert_ne!(runs(&s, Group::Actions), Value::default_for(Group::Actions));
        assert_eq!(runs(&s, Group::Preferences), file_value(&setup, Group::Preferences));
        assert_ne!(runs(&s, Group::Preferences), Value::default_for(Group::Preferences));
        let names = kept(&setup.data);
        assert_eq!(names.len(), 1, "{names:?}");
        assert!(names[0].starts_with("clipboard.json.unreadable-"));
        assert_eq!(std::fs::read_to_string(setup.data.join(&names[0])).unwrap(), "这不是设置 {");
        l.quit();
        let l = setup.start_as_written();
        let s = l.state();
        assert!(!s.notice.as_deref().unwrap_or("").contains("设置无法读取"), "a missing clipboard.json is not a reset: {:?}", s.notice);
        assert!(!setup.data.join("clipboard.json").exists(), "the launcher does not write clipboard.json");
        l.quit();
    }

    #[test]
    fn two_reset_groups_share_one_notice() {
        let _one = serial();
        let setup = Setup::new("two-resets");
        setup.write_settings();
        write(&setup, "actions.json", "garbage");
        write(&setup, "preferences.json", r#"{"v":2,"data":{}}"#);
        let l = setup.start_as_written();
        let s = l.wait("the startup notice", |s| s.notice.as_deref().is_some_and(|n| n.contains("设置无法读取")));
        let notice = s.notice.unwrap();
        assert!(notice.contains("「动作」「个性化」设置无法读取"), "{notice}");
        let names = kept(&setup.data);
        assert_eq!(names.len(), 2, "{names:?}");
        for n in &names {
            assert!(notice.contains(n.as_str()), "{n} in {notice}");
        }
        assert_eq!(runs(&l.state(), Group::Actions), Value::default_for(Group::Actions));
        assert_eq!(runs(&l.state(), Group::Preferences), Value::default_for(Group::Preferences));
        l.quit();
    }

    #[test]
    fn a_userdata_json_unreadable_at_start_is_named() {
        let _one = serial();
        let setup = Setup::new("userdata-reset");
        setup.write_settings();
        write(&setup, "userdata.json", "garbage");
        let l = setup.start_as_written();
        let s = l.wait("the startup notice", |s| s.notice.as_deref().is_some_and(|n| n.contains("自添条目")));
        let notice = s.notice.unwrap();
        assert!(notice.contains("「自添条目、别名、固定与使用历史」无法读取，现在是空的"), "{notice}");
        assert!(notice.contains("userdata.json.unreadable-"), "{notice}");
        l.quit();
    }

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

    #[test]
    fn a_bad_form_hotkey_is_unavailable_and_the_rest_applies() {
        let _one = serial();
        let mut setup = Setup::new("bad-launcher");
        setup.settings = Settings { hotkey: BAD, pinned_limit: 7, ..setup.settings.clone() };
        let l = setup.start();
        let s = l.wait("the bad-form notice", |s| s.notice.as_deref().is_some_and(|n| n.contains("不是可用的组合")));
        let notice = s.notice.clone().unwrap();
        assert!(notice.contains(&format!("保存的呼出快捷键 {BAD_TEXT} 不是可用的组合")), "{notice}");
        assert_eq!(runs(&s, Group::Launcher), Value::Launcher(setup.settings.clone()), "pinned 7 and the stored hotkey");
        assert!(l.log_text().contains(&format!("hotkey {BAD_TEXT} cannot be registered")) && l.log_text().contains("not registered"));
        l.quit();

        let mut setup = Setup::new("bad-history");
        setup.history_hotkey = BAD;
        // A setting away from its default that must survive beside the bad hotkey: 默认取用动作 is 仅复制.
        setup.copy_only = true;
        let l = setup.start();
        let s = l.wait("the bad-form notice", |s| s.notice.as_deref().is_some_and(|n| n.contains("不是可用的组合")));
        let notice = s.notice.clone().unwrap();
        assert!(notice.contains(&format!("保存的剪贴板历史快捷键 {BAD_TEXT} 不是可用的组合")), "{notice}");
        assert_eq!(runs(&s, Group::Clipboard), file_value(&setup, Group::Clipboard), "the stored history hotkey");
        // Codex 7: a group reset around the kept hotkey would run this, without 仅复制.
        let hotkey_only = format!(
            r#"{{ "v": 1, "data": {{ "hotkey": {{ "ctrl": true, "alt": true, "shift": true, "win": false, "virtual_key": {} }} }} }}"#,
            BAD.virtual_key
        );
        assert_ne!(runs(&s, Group::Clipboard), decode(Group::Clipboard, &hotkey_only).unwrap(), "仅复制 survives: the group is kept");
        assert!(l.log_text().contains(&format!("history hotkey {BAD_TEXT} cannot be registered")));
        l.quit();
    }

    /// Finding 11: at start, the held bad-form notice is joined after the "taken" notice placed meanwhile.
    #[test]
    fn a_bad_form_launcher_hotkey_and_a_taken_history_hotkey_are_both_named() {
        let _one = serial();
        let held = hold_chord(CTRL_ALT_SHIFT, 0x7A);
        assert!(held.granted, "the test could take Ctrl+Alt+Shift+F11 first");
        let mut setup = Setup::new("bad-and-taken");
        setup.settings.hotkey = BAD;
        let l = setup.start();
        let both = |n: &str| n.contains(&format!("保存的呼出快捷键 {BAD_TEXT} 不是可用的组合")) && n.contains("Ctrl+Alt+Shift+F11 已被其他程序占用");
        l.wait("both notices", |s| s.notice.as_deref().is_some_and(both));
        l.quit();
    }

    /// Codex 3: both hotkeys taken by another program and one group reset at start: the launcher's notice, the
    /// history's, and the report are all in the joined notice, in that order.
    #[test]
    fn two_taken_hotkeys_and_a_reset_are_all_named() {
        let _one = serial();
        let launcher = hold_chord(CTRL_ALT_SHIFT, 0x78);
        let history = hold_chord(CTRL_ALT_SHIFT, 0x7A);
        assert!(launcher.granted && history.granted, "the test could take Ctrl+Alt+Shift+F9 and F11 first");
        let setup = Setup::new("two-taken");
        setup.write_settings();
        write(&setup, "preferences.json", "garbage");
        let l = setup.start_as_written();
        let parts = ["Ctrl+Alt+Shift+F9 已被其他程序占用，暂时无法用它呼出输入窗", "Ctrl+Alt+Shift+F11 已被其他程序占用，暂时无法用它呼出剪贴板历史", "「个性化」设置无法读取"];
        let s = l.wait("the joined notice", |s| s.notice.as_deref().is_some_and(|n| parts.iter().all(|p| n.contains(p))));
        let notice = s.notice.unwrap();
        let at: Vec<usize> = parts.iter().map(|p| notice.find(p).unwrap()).collect();
        assert!(at.windows(2).all(|w| w[0] < w[1]), "in order: {notice}");
        l.quit();
    }

    /// v3 finding 5: one drain applies a bad-form launcher hotkey, and 01 retries the history, whose "taken" notice is
    /// placed in the same drain: both are named.
    #[test]
    fn a_bad_form_launcher_edit_and_a_taken_history_retry_are_both_named() {
        let _one = serial();
        let held = hold_chord(CTRL_ALT_SHIFT, 0x7A);
        assert!(held.granted, "the test could take Ctrl+Alt+Shift+F11 first");
        let mut setup = Setup::new("bad-edit-retry");
        setup.settings.hotkey = kit::HISTORY_HOTKEY;
        let l = setup.start();
        std::fs::write(setup.data.join(SETTINGS_FILE), encode_settings(&Settings { hotkey: BAD, ..setup.settings.clone() })).unwrap();
        let both = |n: &str| {
            n.contains(&format!("保存的呼出快捷键 {BAD_TEXT} 不是可用的组合")) && n.contains("Ctrl+Alt+Shift+F11 已被其他程序占用，暂时无法用它呼出剪贴板历史")
        };
        l.wait("both notices", |s| s.notice.as_deref().is_some_and(both));
        l.quit();
    }

    /// The owner's gap 4: the longest joined notice a test can make without a race, on screen. Equal bad-form
    /// hotkeys give the held launcher notice and the "equal" notice placed meanwhile; three files reset at start add
    /// the report with its userdata clause. The notice window must lie inside its monitor's work area and hold its
    /// wrapped text, measured from this process with the program's font at the window's DPI. The window's rectangle
    /// alone is saved for the owner to look at, and only when no other window lies over the notice: the test fails,
    /// naming the covering window's class and process, when one does at the capture.
    #[test]
    fn the_longest_joined_notice_fits_its_monitor() {
        let _one = serial();
        let mut setup = Setup::new("longest-notice");
        setup.settings.hotkey = BAD;
        setup.history_hotkey = BAD;
        setup.write_settings();
        write(&setup, "actions.json", "garbage");
        write(&setup, "preferences.json", "garbage");
        write(&setup, "userdata.json", "garbage");
        let l = setup.start_as_written();
        let parts = [
            format!("剪贴板历史的快捷键 {BAD_TEXT} 与输入窗的呼出快捷键相同"),
            format!("保存的呼出快捷键 {BAD_TEXT} 不是可用的组合"),
            "「动作」「个性化」设置无法读取".to_string(),
            "「自添条目、别名、固定与使用历史」无法读取".to_string(),
            "preferences.json.unreadable-".to_string(),
        ];
        let s = l.wait("the joined notice", |s| s.notice.as_deref().is_some_and(|n| parts.iter().all(|p| n.contains(p.as_str()))));
        let notice = s.notice.unwrap();
        let chars = notice.chars().count();
        assert!(chars >= 330, "{chars} characters: {notice}");
        assert!(wait_until(WAIT, || l.notice_shown()), "the notice is on screen");
        let window = windows_of_process("FinalTools.Notice", l.pid()).into_iter().find(|h| is_shown(*h)).expect("the notice window");
        let fit = measure(window, &notice);
        println!("notice of {chars} characters: {fit:?}");
        let inside = |r: RECT| r.left >= fit.work.left && r.top >= fit.work.top && r.right <= fit.work.right && r.bottom <= fit.work.bottom;
        assert!(inside(fit.window), "the notice window lies inside its monitor's work area: {fit:?}");
        assert_eq!(fit.window.bottom - fit.window.top, fit.place_height + 2 * fit.margin, "this process measures as the program does: {fit:?}");
        assert_eq!(fit.paint_lines, fit.place_lines, "the frame changes no line break: {fit:?}");
        assert!(fit.margin + fit.paint_height <= fit.client_height, "the client area holds the wrapped text: {fit:?}");
        // Each run keeps its own capture.
        let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join("ft-captures").join(format!("longest-joined-notice-{secs}-{}.bmp", std::process::id()));
        let (w, h) = (fit.window.right - fit.window.left, fit.window.bottom - fit.window.top);
        // The client area, in the capture's coordinates, 2 px in from the frame.
        let inner = RECT {
            left: fit.client.left - fit.window.left + 2,
            top: fit.client.top - fit.window.top + 2,
            right: fit.client.right - fit.window.left - 2,
            bottom: fit.client.bottom - fit.window.top - 2,
        };
        let mut pixels = Vec::new();
        // Painted: the client area holds the background and the text, more than one colour.
        // The capture shows the notice only if no other window lies over it, just before and just after.
        let painted = wait_until(WAIT, || {
            assert_uncovered(window, fit.window, "before the capture");
            pixels = window_pixels(fit.window.left, fit.window.top, w, h);
            assert_uncovered(window, fit.window, "after the capture");
            painted(&pixels, w, inner)
        });
        assert!(painted, "the notice window's text was painted");
        save_bmp(&path, w, h, &pixels);
        println!("the notice window's rectangle, {w} x {h} at DPI {}, is saved as {}", fit.dpi, path.display());
        l.quit();
    }

    /// The notice window as this process measures it, in physical pixels.
    #[derive(Debug)]
    struct Fit {
        dpi: u32,
        window: RECT,
        work: RECT,
        client_height: i32,
        /// The client area, in screen coordinates.
        client: RECT,
        /// The top margin the program paints with.
        margin: i32,
        /// The text's height and lines wrapped at the width the program paints with (the client area's).
        paint_height: i32,
        paint_lines: i32,
        /// The same at the width the program measured with when it sized the window (the window's).
        place_height: i32,
        place_lines: i32,
    }

    fn measure(window: HWND, text: &str) -> Fit {
        use ft_launcher_win::windows::Win32::Graphics::Gdi::{
            ClientToScreen, CreateCompatibleDC, CreateFontW, DeleteDC, DeleteObject, DrawTextW, GetMonitorInfoW, GetTextMetricsW, MonitorFromWindow, SelectObject,
            CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET, DT_CALCRECT, DT_NOPREFIX, DT_WORDBREAK, MONITORINFO,
            MONITOR_DEFAULTTONEAREST, OUT_DEFAULT_PRECIS, TEXTMETRICW,
        };
        use ft_launcher_win::windows::Win32::UI::HiDpi::GetDpiForWindow;
        use ft_launcher_win::windows::Win32::UI::WindowsAndMessaging::GetClientRect;
        // SAFETY: queries on a window of the launcher, and a memory device context and font made and freed here.
        unsafe {
            let dpi = GetDpiForWindow(window).max(96);
            let px = |dip: u32| Dpi(dpi).px(dip);
            let rect = rect_of(window);
            let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
            assert!(GetMonitorInfoW(MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST), &mut mi).as_bool(), "the notice's monitor");
            let mut client = RECT::default();
            GetClientRect(window, &mut client).expect("the notice's client area");
            let mut origin = POINT::default();
            assert!(ClientToScreen(window, &mut origin).as_bool(), "the notice's client origin");
            // The program's notice font (app.rs `set_edit_font`).
            let font = CreateFontW(
                -px(20),
                0,
                0,
                0,
                400,
                0,
                0,
                0,
                DEFAULT_CHARSET,
                OUT_DEFAULT_PRECIS,
                CLIP_DEFAULT_PRECIS,
                CLEARTYPE_QUALITY,
                0,
                ft_launcher_win::render::FONT,
            );
            let dc = CreateCompatibleDC(None);
            let old = SelectObject(dc, font.into());
            let mut tm = TEXTMETRICW::default();
            let _ = GetTextMetricsW(dc, &mut tm);
            let wrapped = |width: i32| {
                let mut rc = RECT { left: 0, top: 0, right: width, bottom: 0 };
                let mut wide: Vec<u16> = text.encode_utf16().collect();
                DrawTextW(dc, &mut wide, &mut rc, DT_CALCRECT | DT_WORDBREAK | DT_NOPREFIX);
                rc.bottom
            };
            let paint_height = wrapped(client.right - 2 * px(16));
            let place_height = wrapped(rect.right - rect.left - 2 * px(16));
            SelectObject(dc, old);
            let _ = DeleteDC(dc);
            let _ = DeleteObject(font.into());
            let line = tm.tmHeight.max(1);
            Fit {
                dpi,
                window: rect,
                work: mi.rcWork,
                client_height: client.bottom,
                client: RECT { left: origin.x, top: origin.y, right: origin.x + client.right, bottom: origin.y + client.bottom },
                margin: px(12),
                paint_height,
                paint_lines: paint_height / line,
                place_height,
                place_lines: place_height / line,
            }
        }
    }

    /// Points of a window's rectangle, in screen coordinates: three across, on its top edge, a quarter down, its
    /// middle and its bottom row.
    fn probe_points(r: RECT) -> Vec<POINT> {
        let xs = [r.left, (r.left + r.right) / 2, r.right - 1];
        let ys = [r.top, r.top + (r.bottom - r.top) / 4, (r.top + r.bottom) / 2, r.bottom - 1];
        ys.iter().flat_map(|&y| xs.iter().map(move |&x| POINT { x, y })).collect()
    }

    /// Fails, naming the window by its class and process, when a window other than `window` is the top window at
    /// any of `probe_points(rect)`: a capture of the rectangle would show that window, not the notice.
    fn assert_uncovered(window: HWND, rect: RECT, when: &str) {
        use ft_launcher_win::windows::Win32::UI::WindowsAndMessaging::{GetAncestor, GA_ROOT};
        for p in probe_points(rect) {
            let at = window_at(p.x, p.y);
            // SAFETY: plain query.
            let root = if at.is_invalid() { at } else { unsafe { GetAncestor(at, GA_ROOT) } };
            assert!(
                root == window,
                "{when}: at ({}, {}) the top window is {}, not the notice window {:?}; the capture would not show the notice",
                p.x,
                p.y,
                describe_window(root),
                window.0
            );
        }
    }

    /// The screen's pixels in this rectangle, 32 bits each, top row first.
    fn window_pixels(x: i32, y: i32, w: i32, h: i32) -> Vec<u8> {
        use ft_launcher_win::windows::Win32::Graphics::Gdi::{
            BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC, GetDIBits, ReleaseDC, SelectObject, BITMAPINFO,
            BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, SRCCOPY,
        };
        assert!(w > 0 && h > 0, "an empty rectangle: {w} x {h}");
        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut buf = vec![0u8; (w * h * 4) as usize];
        // SAFETY: device contexts and a bitmap made and released here; the buffer is sized for the bitmap, which is
        // out of its device context when its bits are read.
        let lines = unsafe {
            let screen = GetDC(None);
            let mem = CreateCompatibleDC(Some(screen));
            let bmp = CreateCompatibleBitmap(screen, w, h);
            let old = SelectObject(mem, bmp.into());
            let copied = BitBlt(mem, 0, 0, w, h, Some(screen), x, y, SRCCOPY).is_ok();
            SelectObject(mem, old);
            let lines = if copied { GetDIBits(mem, bmp, 0, h as u32, Some(buf.as_mut_ptr() as *mut _), &mut info, DIB_RGB_COLORS) } else { 0 };
            let _ = DeleteObject(bmp.into());
            let _ = DeleteDC(mem);
            ReleaseDC(None, screen);
            lines
        };
        assert_eq!(lines, h, "the capture of the notice window read {lines} of {h} lines");
        buf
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

    /// A 32-bit top-down BMP file of these pixels.
    fn save_bmp(path: &Path, w: i32, h: i32, pixels: &[u8]) {
        let image = pixels.len() as u32;
        let mut out = Vec::with_capacity(54 + pixels.len());
        out.extend_from_slice(b"BM");
        out.extend_from_slice(&(54 + image).to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&54u32.to_le_bytes());
        out.extend_from_slice(&40u32.to_le_bytes());
        out.extend_from_slice(&w.to_le_bytes());
        out.extend_from_slice(&(-h).to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&32u16.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&image.to_le_bytes());
        out.extend_from_slice(&[0u8; 16]);
        out.extend_from_slice(pixels);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, out).unwrap();
    }

    /// 04-preferences PR 2: the settings window in the real program. Each test starts with the desk, sends keys only
    /// while a window it drives is in front, and reaches the live window through the launcher's test command
    /// (`WM_TEST_SETTINGS`), never through a handle of its own. Every test sets the input retention to 立即清空, so each
    /// summon starts with an empty input at any pace; every wait on the window asks the launcher to write the window's
    /// controls as they stand now. Before a test command or a file read that depends on keys sent, the test has seen
    /// those keys arrive: the text in the field, or the focus where they put it.
    mod settings_window {
        use super::*;
        use ft_launcher_core::persist::decode_settings;
        use ft_launcher_win::app::WM_TEST_SETTINGS;
        use ft_launcher_win::windows::Win32::Foundation::{CloseHandle, GetLastError, SetLastError, ERROR_SUCCESS, ERROR_TIMEOUT, LPARAM, WPARAM};
        use ft_launcher_win::windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_EXTENDED_FRAME_BOUNDS};
        use ft_launcher_win::windows::Win32::Graphics::Gdi::GetUpdateRect;
        use ft_launcher_win::windows::Win32::System::Threading::{GetGuiResources, OpenProcess, GR_GDIOBJECTS, GR_USEROBJECTS, PROCESS_QUERY_LIMITED_INFORMATION};
        use ft_launcher_win::windows::Win32::UI::Input::KeyboardAndMouse::{VK_BACK, VK_DOWN, VK_F4, VK_MENU, VK_TAB};
        use ft_launcher_win::windows::Win32::UI::HiDpi::GetDpiForWindow;
        use ft_launcher_win::windows::Win32::UI::WindowsAndMessaging::{
            GetAncestor, GetClientRect, IsWindow, SendMessageTimeoutW, SetWindowPos, ShowWindowAsync, GA_ROOT, HWND_TOPMOST, SMTO_ABORTIFHUNG, SWP_ASYNCWINDOWPOS,
            SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW, SW_HIDE, WM_CLOSE,
        };
        use std::collections::{BTreeMap, BTreeSet};
        use std::io::Write as _;
        use std::path::PathBuf;
        use std::sync::atomic::{AtomicU8, Ordering};

        const CLASS: &str = ft_launcher_win::settings::CLASS;
        const FRONT: usize = 1;
        const MINIMIZE: usize = 2;
        const CLOSE: usize = 3;
        const DPI: usize = 4;
        const QUERY: usize = 5;
        /// `TestCommand::Page(PageId::Launcher)`: 6 with the page's row in the high word.
        const PAGE_LAUNCHER: usize = 6 | (1 << 16);

        /// 04's PR 5: the 快捷键 page (pr5-sketch 10.2). Each test runs its own data folder; every chord is
        /// Ctrl+Alt+Shift with F13 to F17; a chord the test holds is this module's [`Rival`], released on the thread
        /// that registered it when its guard drops, a failed path too (S6). No test here uses the kit's `hold_chord`.
        mod hotkeys_page {
            use super::*;
            use ft_launcher_win::app::WM_TEST_RECORD;
            use ft_launcher_win::windows::Win32::UI::Input::KeyboardAndMouse::{INPUT, VIRTUAL_KEY, VK_SHIFT};
            use std::sync::atomic::AtomicI32;
            use std::sync::mpsc;

            /// `TestCommand::Page(PageId::Hotkeys)`.
            const PAGE_HOTKEYS: usize = 6 | (3 << 16);
            /// `TestCommand::Page(PageId::Quiet)` (the fifth page, after 快捷键).
            const PAGE_QUIET: usize = 6 | (4 << 16);
            /// `TestCommand::Page(PageId::Appearance)`.
            const PAGE_APPEARANCE: usize = 6 | (2 << 16);
            /// `TestCommand::Page(PageId::General)`.
            const PAGE_GENERAL: usize = 6;
            const SUMMON: usize = 0;
            const HISTORY: usize = 1;
            /// The kit's two chords: the launcher's and the history's hotkeys in every desktop test.
            const F9: u16 = 0x78;
            const F11: u16 = 0x7A;
            /// The chords this module records and holds: keys a person rarely has.
            const F13: u16 = 0x7C;
            const F14: u16 = 0x7D;
            const F15: u16 = 0x7E;
            const F16: u16 = 0x7F;
            const F17: u16 = 0x80;
            /// The tray seam's 设置 and 退出 (menu items 3 and 4, the separator counted).
            const TRAY_SETTINGS: usize = 13;
            const TRAY_QUIT: usize = 14;
            /// The sentence of a hotkey notice whose click opens 快捷键.
            const LINK: &str = "点击此提示，打开设置";
            const NOTICE_CLASS: &str = "FinalTools.Notice";

            /// The name every text gives Ctrl+Alt+Shift+`vk`, for F1 to F24.
            fn name_of(vk: u16) -> String {
                format!("Ctrl+Alt+Shift+F{}", vk - 0x70 + 1)
            }

            /// WM_TEST_RECORD's wParam for Ctrl+Alt+Shift+`vk` in `slot`.
            fn chord(slot: usize, vk: u16) -> usize {
                (slot << 16) | (0b0111 << 8) | usize::from(vk)
            }

            /// WM_TEST_RECORD's wParam for 恢复默认 in `slot`.
            fn default_of(slot: usize) -> usize {
                0x8000_0000 | (slot << 16)
            }

            /// Another program's hold of a combination, played by this test: a thread registers it, then waits; the
            /// release runs on that same thread, its result is checked and tried again a few times, and a release that
            /// keeps failing is reported with its error. On unwind it is tried again and reported by a fallible write
            /// to locked standard error whose error is discarded, never by a second panic (S6, T4). The kit's
            /// `HeldChord` is not edited.
            struct Rival {
                granted: bool,
                release: Option<mpsc::Sender<()>>,
                done: Option<mpsc::Receiver<Result<(), u32>>>,
                thread: Option<std::thread::JoinHandle<()>>,
            }

            impl Rival {
                /// Registers Ctrl+Alt+Shift+`vk` on a thread of this test; `granted` says whether the system gave it.
                fn take(vk: u16) -> Rival {
                    static NEXT: AtomicI32 = AtomicI32::new(0x3D00);
                    let id = NEXT.fetch_add(1, Ordering::SeqCst);
                    let (granted_tx, granted_rx) = mpsc::channel();
                    let (release_tx, release_rx) = mpsc::channel::<()>();
                    let (done_tx, done_rx) = mpsc::channel();
                    let thread = std::thread::spawn(move || {
                        // SAFETY: a thread hotkey of this test, released below on this same thread.
                        let granted = unsafe { RegisterHotKey(None, id, CTRL_ALT_SHIFT, u32::from(vk)) }.is_ok();
                        let _ = granted_tx.send(granted);
                        if !granted {
                            let _ = done_tx.send(Ok(()));
                            return;
                        }
                        // The release asked for, or the guard gone.
                        let _ = release_rx.recv();
                        let mut code = 0;
                        for _ in 0..5 {
                            // SAFETY: as above, on the thread that registered it.
                            match unsafe { UnregisterHotKey(None, id) } {
                                Ok(()) => {
                                    let _ = done_tx.send(Ok(()));
                                    return;
                                }
                                Err(e) => {
                                    code = (e.code().0 & 0xFFFF) as u32;
                                    std::thread::sleep(Duration::from_millis(50));
                                }
                            }
                        }
                        let _ = done_tx.send(Err(code));
                    });
                    let Ok(granted) = granted_rx.recv_timeout(WAIT) else {
                        // No answer in time: the thread is made to give up (the release asked at once, so a late grant
                        // is let go on that thread) and joined before this returns, so nothing is registered after the
                        // test believes it holds nothing (fix 1).
                        drop(release_tx);
                        let _ = thread.join();
                        println!("rival: {} not answered in time; given up", name_of(vk));
                        return Rival { granted: false, release: None, done: None, thread: None };
                    };
                    println!("rival: {} granted {granted}", name_of(vk));
                    Rival { granted, release: Some(release_tx), done: Some(done_rx), thread: Some(thread) }
                }

                fn granted(&self) -> bool {
                    self.granted
                }

                /// Releases it on its own thread: `Err(code)` if every try failed. The test asserts `Ok`.
                fn release(mut self) -> Result<(), u32> {
                    self.finish()
                }

                fn finish(&mut self) -> Result<(), u32> {
                    let Some(done) = self.done.take() else { return Ok(()) };
                    if let Some(tx) = self.release.take() {
                        let _ = tx.send(());
                    }
                    match done.recv_timeout(WAIT) {
                        Ok(r) => {
                            if let Some(t) = self.thread.take() {
                                let _ = t.join();
                            }
                            r
                        }
                        // No answer: the thread is left; a code no system call gives says so.
                        Err(_) => Err(u32::MAX),
                    }
                }
            }

            impl Drop for Rival {
                fn drop(&mut self) {
                    if let Err(code) = self.finish() {
                        if std::thread::panicking() {
                            // T4: a fallible write whose error is discarded, never a second panic.
                            use std::io::Write;
                            let _ = writeln!(std::io::stderr().lock(), "rival: release failed ({code}) while unwinding");
                        } else {
                            panic!("rival: release failed ({code})");
                        }
                    }
                }
            }

            /// Keys this test holds down across waits and assertions (fix 1, R8; the pattern of the kit's `LeftHeld`, the
            /// kit unedited): each is let go when the test lets it go, or when the guard drops on a failed path. While
            /// unwinding, the key-ups go first to the kit's `send_keys` inside `catch_unwind`, so the kit's own list of
            /// held keys is cleared; only if the kit refuses, which it does before it injects anything, do they go
            /// straight to SendInput (fix 2, S4). What was sent is reported by a fallible write to standard error, never
            /// by a panic.
            struct KeysHeld {
                down: Vec<VIRTUAL_KEY>,
            }

            impl KeysHeld {
                fn press(keys: &[VIRTUAL_KEY]) -> KeysHeld {
                    let inputs: Vec<INPUT> = keys.iter().map(|k| key_input(*k, false)).collect();
                    send_keys(&inputs);
                    KeysHeld { down: keys.to_vec() }
                }

                fn release(&mut self, keys: &[VIRTUAL_KEY]) {
                    let inputs: Vec<INPUT> = keys.iter().map(|k| key_input(*k, true)).collect();
                    send_keys(&inputs);
                    self.down.retain(|k| !keys.contains(k));
                }
            }

            impl Drop for KeysHeld {
                fn drop(&mut self) {
                    if self.down.is_empty() {
                        return;
                    }
                    let ups: Vec<INPUT> = self.down.iter().rev().map(|k| key_input(*k, true)).collect();
                    if !std::thread::panicking() {
                        send_keys(&ups);
                        return;
                    }
                    // While unwinding. `send_keys` panics only in its checks before a key (its injection and its list
                    // update do not panic), so a refusal means nothing was sent, and a success is never followed by a
                    // second batch. A refusal leaves the kit's REFUSED set, which covers the rest of this test only:
                    // the next `serial()` clears it while the kit's list of held keys stays stale after the direct
                    // path, so a later test in this process could skip `quiet_desk`. After a direct release this
                    // process must be stopped and a fresh one used; the gate stops at the first failure, which does
                    // that (fix 3, T1).
                    use std::io::Write;
                    let kit = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| send_keys(&ups)));
                    if kit.is_ok() {
                        let _ = writeln!(std::io::stderr().lock(), "keys: {} key-ups sent by the kit while unwinding", ups.len());
                        return;
                    }
                    use ft_launcher_win::windows::Win32::UI::Input::KeyboardAndMouse::SendInput;
                    // SAFETY: key-up inputs built by the kit, for keys this test pressed.
                    let sent = unsafe { SendInput(&ups, std::mem::size_of::<INPUT>() as i32) };
                    let _ = writeln!(
                        std::io::stderr().lock(),
                        "keys: the kit refused while unwinding; {} key-ups sent directly, {sent} accepted",
                        ups.len()
                    );
                }
            }

            /// One complete state file (it ends with the `catalog` line), read raw: the kit's `query` keeps only
            /// `settings_` keys (S4). Each key as written, except the two `hotkey` lines, kept as `hotkey summon` and
            /// `hotkey history`.
            fn raw(setup: &Setup) -> Option<BTreeMap<String, String>> {
                let text = std::fs::read_to_string(setup.state_file()).ok()?;
                if !text.lines().any(|l| l.starts_with("catalog\t")) {
                    return None;
                }
                let mut m = BTreeMap::new();
                for line in text.lines() {
                    let Some((k, v)) = line.split_once('\t') else { continue };
                    match (k, v.split_once('\t')) {
                        ("hotkey", Some((slot, rest))) => m.insert(format!("hotkey {slot}"), rest.to_string()),
                        _ => m.insert(k.to_string(), v.to_string()),
                    };
                }
                Some(m)
            }

            /// Asks the launcher to write its state until one complete state passes `pred`; panics with the last seen.
            /// The query answers with or without a settings window, and the state is written once it is handled.
            fn state(l: &Launcher, setup: &Setup, what: &str, pred: impl Fn(&BTreeMap<String, String>) -> bool) -> BTreeMap<String, String> {
                let mut last = None;
                let ok = wait_until(WAIT, || {
                    assert_eq!(l.command(WM_TEST_SETTINGS, QUERY), 1, "the launcher answered the query");
                    last = raw(setup);
                    last.as_ref().is_some_and(&pred)
                });
                assert!(ok, "{what}: not reached; last state {last:?}\n{}\n{}", desk_line(l.hwnd, l.pid()), desk_report());
                last.unwrap()
            }

            /// The value of `key`; a missing line fails, so an empty value and an absent line are told apart (R16,
            /// X-B4).
            fn need<'a>(m: &'a BTreeMap<String, String>, key: &str) -> &'a str {
                m.get(key).map(String::as_str).unwrap_or_else(|| panic!("no {key} line in the state: {m:?}"))
            }

            fn is(m: &BTreeMap<String, String>, key: &str, value: &str) -> bool {
                m.get(key).is_some_and(|v| v == value)
            }

            /// The `hotkey` line of `slot`: the name and `registered <id>`, `form`, `taken` or `same`.
            fn hotkey_line(m: &BTreeMap<String, String>, slot: &str) -> (String, String) {
                let v = need(m, &format!("hotkey {slot}"));
                let (name, status) = v.split_once('\t').unwrap_or_else(|| panic!("the hotkey {slot} line: {v:?}"));
                (name.to_string(), status.to_string())
            }

            fn has_hotkey(m: &BTreeMap<String, String>, slot: &str, name: &str, status: &str) -> bool {
                m.get(&format!("hotkey {slot}")).is_some_and(|v| v == &format!("{name}\t{status}"))
            }

            /// `hotkey_counts`: registrations and releases since start, and the ids kept aside (R17's barrier).
            fn counts(m: &BTreeMap<String, String>) -> (u32, u32, u32) {
                let f: Vec<u32> = need(m, "hotkey_counts").split('\t').map(|x| x.parse().expect("a count")).collect();
                assert_eq!(f.len(), 3, "the hotkey_counts line: {f:?}");
                (f[0], f[1], f[2])
            }

            /// `notice_entry` (S4).
            fn notice_entry(m: &BTreeMap<String, String>) -> bool {
                need(m, "notice_entry") == "1"
            }

            /// `notice_clicks`: clicks on the notice since start, the barrier of a click (S8).
            fn notice_clicks(m: &BTreeMap<String, String>) -> u32 {
                need(m, "notice_clicks").parse().expect("a count")
            }

            /// `settings_recorder_seen`: main key-downs, WM_HOTKEY, other key-ups and modifier key-ups in the current
            /// attempt, printed and waited on, never a pass condition for what no page settles (R17, S8).
            fn seen(m: &BTreeMap<String, String>) -> (u32, u32, u32, u32) {
                let f: Vec<u32> = need(m, "settings_recorder_seen").split('\t').map(|x| x.parse().expect("a count")).collect();
                assert_eq!(f.len(), 4, "the settings_recorder_seen line: {f:?}");
                (f[0], f[1], f[2], f[3])
            }

            /// The modifier key-ups counted, 0 while the line is missing.
            fn modifier_ups(m: &BTreeMap<String, String>) -> u32 {
                m.get("settings_recorder_seen").and_then(|v| v.split('\t').nth(3)).and_then(|x| x.parse().ok()).unwrap_or(0)
            }

            /// Shows 快捷键 through the page command, before any key, and waits for its first field to have the focus.
            fn to_hotkeys(l: &Launcher, setup: &Setup) -> BTreeMap<String, String> {
                assert_eq!(l.command(WM_TEST_SETTINGS, PAGE_HOTKEYS), 1, "the page command reached the window");
                state(l, setup, "快捷键 shown with the focus on the summon field", |m| is(m, "settings_page", "快捷键") && is(m, "settings_focus", "summon"))
            }

            /// Records `wp` through WM_TEST_RECORD, which answers 1 only while 快捷键 is shown.
            fn record(l: &Launcher, wp: usize) {
                assert_eq!(l.command(WM_TEST_RECORD, wp), 1, "WM_TEST_RECORD found 快捷键 shown");
            }

            /// Enter on the focused field, then the recording seen: keys go to the field from here.
            fn arm(l: &Launcher, setup: &Setup, slot: &str) -> BTreeMap<String, String> {
                state(l, setup, &format!("the focus on {slot} before Enter"), |m| is(m, "settings_focus", slot));
                press(VK_RETURN);
                state(l, setup, &format!("recording {slot}"), |m| is(m, "settings_recording", slot))
            }

            /// Esc, then `recording none`: nothing records before a summon is checked (O-B4, X-B5).
            fn esc_ends(l: &Launcher, setup: &Setup) -> BTreeMap<String, String> {
                press(VK_ESCAPE);
                state(l, setup, "recording none after Esc", |m| is(m, "settings_recording", "none"))
            }

            /// Ctrl+Alt+Shift+`vk` from a window this test drives, then the input window shown in `mode`, then hidden
            /// again by Esc. The settings window, when in front, is one.
            fn summons(l: &Launcher, vk: u16, mode: &str) {
                front_editor_if_needed();
                hotkey_with(VIRTUAL_KEY(vk));
                l.wait_shown(&format!("{} shows {mode}", name_of(vk)), |s| s.mode == mode);
                press(VK_ESCAPE);
                l.wait_hidden(&format!("{mode} hidden after Esc"));
            }

            /// Proof that the launcher released Ctrl+Alt+Shift+`vk`: this test can take it, and gives it back (10.2).
            fn released(vk: u16) {
                let rival = Rival::take(vk);
                assert!(rival.granted(), "{} was released by the launcher, so this test can take it", name_of(vk));
                assert_eq!(rival.release(), Ok(()), "the proof's own hold of {} is released", name_of(vk));
            }

            fn file_bytes(setup: &Setup, file: &str) -> Vec<u8> {
                std::fs::read(setup.data.join(file)).unwrap_or_default()
            }

            /// The history hotkey `clipboard.json` holds; `None` while it does not decode.
            fn clip_hotkey(setup: &Setup) -> Option<Hotkey> {
                match decode(Group::Clipboard, &std::fs::read_to_string(setup.data.join(Group::Clipboard.file())).ok()?) {
                    Ok(Value::Clipboard(c)) => Some(c.hotkey),
                    _ => None,
                }
            }

            fn chord_of(vk: u16) -> Hotkey {
                Hotkey { ctrl: true, alt: true, shift: true, win: false, virtual_key: vk }
            }

            /// Waits until the launcher's log, read once per attempt, meets `pred`; a bounded wait, since its writer
            /// thread may put a line in the file a moment after the call that logged it returned.
            fn wait_log(l: &Launcher, what: &str, pred: impl Fn(&str) -> bool) -> String {
                let mut text = String::new();
                let met = wait_until(WAIT, || {
                    text = l.log_text();
                    pred(&text)
                });
                assert!(met, "{what}\n{text}");
                text
            }

            /// The launcher's notice window while it is shown.
            fn notice_window(l: &Launcher) -> HWND {
                let mut h = HWND::default();
                assert!(
                    wait_until(WAIT, || {
                        h = windows_of_process(NOTICE_CLASS, l.pid()).into_iter().find(|w| is_shown(*w)).unwrap_or_default();
                        !h.is_invalid()
                    }),
                    "the launcher's notice window is shown"
                );
                h
            }

            /// Clicks the middle of the notice window. The desk is quiet first, then the notice is checked still shown
            /// right before the click: a notice hides after its 8 s, and a click after that is said so, not a later
            /// time-out (fix 1).
            fn click_notice(notice: HWND) {
                quiet_desk();
                assert!(is_shown(notice), "the notice had gone before the click (a notice hides after 8 s)");
                let r = rect_of(notice);
                click_at((r.left + r.right) / 2, (r.top + r.bottom) / 2, false);
            }

            /// The shown control of the settings window whose dialog id is `id` (settings/hotkeys.rs: 162 the summon's
            /// field, 164 its reason line).
            fn control(settings: HWND, id: i32) -> HWND {
                use ft_launcher_win::windows::Win32::UI::WindowsAndMessaging::{EnumChildWindows, GetDlgCtrlID};
                unsafe extern "system" fn each(h: HWND, l: LPARAM) -> ft_launcher_win::windows::core::BOOL {
                    // SAFETY: `l` is the vector below, alive for the whole enumeration.
                    unsafe { (*(l.0 as *mut Vec<HWND>)).push(h) };
                    true.into()
                }
                let mut all: Vec<HWND> = Vec::new();
                // SAFETY: an enumeration of a window of the launcher, collected into a vector of this frame.
                unsafe {
                    let _ = EnumChildWindows(Some(settings), Some(each), LPARAM(&mut all as *mut _ as isize));
                }
                // SAFETY: a plain query.
                all.into_iter().find(|h| unsafe { GetDlgCtrlID(*h) } == id && is_shown(*h)).unwrap_or_default()
            }

            /// `text` measured in the settings window's font, as `measure` measures a notice (fix 2, S2): a copy of that
            /// font made here at the control's DPI (settings/mod.rs `make_font`: the program's face at -15 DIP; a font
            /// handle of the launcher means nothing in this process), in a memory device context, with DrawTextW and
            /// DT_CALCRECT: wrapped at the control's client width as a left-aligned static wraps, or on one line with
            /// DT_NOPREFIX. The selection and a measure that is not zero are checked. Returns the text's width and height
            /// and the control's client width and height, in physical pixels.
            fn measured_in(h: HWND, text: &str, wrap: bool) -> (i32, i32, i32, i32) {
                use ft_launcher_win::windows::Win32::Graphics::Gdi::{
                    CreateCompatibleDC, CreateFontW, DeleteDC, DeleteObject, DrawTextW, SelectObject, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET,
                    DT_CALCRECT, DT_EXPANDTABS, DT_NOPREFIX, DT_SINGLELINE, DT_WORDBREAK, OUT_DEFAULT_PRECIS,
                };
                use ft_launcher_win::windows::Win32::UI::HiDpi::GetDpiForWindow;
                use ft_launcher_win::windows::Win32::UI::WindowsAndMessaging::GetClientRect;
                // SAFETY: queries on a control of the launcher, and a memory device context and font made and freed here.
                unsafe {
                    let mut client = RECT::default();
                    GetClientRect(h, &mut client).expect("the control's client area");
                    let dpi = GetDpiForWindow(h).max(96);
                    let font = CreateFontW(
                        -ft_launcher_win::settings::layout::scale(15, dpi),
                        0,
                        0,
                        0,
                        400,
                        0,
                        0,
                        0,
                        DEFAULT_CHARSET,
                        OUT_DEFAULT_PRECIS,
                        CLIP_DEFAULT_PRECIS,
                        CLEARTYPE_QUALITY,
                        0,
                        ft_launcher_win::render::FONT,
                    );
                    assert!(!font.is_invalid(), "a copy of the settings font at DPI {dpi}");
                    let dc = CreateCompatibleDC(None);
                    if dc.is_invalid() {
                        // Fix 3, T2: the font is freed on this branch too.
                        let _ = DeleteObject(font.into());
                        panic!("a memory device context");
                    }
                    let old = SelectObject(dc, font.into());
                    let selected = !old.is_invalid();
                    let mut rc = RECT { left: 0, top: 0, right: client.right, bottom: 0 };
                    let mut wide: Vec<u16> = text.encode_utf16().collect();
                    let flags = DT_CALCRECT | if wrap { DT_WORDBREAK | DT_EXPANDTABS } else { DT_SINGLELINE | DT_NOPREFIX };
                    DrawTextW(dc, &mut wide, &mut rc, flags);
                    if selected {
                        SelectObject(dc, old);
                    }
                    let _ = DeleteDC(dc);
                    let _ = DeleteObject(font.into());
                    assert!(selected, "the settings font was selected for the measure of {text:?}");
                    let (wide_px, high_px) = (rc.right - rc.left, rc.bottom - rc.top);
                    assert!(wide_px > 0 && high_px > 0, "a measure of {text:?} that is not zero: {wide_px} x {high_px}");
                    (wide_px, high_px, client.right, client.bottom)
                }
            }

            /// The page: both stored names, both reason lines present and empty, the fields' window texts, nothing
            /// recording, and the start's ids 1 and 2 with nothing released.
            /// Writes: the launcher (`hotkey`, `hotkey_counts`) and the window (`settings_*`), at each `QUERY`, on this
            /// test's path. Reads: the raw state file. Precondition: the page and the focus seen before anything is
            /// asserted. Log: not read.
            #[test]
            fn hotkeys_page_shows_both_hotkeys_and_their_state() {
                let _one = serial();
                let _desk = Desk::new();
                let setup = setup("pr5-page");
                let l = setup.start_test_build();
                let _evidence = Evidence::new("hotkeys_page_shows_both_hotkeys_and_their_state", &setup, &l);
                println!("premise: start ids are today's 1 and 2");
                open_settings(&l, &setup);
                let m = to_hotkeys(&l, &setup);
                assert_eq!(need(&m, "settings_summon"), name_of(F9));
                assert_eq!(need(&m, "settings_history"), name_of(F11));
                assert_eq!(need(&m, "settings_summon_reason"), "");
                assert_eq!(need(&m, "settings_history_reason"), "");
                assert_eq!(need(&m, "settings_summon_window"), format!("呼出快捷键：{}", name_of(F9)));
                assert_eq!(need(&m, "settings_history_window"), format!("剪贴板历史快捷键：{}", name_of(F11)));
                assert_eq!(need(&m, "settings_recording"), "none");
                assert_eq!(hotkey_line(&m, "summon"), (name_of(F9), "registered 1".to_string()));
                assert_eq!(hotkey_line(&m, "history"), (name_of(F11), "registered 2".to_string()));
                assert_eq!(counts(&m), (2, 0, 0));
                l.quit();
            }

            /// A recorded summon hotkey is held and saved at once, the old one is released, and a restart on the file
            /// as written holds it (K-405).
            /// Writes: the store (`settings.json`), the launcher (`hotkey`, `hotkey_counts`) at each `QUERY`, the
            /// restarted launcher's log line at its start. Reads: the decoded file, the raw state, the log. Precondition:
            /// 快捷键 shown before the record; the rival granted before its release is asserted. Log: read only inside
            /// `wait_log`, bounded.
            #[test]
            fn a_recorded_summon_hotkey_replaces_the_old_at_once() {
                let _one = serial();
                let _desk = Desk::new();
                let setup = setup("pr5-summon");
                let mut l = setup.start_test_build();
                let evidence = Evidence::new("a_recorded_summon_hotkey_replaces_the_old_at_once", &setup, &l);
                println!("premise: release proved by taking the old chord");
                open_settings(&l, &setup);
                to_hotkeys(&l, &setup);
                record(&l, chord(SUMMON, F13));
                let m = state(&l, &setup, "the summon held as F13", |m| has_hotkey(m, "summon", &name_of(F13), "registered 3"));
                assert_eq!(counts(&m), (3, 1, 0), "one registration and one release since start");
                assert!(wait_until(WAIT, || file_settings(&setup).is_some_and(|s| s.hotkey == chord_of(F13))), "settings.json holds F13");
                released(F9);
                summons(&l, F13, "launcher");
                l.wait("the tray icon shown", |s| s.tray.as_ref().is_some_and(|t| t.shown));
                assert_eq!(l.tray(TRAY_QUIT), 1, "the tray's 退出");
                assert_eq!(l.wait_exit(WAIT), Some(0), "the first run exits 0");
                drop(evidence);
                let l = setup.start_as_written();
                let _evidence = Evidence::new("a_recorded_summon_hotkey_replaces_the_old_at_once (restart)", &setup, &l);
                wait_log(&l, "the restart registers F13", |t| t.contains(&format!("hotkey {} registered: true", name_of(F13))));
                state(&l, &setup, "the restart holds F13 under id 1", |m| has_hotkey(m, "summon", &name_of(F13), "registered 1"));
                summons(&l, F13, "launcher");
                l.quit();
            }

            /// A recorded history hotkey is held and saved in `clipboard.json`, and the old one is released.
            /// Writes: the store (`clipboard.json`), the launcher's raw lines at each `QUERY`. Reads: the decoded file,
            /// the raw state. Precondition: 快捷键 shown before the record. Log: not read.
            #[test]
            fn a_recorded_history_hotkey_replaces_the_old_and_is_saved() {
                let _one = serial();
                let _desk = Desk::new();
                let setup = setup("pr5-history");
                let l = setup.start_test_build();
                let _evidence = Evidence::new("a_recorded_history_hotkey_replaces_the_old_and_is_saved", &setup, &l);
                println!("premise: release proved by taking the old chord");
                open_settings(&l, &setup);
                to_hotkeys(&l, &setup);
                record(&l, chord(HISTORY, F14));
                let m = state(&l, &setup, "the history held as F14", |m| has_hotkey(m, "history", &name_of(F14), "registered 3"));
                assert_eq!(counts(&m), (3, 1, 0));
                assert!(wait_until(WAIT, || clip_hotkey(&setup) == Some(chord_of(F14))), "clipboard.json holds F14");
                released(F11);
                summons(&l, F14, "history");
                l.quit();
            }

            /// K-406 by the seam: a combination this test holds is refused with the taken line, nothing is saved or
            /// released, and the old hotkey still summons.
            /// Writes: the window's reason and window lines, the launcher's raw lines, at each `QUERY`. Reads: the raw
            /// state, the file's bytes. Precondition: the rival granted before the record. Log: not read.
            #[test]
            fn k406_a_combination_another_program_holds_is_refused() {
                let _one = serial();
                let _desk = Desk::new();
                let setup = setup("pr5-k406");
                let l = setup.start_test_build();
                let _evidence = Evidence::new("k406_a_combination_another_program_holds_is_refused", &setup, &l);
                println!("premise: the rival is this test's Rival");
                open_settings(&l, &setup);
                to_hotkeys(&l, &setup);
                let before = file_bytes(&setup, SETTINGS_FILE);
                let rival = Rival::take(F15);
                assert!(rival.granted(), "this test holds F15");
                record(&l, chord(SUMMON, F15));
                let taken = format!("{} 已被系统或其他程序占用，未更改。", name_of(F15));
                let m = state(&l, &setup, "the taken line", |m| is(m, "settings_summon_reason", &taken));
                assert!(need(&m, "settings_summon_window").ends_with(&taken), "the window text carries the line: {m:?}");
                assert_eq!(need(&m, "settings_recording"), "summon", "a refused record arms again");
                assert_eq!(hotkey_line(&m, "summon"), (name_of(F9), "registered 1".to_string()));
                assert_eq!(counts(&m), (2, 0, 0), "nothing released or registered");
                assert_eq!(file_bytes(&setup, SETTINGS_FILE), before, "settings.json unchanged");
                esc_ends(&l, &setup);
                summons(&l, F9, "launcher");
                assert_eq!(rival.release(), Ok(()));
                l.quit();
            }

            /// K-406 by keys: what the field saw of a chord another program holds is printed, never failed; after Esc
            /// nothing records and the old hotkey still summons.
            /// Writes: the window's `settings_recorder_seen` and reason, by the window as the keys arrive, published at
            /// each `QUERY`. Reads: the raw state. Precondition: `recording summon` seen before the chord. Log: not
            /// read.
            #[test]
            fn k406_by_keys_prints_what_the_field_saw() {
                let _one = serial();
                let _desk = Desk::new();
                let setup = setup("pr5-k406-keys");
                let l = setup.start_test_build();
                let _evidence = Evidence::new("k406_by_keys_prints_what_the_field_saw", &setup, &l);
                open_settings(&l, &setup);
                to_hotkeys(&l, &setup);
                let rival = Rival::take(F15);
                assert!(rival.granted(), "this test holds F15");
                arm(&l, &setup, "summon");
                hotkey_with(VIRTUAL_KEY(F15));
                // Up to WAIT for the three modifier key-ups; a delivery that never comes is printed, never failed.
                let mut last = None;
                let complete = wait_until(WAIT, || {
                    assert_eq!(l.command(WM_TEST_SETTINGS, QUERY), 1);
                    last = raw(&setup);
                    last.as_ref().is_some_and(|m| modifier_ups(m) >= 3)
                });
                let m = last.unwrap_or_default();
                let s = if m.contains_key("settings_recorder_seen") { seen(&m) } else { (0, 0, 0, 0) };
                let reason = m.get("settings_summon_reason").cloned().unwrap_or_default();
                println!("PR5-OPEN-CLAIM K406-KEYS reason={reason} seen={},{},{},{}{}", s.0, s.1, s.2, s.3, if complete { "" } else { " incomplete" });
                let m = esc_ends(&l, &setup);
                assert_eq!(hotkey_line(&m, "summon"), (name_of(F9), "registered 1".to_string()), "the stored hotkey unchanged");
                assert_eq!(counts(&m), (2, 0, 0));
                summons(&l, F9, "launcher");
                assert_eq!(rival.release(), Ok(()));
                l.quit();
            }

            /// K-407: the history cannot take the summon hotkey; the field keeps recording (Q1) and nothing changes.
            /// Writes: the window's reason and seen lines, the launcher's raw lines, at each `QUERY`. Reads: the raw
            /// state, the file's bytes. Precondition: `focus history` and `recording history` seen before the chord.
            /// Log: not read.
            #[test]
            fn k407_the_history_cannot_take_the_summon_hotkey() {
                let _one = serial();
                let _desk = Desk::new();
                let setup = setup("pr5-k407");
                let l = setup.start_test_build();
                let _evidence = Evidence::new("k407_the_history_cannot_take_the_summon_hotkey", &setup, &l);
                open_settings(&l, &setup);
                to_hotkeys(&l, &setup);
                let before = file_bytes(&setup, Group::Clipboard.file());
                press(VK_TAB);
                press(VK_TAB);
                arm(&l, &setup, "history");
                hotkey_with(VIRTUAL_KEY(F9));
                let mut last = None;
                let complete = wait_until(WAIT, || {
                    assert_eq!(l.command(WM_TEST_SETTINGS, QUERY), 1);
                    last = raw(&setup);
                    last.as_ref().is_some_and(|m| modifier_ups(m) >= 3)
                });
                let s = last.as_ref().filter(|m| m.contains_key("settings_recorder_seen")).map_or((0, 0, 0, 0), seen);
                println!("PR5-OPEN-CLAIM K407-KEYDOWN downs={} modifier_ups={}{}", s.0, s.3, if complete { "" } else { " incomplete" });
                let equal = format!("{} 已被呼出快捷键占用。", name_of(F9));
                let m = state(&l, &setup, "the equal line", |m| is(m, "settings_history_reason", &equal));
                assert_eq!(need(&m, "settings_recording"), "history", "still recording (Q1)");
                assert_eq!(hotkey_line(&m, "summon"), (name_of(F9), "registered 1".to_string()));
                assert_eq!(hotkey_line(&m, "history"), (name_of(F11), "registered 2".to_string()));
                assert_eq!(counts(&m), (2, 0, 0));
                assert_eq!(file_bytes(&setup, Group::Clipboard.file()), before, "clipboard.json unchanged");
                esc_ends(&l, &setup);
                summons(&l, F11, "history");
                summons(&l, F9, "launcher");
                l.quit();
            }

            /// K-408: Shift alone, then K alone, then Esc change nothing; each refusal is said, and Esc clears it. With
            /// the modifiers-only line shown, the reason line and the field are measured in the settings font and the
            /// page is captured under [`CAPTURES`] as `pr5-hotkeys-refusal-<dpi>-<secs>-<pid>.bmp` (fix 1, R3), as
            /// `settings_window_capture_is_saved` captures (fix 2, S1): the desk's topmost editor set aside across the
            /// copy, the window's visible bounds, every grid point the window's own before and after the copy, and the
            /// line painted inside the reason control; the editor is back, where it was, before K.
            /// Writes: the window's reason and window lines as each key arrives, published at each `QUERY`. Reads: the
            /// raw state, the file's bytes, the controls' rectangles, the window's pixels. Precondition: `recording
            /// summon` before Shift; each line seen before the next key; the line seen before the measure and the
            /// capture; the editor shown again and the settings window in front before K. Log: not read.
            #[test]
            fn k408_shift_k_and_esc_change_nothing() {
                let _one = serial();
                let desk = Desk::new();
                let setup = setup("pr5-k408");
                let l = setup.start_test_build();
                let _evidence = Evidence::new("k408_shift_k_and_esc_change_nothing", &setup, &l);
                println!("premise: K-408, three presses");
                open_settings(&l, &setup);
                to_hotkeys(&l, &setup);
                let before = file_bytes(&setup, SETTINGS_FILE);
                arm(&l, &setup, "summon");
                let only = ft_launcher_win::settings::hotkeys::text::MODIFIERS_ONLY;
                press(VK_SHIFT);
                let m = state(&l, &setup, "the modifiers-only line", |m| is(m, "settings_summon_reason", only));
                assert!(need(&m, "settings_summon_window").ends_with(only), "{m:?}");
                // R3: from the controls' own rectangles and the settings font (S2), the line shown, the longest lines a row can
                // show (the Taken line, and PR 6's Lost line with the same key) and the field's texts are not cut; then the
                // page with the line is captured.
                let window: HWND = HWND(need(&m, "settings_hwnd").parse::<usize>().expect("a handle") as *mut _);
                let (reason, field) = (control(window, 164), control(window, 162));
                assert!(!reason.is_invalid() && !field.is_invalid(), "the summon's reason line and field are shown");
                let longest = "Ctrl+Alt+Shift+Win+PrintScreen 已被系统或其他程序占用，现在不可用。请录制另一个快捷键。";
                let lost = ft_launcher_win::settings::hotkeys::text::unavailable("Ctrl+Alt+Shift+Win+PrintScreen", ft_prefs_core::table::Why::Lost);
                for text in [only, longest, lost.as_str()] {
                    let (_, h, w, room) = measured_in(reason, text, true);
                    println!("reason line {w} x {room} px: {text} takes {h} px");
                    assert!(h <= room, "the reason line holds {text:?}: {h} px in {room}");
                }
                // SAFETY: a plain query.
                let dpi = unsafe { ft_launcher_win::windows::Win32::UI::HiDpi::GetDpiForWindow(field) }.max(96);
                let pad = ft_launcher_win::settings::layout::scale(6, dpi);
                for text in [ft_launcher_win::settings::hotkeys::text::RECORDING.to_string(), name_of(F16)] {
                    let (wide, _, w, _) = measured_in(field, &text, false);
                    println!("field {w} px wide at DPI {dpi}: {text} takes {wide} px");
                    assert!(wide <= w - 2 * pad, "the field holds {text:?}: {wide} px in {}", w - 2 * pad);
                }
                let editor_rect = rect_of(desk.editor);
                let aside = EditorAside::new(desk.editor);
                assert_eq!(foreground(), window, "the settings window stays in front with the editor aside; {}", desk_line(l.hwnd, l.pid()));
                let r = visible_bounds(window);
                let (cw, ch) = (r.right - r.left, r.bottom - r.top);
                let line = rect_of(reason);
                let inside = RECT {
                    left: (line.left - r.left).max(0),
                    top: (line.top - r.top).max(0),
                    right: (line.right - r.left).min(cw),
                    bottom: (line.bottom - r.top).min(ch),
                };
                assert!(inside.left < inside.right && inside.top < inside.bottom, "the reason line {line:?} lies in the visible bounds {r:?}");
                let mut pixels = Vec::new();
                let painted_now = wait_until(WAIT, || {
                    assert_all_its_own(window, r, "before the 快捷键 capture");
                    pixels = window_pixels(r.left, r.top, cw, ch);
                    assert_all_its_own(window, r, "after the 快捷键 capture");
                    painted(&pixels, cw, inside)
                });
                assert!(painted_now, "the modifiers-only line was painted inside the reason line {line:?}");
                drop(aside);
                assert!(wait_until(WAIT, || is_shown(desk.editor)), "the desk's editor shown again");
                let back = rect_of(desk.editor);
                assert_eq!(
                    (back.left, back.top, back.right, back.bottom),
                    (editor_rect.left, editor_rect.top, editor_rect.right, editor_rect.bottom),
                    "the desk's editor where it was"
                );
                assert_eq!(foreground(), window, "the settings window still in front; {}", desk_line(l.hwnd, l.pid()));
                let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
                let path = Path::new(CAPTURES).join(format!("pr5-hotkeys-refusal-{dpi}-{secs}-{}.bmp", std::process::id()));
                save_bmp(&path, cw, ch, &pixels);
                println!("the 快捷键 page with the modifiers-only line, {cw} x {ch} at DPI {dpi}, is saved as {}", path.display());
                press(VIRTUAL_KEY(0x4B));
                let no_modifier = ft_launcher_win::settings::hotkeys::text::no_modifier("K");
                state(&l, &setup, "the no-modifier line naming K", |m| is(m, "settings_summon_reason", &no_modifier));
                let m = esc_ends(&l, &setup);
                assert_eq!(need(&m, "settings_summon_reason"), "", "Esc clears the line");
                assert_eq!(file_bytes(&setup, SETTINGS_FILE), before, "settings.json unchanged");
                summons(&l, F9, "launcher");
                l.quit();
            }

            /// A chord by keys is taken at its first key-up; the modifiers' key-ups drain; no menu mode follows. The
            /// four keys are held through [`KeysHeld`], so a failed wait or assertion lets them go (fix 1, R8).
            /// Writes: the window's seen, recording and stored lines as the keys arrive, the store, published at each
            /// `QUERY`. Reads: the raw state, the decoded file. Precondition: F13's key-down counted before F13 goes
            /// up; three modifier key-ups counted before the menu state is read. Log: not read.
            #[test]
            fn a_chord_by_keys_is_taken_on_release() {
                let _one = serial();
                let _desk = Desk::new();
                let setup = setup("pr5-chord");
                let l = setup.start_test_build();
                let _evidence = Evidence::new("a_chord_by_keys_is_taken_on_release", &setup, &l);
                println!("premise: taken at the first key-up; Alt's key-up drained");
                open_settings(&l, &setup);
                to_hotkeys(&l, &setup);
                arm(&l, &setup, "summon");
                let mut keys = KeysHeld::press(&[VK_CONTROL, VK_MENU, VK_SHIFT, VIRTUAL_KEY(F13)]);
                let m = state(&l, &setup, "F13's key-down counted", |m| m.contains_key("settings_recorder_seen") && seen(m).0 >= 1);
                assert_eq!(need(&m, "settings_recording"), "summon", "still recording while all four are held");
                assert_eq!(hotkey_line(&m, "summon").0, name_of(F9), "nothing stored yet");
                keys.release(&[VIRTUAL_KEY(F13)]);
                state(&l, &setup, "F13 stored at its key-up", |m| is(m, "settings_summon", &name_of(F13)));
                assert!(wait_until(WAIT, || file_settings(&setup).is_some_and(|s| s.hotkey == chord_of(F13))), "settings.json holds F13");
                keys.release(&[VK_CONTROL, VK_MENU, VK_SHIFT]);
                let m = state(&l, &setup, "three modifier key-ups counted", |m| modifier_ups(m) >= 3);
                assert_eq!(need(&m, "settings_recording"), "none");
                assert_eq!(need(&m, "settings_focus"), "summon");
                assert_eq!(need(&m, "settings_menu_mode"), "0", "Alt's key-up was drained: no menu mode");
                summons(&l, F13, "launcher");
                l.quit();
            }

            /// Tab ends a recording and moves on; a page switch ends one too; nothing is saved.
            /// Writes: the window's focus, recording and page lines, published at each `QUERY`, for every open page.
            /// Reads: the raw state, the files' bytes. Precondition: each focus seen before the next key. Log: not read.
            #[test]
            fn tab_or_a_page_switch_ends_recording() {
                let _one = serial();
                let _desk = Desk::new();
                let setup = setup("pr5-tab");
                let l = setup.start_test_build();
                let _evidence = Evidence::new("tab_or_a_page_switch_ends_recording", &setup, &l);
                open_settings(&l, &setup);
                to_hotkeys(&l, &setup);
                let before = (file_bytes(&setup, SETTINGS_FILE), file_bytes(&setup, Group::Clipboard.file()));
                arm(&l, &setup, "summon");
                press(VK_TAB);
                let m = state(&l, &setup, "the focus on summon_default", |m| is(m, "settings_focus", "summon_default"));
                assert_eq!(need(&m, "settings_recording"), "none", "Tab ended the recording");
                press(VK_TAB);
                arm(&l, &setup, "history");
                assert_eq!(l.command(WM_TEST_SETTINGS, PAGE_APPEARANCE), 1);
                let m = state(&l, &setup, "外观 shown", |m| is(m, "settings_page", "外观"));
                assert_eq!(need(&m, "settings_recording"), "none", "the switch ended the recording");
                assert_eq!(l.command(WM_TEST_SETTINGS, PAGE_HOTKEYS), 1);
                let m = state(&l, &setup, "快捷键 again", |m| is(m, "settings_page", "快捷键"));
                assert_eq!(need(&m, "settings_recording"), "none");
                assert_eq!((file_bytes(&setup, SETTINGS_FILE), file_bytes(&setup, Group::Clipboard.file())), before, "the files unchanged");
                l.quit();
            }

            /// 恢复默认 targets the test build's defaults, Ctrl+Alt+Shift+F16 and F17; a refused one says why and arms
            /// nothing; Enter on 恢复默认 applies it (R16).
            /// Writes: the window's lines, the launcher's raw lines, the store, published at each `QUERY`. Reads: the raw
            /// state, the decoded files. Precondition: the rival granted before the first 恢复默认; `focus
            /// history_default` before Enter. Log: not read.
            #[test]
            fn restore_default_takes_the_test_builds_defaults() {
                let _one = serial();
                let _desk = Desk::new();
                let setup = setup("pr5-default");
                let l = setup.start_test_build();
                let _evidence = Evidence::new("restore_default_takes_the_test_builds_defaults", &setup, &l);
                println!("premise: desktop-test defaults, never Alt+Space");
                open_settings(&l, &setup);
                to_hotkeys(&l, &setup);
                let rival = Rival::take(F16);
                assert!(rival.granted(), "this test holds F16");
                record(&l, default_of(SUMMON));
                let taken = format!("{} 已被系统或其他程序占用，未更改。", name_of(F16));
                let m = state(&l, &setup, "the refused 恢复默认's reason", |m| is(m, "settings_summon_reason", &taken));
                assert_eq!(need(&m, "settings_recording"), "none", "a refused 恢复默认 arms nothing");
                assert_eq!(hotkey_line(&m, "summon"), (name_of(F9), "registered 1".to_string()));
                assert_eq!(rival.release(), Ok(()));
                record(&l, default_of(SUMMON));
                let m = state(&l, &setup, "the summon at F16", |m| is(m, "settings_summon", &name_of(F16)) && is(m, "settings_summon_reason", ""));
                assert!(hotkey_line(&m, "summon").1.starts_with("registered "), "{m:?}");
                state(&l, &setup, "the focus still on summon", |m| is(m, "settings_focus", "summon"));
                for _ in 0..3 {
                    press(VK_TAB);
                }
                state(&l, &setup, "the focus on history_default", |m| is(m, "settings_focus", "history_default"));
                press(VK_RETURN);
                let m = state(&l, &setup, "the history at F17", |m| is(m, "settings_history", &name_of(F17)));
                assert_eq!(hotkey_line(&m, "summon"), (name_of(F16), hotkey_line(&m, "summon").1));
                assert!(hotkey_line(&m, "history").1.starts_with("registered "), "{m:?}");
                assert!(wait_until(WAIT, || file_settings(&setup).is_some_and(|s| s.hotkey == chord_of(F16))), "settings.json holds F16");
                assert!(wait_until(WAIT, || clip_hotkey(&setup) == Some(chord_of(F17))), "clipboard.json holds F17");
                released(F9);
                released(F11);
                l.quit();
            }

            /// An unavailable row (REQ-416 ③) is marked with its line, and a recording recovers it.
            /// Writes: the window's lines, the launcher's raw lines, published at each `QUERY`. Reads: the raw state.
            /// Precondition: the tray shown before its 设置; the settings window shown before the page command (its
            /// foreground printed). Log: not read.
            #[test]
            fn an_unavailable_row_is_marked_and_a_recording_recovers_it() {
                let _one = serial();
                let _desk = Desk::new();
                let mut setup = setup("pr5-unavailable");
                setup.settings.hotkey = BAD;
                let l = setup.start_test_build();
                let _evidence = Evidence::new("an_unavailable_row_is_marked_and_a_recording_recovers_it", &setup, &l);
                println!("premise: REQ-416 ③; BAD has no summon, so the tray opens the window (X-B7)");
                l.wait("the tray icon shown", |s| s.tray.as_ref().is_some_and(|t| t.shown));
                assert_eq!(l.tray(TRAY_SETTINGS), 1, "the tray's 设置");
                let mut hwnd = HWND::default();
                assert!(
                    wait_until(WAIT, || {
                        hwnd = live(&l).into_iter().find(|h| is_shown(*h)).unwrap_or_default();
                        !hwnd.is_invalid()
                    }),
                    "the settings window shown\n{}",
                    desk_line(l.hwnd, l.pid())
                );
                // Printed, as PR 3's tray test prints it: the system may deny the foreground. Nothing below needs it:
                // the page command and the record seam are messages (fix 1).
                println!("the settings window in front after the tray's 设置: {}", foreground() == hwnd);
                let m = to_hotkeys(&l, &setup);
                let line = format!("{BAD_TEXT} 不是可用的组合，现在不可用。请录制新的快捷键。");
                assert_eq!(need(&m, "settings_summon_reason"), line);
                assert!(need(&m, "settings_summon_window").ends_with(&line), "{m:?}");
                assert_eq!(hotkey_line(&m, "summon"), (BAD_TEXT.to_string(), "form".to_string()));
                record(&l, chord(SUMMON, F13));
                let m = state(&l, &setup, "the summon held as F13", |m| is(m, "settings_summon", &name_of(F13)));
                assert!(hotkey_line(&m, "summon").1.starts_with("registered "), "{m:?}");
                assert_eq!(need(&m, "settings_summon_reason"), "");
                l.quit();
            }

            /// K-418: a summon hotkey another program took while the tray is hidden gives a notice whose click opens
            /// 快捷键 with the taken line; a second start still summons; 设置 still reaches the window; once the other
            /// program lets go, the window's activation holds the hotkey again.
            /// Writes: the store (the record), the launcher's `notice_entry`, `hotkey` and window lines at each
            /// `QUERY`, the second process's exit, the history shown by F11. Reads: the raw state, the kit state's
            /// notice and mode, the exit code, the foreground. Precondition: the rival granted before the restart; the
            /// notice and its entry seen before the click; the input field's text seen before Enter; the history shown
            /// and the launcher in front before FRONT. Log: not read.
            #[test]
            fn k418_a_taken_hotkey_with_the_tray_hidden_and_the_notice_entry() {
                let _one = serial();
                let _desk = Desk::new();
                let setup = setup("pr5-k418");
                std::fs::write(setup.data.join(Group::Preferences.file()), r#"{"v":1,"data":{"tray":false}}"#).unwrap();
                let mut l = setup.start_test_build();
                let evidence = Evidence::new("k418_a_taken_hotkey_with_the_tray_hidden_and_the_notice_entry", &setup, &l);
                open_settings(&l, &setup);
                to_hotkeys(&l, &setup);
                record(&l, chord(SUMMON, F15));
                state(&l, &setup, "the summon held as F15", |m| is(m, "settings_summon", &name_of(F15)));
                assert!(wait_until(WAIT, || file_settings(&setup).is_some_and(|s| s.hotkey == chord_of(F15))), "settings.json holds F15");
                // The hidden tray answers 0 to 退出, so the close goes to the window itself (T5).
                l.command(WM_CLOSE, 0);
                assert_eq!(l.wait_exit(WAIT), Some(0), "the first run exits 0");
                drop(evidence);
                let rival = Rival::take(F15);
                assert!(rival.granted(), "this test holds F15 now");
                let l = setup.start_as_written();
                let _evidence = Evidence::new("k418_a_taken_hotkey_with_the_tray_hidden_and_the_notice_entry (restart)", &setup, &l);
                let s = l.wait("the summon-taken notice", |s| s.notice.as_deref().is_some_and(|n| n.contains("点击此提示")));
                println!("notice: {}", s.notice.unwrap_or_default());
                state(&l, &setup, "the entry flag and the taken row", |m| notice_entry(m) && has_hotkey(m, "summon", &name_of(F15), "taken"));
                let notice = notice_window(&l);
                click_notice(notice);
                let unavailable = format!("{} 已被系统或其他程序占用，现在不可用。请录制另一个快捷键。", name_of(F15));
                let m = state(&l, &setup, "快捷键 open with the taken line", |m| is(m, "settings_page", "快捷键") && is(m, "settings_summon_reason", &unavailable));
                assert!(!notice_entry(&m), "the notice is gone, and its entry with it");
                let hwnd: HWND = HWND(need(&m, "settings_hwnd").parse::<usize>().expect("a handle") as *mut _);
                println!("PR5-OPEN-CLAIM K418-NOTICE-FOREGROUND fg={}", u8::from(foreground() == hwnd));
                // A second start with F15 still held: it hands over, and the input window has the focus.
                let mut second = ChildGuard::spawn(std::process::Command::new(env!("CARGO_BIN_EXE_finaltools")).arg("--data-dir").arg(&setup.data).arg("--no-packaged"));
                assert_eq!(second.wait_for(Duration::from_secs(15)), Some(0), "the second start hands over and exits");
                l.wait_shown("summoned by the second start", |_| true);
                assert!(wait_until(WAIT, || front_is(l.hwnd)), "the input window has the focus; {}", desk_report());
                assert!(l.state().tray.as_ref().is_none_or(|t| !t.shown), "the tray stays hidden");
                l.search("shezhi");
                press(VK_RETURN);
                assert!(wait_until(WAIT, || foreground() == hwnd), "设置 brings the settings window forward; {}", desk_line(l.hwnd, l.pid()));
                state(&l, &setup, "back on 快捷键", |m| is(m, "settings_page", "快捷键"));
                assert_eq!(rival.release(), Ok(()));
                // The window inactive, then active again on the page: the row is tried again. The history's chord,
                // which the restart holds (F11, id 2), puts the launcher's own window in front, so the settings window
                // goes inactive and FRONT may take the foreground back. Not the summon's chord (the row is F15 and not
                // held) and not a second start, which retries by itself and would hide a broken retry (fix 1, R1).
                history_hotkey();
                l.wait_shown("the history shown over the settings window", |s| s.mode == "history");
                assert!(wait_until(WAIT, || foreground() == l.hwnd), "the launcher in front before FRONT; {}", desk_report());
                assert_eq!(l.command(WM_TEST_SETTINGS, FRONT), 1, "the window's front command");
                let m = state(&l, &setup, "the summon held again", |m| is(m, "settings_summon_reason", "") && m.get("hotkey summon").is_some_and(|v| v.contains("\tregistered ")));
                assert_eq!(hotkey_line(&m, "summon").0, name_of(F15));
                l.quit();
            }

            /// A launch failure of an item named like the link sentence carries no entry: its click opens nothing.
            /// Writes: the launcher's `notice_entry` and `notice_clicks`, after the click's gate and decision, published
            /// at each `QUERY`. Reads: the raw state, the kit state's notice, the windows of the settings class.
            /// Precondition: the notice and its flag seen before the click; the click counted before the check. Log:
            /// not read.
            #[test]
            fn a_failed_launch_named_like_the_link_opens_nothing() {
                let _one = serial();
                let _desk = Desk::new();
                let setup = setup("pr5-link-name");
                let docs = setup.root.dir("docs");
                let file = docs.join(format!("{LINK}.txt"));
                std::fs::write(&file, "x").unwrap();
                let mut u = UserData::default();
                u.add_user_item(&file.display().to_string(), false);
                setup.write_user_data(&u);
                let l = setup.start_test_build();
                let _evidence = Evidence::new("a_failed_launch_named_like_the_link_opens_nothing", &setup, &l);
                println!("premise: the entry is a flag, never a search of the text (R9); the click was handled before the check");
                std::fs::remove_file(&file).unwrap();
                l.summon();
                let s = l.search("点击此提示");
                assert!(s.rows.first().is_some_and(|r| r.name.contains(LINK)), "the item is the first row: {:?}", s.names());
                press(VK_RETURN);
                let s = l.wait("the launch failure", |s| s.notice.as_deref().is_some_and(|n| n.contains("无法打开")));
                assert!(s.notice.as_deref().is_some_and(|n| n.contains(LINK)), "the notice names the item: {:?}", s.notice);
                let m = state(&l, &setup, "the notice up, without the entry", |m| m.contains_key("notice"));
                assert!(!notice_entry(&m), "a launch failure carries no entry");
                let clicks = notice_clicks(&m);
                let notice = notice_window(&l);
                click_notice(notice);
                let m = state(&l, &setup, "the click counted", |m| notice_clicks(m) > clicks);
                assert_eq!(notice_clicks(&m), clicks + 1);
                assert!(!m.contains_key("notice"), "the notice hid");
                assert!(!m.contains_key("settings_hwnd"), "no settings window is open");
                assert!(live(&l).is_empty(), "no window of the settings class");
                l.quit();
            }

            /// The settings window releases no hotkey: before, on every page and after closing it, both rows keep ids 1
            /// and 2 and nothing was released and registered again (R17).
            /// Writes: the launcher's `hotkey` and `hotkey_counts`, at each `QUERY`. Reads: the raw state.
            /// Precondition: each page seen before its counts are read. Log: not read.
            #[test]
            fn the_settings_window_releases_no_hotkey() {
                let _one = serial();
                let _desk = Desk::new();
                let setup = setup("pr5-no-release");
                let l = setup.start_test_build();
                let _evidence = Evidence::new("the_settings_window_releases_no_hotkey", &setup, &l);
                println!("premise: the owner's constraint");
                let held = |m: &BTreeMap<String, String>, when: &str| {
                    assert!(has_hotkey(m, "summon", &name_of(F9), "registered 1"), "{when}: {m:?}");
                    assert!(has_hotkey(m, "history", &name_of(F11), "registered 2"), "{when}: {m:?}");
                    assert_eq!(counts(m), (2, 0, 0), "{when}");
                };
                held(&state(&l, &setup, "before", |m| m.contains_key("hotkey_counts")), "before");
                open_settings(&l, &setup);
                for (page, title) in [(PAGE_GENERAL, "常规"), (PAGE_LAUNCHER, "输入窗"), (PAGE_APPEARANCE, "外观"), (PAGE_HOTKEYS, "快捷键"), (PAGE_QUIET, "免打扰")] {
                    assert_eq!(l.command(WM_TEST_SETTINGS, page), 1);
                    held(&state(&l, &setup, title, |m| is(m, "settings_page", title)), title);
                }
                assert_eq!(l.command(WM_TEST_SETTINGS, CLOSE), 1);
                assert!(wait_until(WAIT, || live(&l).into_iter().all(|h| !is_shown(h))), "the settings window closed");
                held(&state(&l, &setup, "after", |m| !m.contains_key("settings_hwnd")), "after");
                summons(&l, F9, "launcher");
                l.quit();
            }

            /// N4: a long joined start notice, 384 characters with the link sentence in two of its parts, is placed and
            /// fits its monitor, and the window's own rectangle is saved under [`CAPTURES`]
            /// (`C:/dev/ft-plans/04-preferences/captures`, outside the repository) as
            /// `pr5-long-notice-<chars>-<secs>-<pid>.bmp`. No maximum is claimed (fix 2, S3). The largest case computed,
            /// 537 characters (pr5-fix2-report S3: all five files set aside, `settings.json` and `clipboard.json` replaced
            /// before the start cutoff with the distinct taken hotkeys Ctrl+Alt+Shift+Win+PrintScreen and
            /// Ctrl+Alt+Shift+Win+ScrollLock, the other three reset; kept names of ten digits with no `-n` suffix, the
            /// longest key names of `keyname`), is built from the product's texts, its report part by `report_notice`
            /// itself, and measured against the same window and work area, the bottom offset of 24 DIP included; about
            /// 780 px high at 150 %. Nothing is held for it. A notice higher than its work area is not clamped: the
            /// program puts its top at the work area's bottom less its height less 24 DIP (app.rs `place_entry`), so its
            /// first lines would lie above the work area.
            /// What the arithmetic proves, and what it does not (fix 1, R9): the window is as high as the program's
            /// placement, no line break changes, and the window lies in its work area. The notice has a border
            /// (WS_BORDER), so its paint rectangle is 2 px lower than the text, as in PR 1's
            /// `the_longest_joined_notice_fits_its_monitor`; the check below cannot see those 2 px, and the capture is
            /// the evidence for them.
            /// Writes: the launcher's notice and `notice_entry` at the start's hold release, published in the state.
            /// Reads: the kit state's notice, the raw state, the notice window's rectangle and this process's measure.
            /// Precondition: the joined notice and its window seen before it is measured. Log: not read.
            #[test]
            fn a_long_joined_notice_with_the_link_fits_and_is_captured() {
                let _one = serial();
                let mut setup = Setup::new("pr5-long-notice");
                setup.settings.hotkey = BAD;
                setup.history_hotkey = BAD;
                setup.write_settings();
                std::fs::write(setup.data.join("actions.json"), "garbage").unwrap();
                std::fs::write(setup.data.join("preferences.json"), "garbage").unwrap();
                std::fs::write(setup.data.join("userdata.json"), "garbage").unwrap();
                let l = setup.start_as_written();
                let parts = [
                    format!("剪贴板历史的快捷键 {BAD_TEXT} 与输入窗的呼出快捷键相同"),
                    format!("保存的呼出快捷键 {BAD_TEXT} 不是可用的组合"),
                    "「动作」「个性化」设置无法读取".to_string(),
                    "「自添条目、别名、固定与使用历史」无法读取".to_string(),
                    "preferences.json.unreadable-".to_string(),
                ];
                let s = l.wait("the joined notice", |s| s.notice.as_deref().is_some_and(|n| parts.iter().all(|p| n.contains(p.as_str()))));
                let notice = s.notice.unwrap();
                let chars = notice.chars().count();
                println!("the placed joined notice: {chars} characters");
                assert_eq!(notice.matches(LINK).count(), 2, "the two hotkey parts carry the link sentence: {notice}");
                let m = state(&l, &setup, "the joined notice's entry", |m| m.contains_key("notice"));
                assert!(notice_entry(&m), "the joined notice carries the entry of its hotkey parts");
                let window = notice_window(&l);
                let fit = measure(window, &notice);
                println!("notice of {chars} characters: {fit:?}");
                let inside = |r: RECT| r.left >= fit.work.left && r.top >= fit.work.top && r.right <= fit.work.right && r.bottom <= fit.work.bottom;
                assert!(inside(fit.window), "the notice window lies inside its monitor's work area: {fit:?}");
                assert_eq!(fit.window.bottom - fit.window.top, fit.place_height + 2 * fit.margin, "this process measures as the program does: {fit:?}");
                assert_eq!(fit.paint_lines, fit.place_lines, "the frame changes no line break: {fit:?}");
                assert!(fit.margin + fit.paint_height <= fit.client_height, "the client area holds every wrapped line but the border's 2 px: {fit:?}");
                // S3: the largest case computed, from the product's texts (the hotkey parts as app.rs `notice_text` and
                // `history_notice_text` write them, with the product's names; the report part by `report_notice`),
                // against the same window's width and work area, the bottom offset included.
                use ft_prefs_core::groups::Holder;
                use ft_prefs_core::notice::{report_notice, Report};
                let taken = |vk: u16| ft_launcher_win::app::hotkey_text(Hotkey { ctrl: true, alt: true, shift: true, win: true, virtual_key: vk });
                let (summon, history) = (taken(0x2C), taken(0x91));
                assert_eq!((summon.as_str(), history.as_str()), ("Ctrl+Alt+Shift+Win+PrintScreen", "Ctrl+Alt+Shift+Win+ScrollLock"));
                let kept = |f: &str| format!("{f}.json.unreadable-1797016455");
                let report = report_notice(&[
                    (Holder::Group(Group::Launcher), Report::Recovered(kept("settings"))),
                    (Holder::Group(Group::Clipboard), Report::Recovered(kept("clipboard"))),
                    (Holder::Group(Group::Actions), Report::Defaults(kept("actions"))),
                    (Holder::Group(Group::Preferences), Report::Defaults(kept("preferences"))),
                    (Holder::UserData, Report::Defaults(kept("userdata"))),
                ])
                .expect("a report of five holders");
                let largest = [
                    format!("FinalTools：快捷键 {summon} 已被其他程序占用，暂时无法用它呼出输入窗。{LINK}更换快捷键；在此之前，再次启动 FinalTools 即可呼出输入窗。"),
                    format!("FinalTools：快捷键 {history} 已被其他程序占用，暂时无法用它呼出剪贴板历史。{LINK}更换剪贴板历史的快捷键。"),
                    report,
                ]
                .join(" ");
                assert_eq!(largest.chars().count(), 537, "the largest start notice computed: {largest}");
                let long = measure(window, &largest);
                let below = Dpi(long.dpi).px(24);
                println!("the largest start notice computed, 537 characters: {long:?}; bottom offset {below} px");
                assert!(
                    long.place_height + 2 * long.margin + below <= long.work.bottom - long.work.top,
                    "the 537-character notice, placed 24 DIP above the work area's bottom, fits its work area's height: {long:?}"
                );
                let (w, h) = (fit.window.right - fit.window.left, fit.window.bottom - fit.window.top);
                let inner = RECT {
                    left: fit.client.left - fit.window.left + 2,
                    top: fit.client.top - fit.window.top + 2,
                    right: fit.client.right - fit.window.left - 2,
                    bottom: fit.client.bottom - fit.window.top - 2,
                };
                let mut pixels = Vec::new();
                let drawn = wait_until(WAIT, || {
                    assert_uncovered(window, fit.window, "before the capture");
                    pixels = window_pixels(fit.window.left, fit.window.top, w, h);
                    assert_uncovered(window, fit.window, "after the capture");
                    painted(&pixels, w, inner)
                });
                assert!(drawn, "the notice window's text was painted");
                let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
                let path = Path::new(CAPTURES).join(format!("pr5-long-notice-{chars}-{secs}-{}.bmp", std::process::id()));
                save_bmp(&path, w, h, &pixels);
                println!("the notice window's rectangle, {w} x {h} at DPI {}, is saved as {}", fit.dpi, path.display());
                l.quit();
            }

            /// N1 (b) wiring: a click on a notice with the entry while a nested loop of ours runs (the alias prompt's
            /// modal loop) hides it, writes one line and opens nothing. The colour dialog's case is a hand check: no
            /// test opens it.
            /// Writes: the store's hand edit (the history's bad-form notice, linked), the launcher's `notice_entry` and
            /// `notice_clicks` after the click's gate, the log line. Reads: the raw state, the log, the windows of the
            /// settings class. Precondition: the prompt in front and the linked notice seen before the click; the
            /// click counted before the check. Log: read only inside `wait_log`, bounded.
            #[test]
            fn n1_a_notice_click_inside_a_prompt_opens_nothing() {
                let _one = serial();
                let _desk = Desk::new();
                let setup = setup("pr5-n1-prompt");
                let exe = setup.root.0.join("Apps").join("Tool").join("tool.exe");
                probe_copy(&exe);
                make_lnk(&setup.start_menu.join("Tool.lnk"), &exe, "", None);
                let l = setup.start_test_build();
                let _evidence = Evidence::new("n1_a_notice_click_inside_a_prompt_opens_nothing", &setup, &l);
                l.summon();
                let s = l.search("tool");
                assert!(matches!(&s.pick, Some((list, i)) if list == "row" && s.rows.get(*i).is_some_and(|r| r.name == "Tool")), "the Tool row: {:?}", s.pick);
                l.choose("添加别名…");
                let mut prompt = HWND::default();
                assert!(
                    wait_until(WAIT, || {
                        prompt = own_prompt(&l).unwrap_or_default();
                        !prompt.is_invalid() && foreground() == prompt
                    }),
                    "this launcher's alias prompt in front"
                );
                setup.write_clip_settings(BAD);
                let m = state(&l, &setup, "the history's bad-form notice, with the entry", |m| {
                    m.get("notice").is_some_and(|n| n.contains("保存的剪贴板历史快捷键")) && notice_entry(m)
                });
                let clicks = notice_clicks(&m);
                click_notice(notice_window(&l));
                let m = state(&l, &setup, "the click counted", |m| notice_clicks(m) > clicks);
                assert!(!m.contains_key("notice"), "the notice hid");
                assert!(!m.contains_key("settings_hwnd"), "no settings window opened");
                assert!(live(&l).is_empty(), "no window of the settings class");
                wait_log(&l, "the click's line", |t| t.contains("notice: clicked while a dialog is open; nothing opened"));
                assert!(own_prompt(&l).is_some(), "the prompt is still open");
                assert!(wait_until(WAIT, || own_prompt(&l).is_some_and(|p| foreground() == p)), "the prompt in front before Esc");
                press(VK_ESCAPE);
                assert!(wait_until(WAIT, || own_prompt(&l).is_none()), "the alias prompt closed");
                l.quit();
            }

            /// 04's PR 6 (pr6-sketch 12.2): 全屏免打扰, 不呼出名单, the guard over a full-screen or a listed program, the
            /// 免打扰 page and 加入不呼出名单. The fixtures are copies of the probe under their own names, each with its own
            /// log: a full-screen program (`ft-full.exe`, `ft-probe fullscreen`), a listed program (`ft-listed.exe`, an
            /// editor) and an unlisted one (`ft-other.exe`, an editor). A press the guard hands to a program is observed
            /// from both sides ([`goes_to`]): the fixture in front with its focus before the press, its log read over
            /// the press's interval only, the launcher's state queried fresh after the fixture logged the key, `shows`
            /// and `notices` unchanged. Every wait is bounded, on a line some code path writes; every read of a fixture's
            /// log is inside a bounded wait for a successful read. Each test that reads a file after the launcher ends
            /// ends it by `WM_CLOSE` and checks its exit status 0 ([`close_clean`]).
            mod quiet_page {
                use super::*;
                use ft_launcher_win::app::WM_TEST_QUIET;
                use ft_launcher_win::windows::Win32::UI::Input::KeyboardAndMouse::VK_SPACE;
                use ft_launcher_win::windows::Win32::UI::WindowsAndMessaging::WM_APP;

                /// The probe's shape message (`ft-probe fullscreen` only): 0 framed, 1 full screen in place.
                const WM_PROBE_SHAPE: u32 = WM_APP + 2;
                /// The probe's give-the-foreground message, in every mode.
                const WM_GIVE_FOREGROUND: u32 = WM_APP + 1;
                const FRAMED: usize = 0;
                const FULL: usize = 1;
                /// The tray seam: a press, a select (a click is both), the context menu, 显示输入窗.
                const TRAY_PRESS: usize = 2;
                const TRAY_SELECT: usize = 3;
                const TRAY_MENU: usize = 5;
                const TRAY_SHOW_INPUT: usize = 10;
                /// WM_TEST_QUIET's commands (app.rs, settings/mod.rs `test_quiet`): the switch, 移除, menu entry n by
                /// index, the box focused, row n selected, the page shown, the pick button clicked (the real menu); and
                /// the two fault seams.
                const Q_SWITCH: usize = 1;
                const Q_REMOVE: usize = 3;
                const Q_MENU: usize = 4;
                const Q_NAME: usize = 5;
                const Q_SELECT: usize = 6;
                const Q_PAGE: usize = 7;
                const Q_PICK: usize = 8;
                const Q_SAVE_REFUSED: usize = 0x100;
                const Q_STALE_TWICE: usize = 0x101;
                const LISTED: &str = "ft-listed.exe";
                const OTHER: &str = "ft-other.exe";
                const ACTION: &str = "加入不呼出名单";
                const NO_WINDOW: &str = "无法加入不呼出名单：呼出输入窗之前没有其他程序的窗口在前台，或那个窗口已关闭。";
                const UNSAVED: &str = "无法加入不呼出名单：设置没能保存。请稍后再试，或在设置的「免打扰」页加入。";
                const MENU_LABELS: [&str; 4] = ["显示输入窗", "剪贴板历史", "设置", "退出"];
                /// An observation interval with no event made by the test (K-413, F3).
                const INTERVAL: Duration = Duration::from_secs(2);
                /// Tries of an interval the foreground left (a disturbed interval is discarded, not judged).
                const TRIES: usize = 3;

                #[derive(Clone, Copy, PartialEq, Eq)]
                enum Kind {
                    Full,
                    Editor,
                }

                /// A copy of the probe under its own file name, logging to its own file; ended when dropped.
                struct Fixture {
                    child: ChildGuard,
                    hwnd: HWND,
                    log: PathBuf,
                    kind: Kind,
                    name: &'static str,
                }

                impl Fixture {
                    fn start(setup: &Setup, name: &'static str, kind: Kind) -> Fixture {
                        let exe = setup.root.dir("fixtures").join(name);
                        probe_copy(&exe);
                        let log = setup.root.0.join(format!("{name}.log"));
                        let title = format!("{name} {}", std::process::id());
                        let mut cmd = std::process::Command::new(&exe);
                        match kind {
                            Kind::Full => cmd.args(["fullscreen", &title]),
                            Kind::Editor => cmd.args(["editor", &title, "620", "120"]),
                        };
                        cmd.env("FT_PROBE_LOG", &log);
                        let child = ChildGuard::spawn(&mut cmd);
                        let class = if kind == Kind::Full { "FtFull" } else { "FtProbe" };
                        let mut hwnd = HWND::default();
                        assert!(
                            wait_until(WAIT, || {
                                hwnd = find(class, &title).unwrap_or_default();
                                !hwnd.is_invalid()
                            }),
                            "the {name} fixture's window"
                        );
                        let f = Fixture { child, hwnd, log, kind, name };
                        // Its first line (`probe: full` or `probe: top`) is written before its window shows any input.
                        f.wait_log(0, "the fixture's first log line", |t| t.contains("probe: "));
                        f
                    }

                    fn full(setup: &Setup) -> Fixture {
                        Fixture::start(setup, "ft-full.exe", Kind::Full)
                    }

                    fn listed(setup: &Setup) -> Fixture {
                        Fixture::start(setup, LISTED, Kind::Editor)
                    }

                    fn other(setup: &Setup) -> Fixture {
                        Fixture::start(setup, OTHER, Kind::Editor)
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

                    /// A key-down of `vk` in `text`: the full-screen window's `probe: key`, the editor box's key line.
                    fn key_in(&self, text: &str, vk: u16) -> bool {
                        match self.kind {
                            Kind::Full => text.lines().any(|l| l.ends_with(&format!("probe: key {vk}"))),
                            Kind::Editor => text.lines().any(|l| {
                                l.contains(&format!("edit WM_KEYDOWN wparam {vk:#x} ")) || l.contains(&format!("edit WM_SYSKEYDOWN wparam {vk:#x} "))
                            }),
                        }
                    }

                    /// A loss of focus or activation in `text`.
                    fn lost_focus_in(&self, text: &str) -> bool {
                        match self.kind {
                            Kind::Full => text.contains("probe: activate 0") || text.contains("probe: focus 0"),
                            Kind::Editor => text.contains("edit WM_KILLFOCUS") || text.contains("top WM_ACTIVATE wparam 0x0 "),
                        }
                    }

                    /// The fixture's own last focus line says it holds the focus (a failed read says no).
                    fn has_focus(&self) -> bool {
                        let Some(text) = self.read() else { return false };
                        match self.kind {
                            Kind::Full => text.lines().rev().find(|l| l.contains("probe: focus ")).is_some_and(|l| l.ends_with("probe: focus 1")),
                            Kind::Editor => text
                                .lines()
                                .rev()
                                .find(|l| l.contains("edit WM_SETFOCUS") || l.contains("edit WM_KILLFOCUS"))
                                .is_some_and(|l| l.contains("edit WM_SETFOCUS")),
                        }
                    }

                    /// The full-screen fixture in shape `n`, its own log line seen after a mark taken before the message.
                    fn shape(&self, n: usize) {
                        let from = self.mark();
                        assert_eq!(send_to(self.hwnd, WM_PROBE_SHAPE, n), 1, "the fixture took shape {n}");
                        self.wait_log(from, &format!("shape {n} logged"), |t| t.contains(&format!("probe: shape {n}")));
                    }

                    fn alive(&mut self) -> bool {
                        // SAFETY: a plain query.
                        matches!(self.child.0.try_wait(), Ok(None)) && unsafe { IsWindow(Some(self.hwnd)) }.as_bool()
                    }
                }

                /// `h` in front: the desk's editor clicked to the front, then asked to give `h` the foreground (the
                /// probe's `WM_APP + 1`, which it may do while in front); confirmed by the kit's foreground read.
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

                /// A file of the data folder: `None` when it is not there (an expected absence); any other read error
                /// fails the test, so a failed read is never taken for an absent file.
                fn data_file(setup: &Setup, name: &str) -> Option<Vec<u8>> {
                    match std::fs::read(setup.data.join(name)) {
                        Ok(b) => Some(b),
                        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
                        Err(e) => panic!("{name} could not be read: {e}"),
                    }
                }

                fn prefs_bytes(setup: &Setup) -> Option<Vec<u8>> {
                    data_file(setup, Group::Preferences.file())
                }

                /// `preferences.json` decoded; a file that is there and does not decode fails the test.
                fn saved_prefs(setup: &Setup) -> Option<ft_prefs_core::prefs::Prefs> {
                    let bytes = prefs_bytes(setup)?;
                    match decode(Group::Preferences, &String::from_utf8_lossy(&bytes)) {
                        Ok(Value::Preferences(p)) => Some(p),
                        other => panic!("preferences.json does not decode: {other:?}"),
                    }
                }

                /// Whether the action is in the user-data file's record (read after a clean exit). An absent file is
                /// an expected absence (nothing to save); a file that is there must decode.
                fn learned(setup: &Setup) -> bool {
                    let Some(bytes) = data_file(setup, ft_launcher_core::persist::USER_DATA_FILE) else { return false };
                    let text = String::from_utf8_lossy(&bytes).to_string();
                    assert!(ft_launcher_core::persist::decode_user_data(&text).is_ok(), "the user-data file decodes: {text}");
                    text.contains("no-summon-add")
                }

                /// The launcher ended by `WM_CLOSE` to its input window, its exit status 0: every queued save written.
                fn close_clean(mut l: Launcher) {
                    l.command(WM_CLOSE, 0);
                    assert_eq!(l.wait_exit(Duration::from_secs(15)), Some(0), "the launcher exits 0 after WM_CLOSE");
                }

                fn count(m: &BTreeMap<String, String>, key: &str) -> u64 {
                    need(m, key).parse().unwrap_or_else(|_| panic!("a count on the {key} line: {m:?}"))
                }

                /// Both rows (summon, history) in `status`.
                fn rows(m: &BTreeMap<String, String>, status: &str) -> bool {
                    ["summon", "history"].iter().all(|s| m.get(&format!("hotkey {s}")).is_some_and(|v| v.ends_with(&format!("\t{status}"))))
                }

                fn registered(m: &BTreeMap<String, String>) -> bool {
                    ["summon", "history"].iter().all(|s| m.get(&format!("hotkey {s}")).is_some_and(|v| v.contains("\tregistered ")))
                }

                fn wait_rows(l: &Launcher, setup: &Setup, status: &str) -> BTreeMap<String, String> {
                    state(l, setup, &format!("both rows {status}"), |m| rows(m, status))
                }

                fn wait_registered(l: &Launcher, setup: &Setup) -> BTreeMap<String, String> {
                    state(l, setup, "both rows registered", registered)
                }

                /// One fresh, complete state (the query answered, the file read whole).
                fn fresh(l: &Launcher, setup: &Setup) -> BTreeMap<String, String> {
                    state(l, setup, "a fresh state", |_| true)
                }

                /// A state taken once the guard is idle: two fresh states 150 ms apart with the same `guard_runs`, so no
                /// evaluation was queued at the first. The gap lets a posted evaluation run between the two queries.
                fn settled(l: &Launcher, setup: &Setup) -> BTreeMap<String, String> {
                    let mut last = fresh(l, setup);
                    let ok = wait_until(WAIT, || {
                        std::thread::sleep(Duration::from_millis(150));
                        let next = fresh(l, setup);
                        let same = count(&next, "guard_runs") == count(&last, "guard_runs");
                        last = next;
                        same
                    });
                    assert!(ok, "the guard settled: {last:?}");
                    last
                }

                /// An observation interval, begun after the shape's acknowledgement: fresh states for up to `within`,
                /// ended early once `done` holds; the foreground is read with each one. Returns the first state (taken
                /// right after the acknowledgement), one more fresh state at the end, and `disturbed` when the
                /// foreground was anything but `f` at any read.
                fn observe(
                    l: &Launcher,
                    setup: &Setup,
                    f: &Fixture,
                    within: Duration,
                    done: impl Fn(&BTreeMap<String, String>) -> bool,
                ) -> (BTreeMap<String, String>, BTreeMap<String, String>, bool) {
                    let start = Instant::now();
                    let mut disturbed = foreground() != f.hwnd;
                    let first = fresh(l, setup);
                    disturbed |= foreground() != f.hwnd;
                    let mut last = first.clone();
                    while !done(&last) && start.elapsed() < within {
                        std::thread::sleep(Duration::from_millis(25));
                        last = fresh(l, setup);
                        disturbed |= foreground() != f.hwnd;
                    }
                    let last = fresh(l, setup);
                    disturbed |= foreground() != f.hwnd;
                    (first, last, disturbed)
                }

                /// How an in-place interval ended, for rows that should go from `from` to `to` (the shape acknowledged
                /// before `first`, `base` the settled state before the shape message).
                enum InPlace {
                    /// The rows reached `to` (an already completed transition included).
                    Done,
                    /// No evaluation ran from `base` to the end, and the rows stayed `from`: the named limit.
                    NoTrigger,
                    /// Only the transition interval (from `base` to `first`) saw a run, the rows unchanged: that run may
                    /// have read the old shape, so the interval is retried.
                    Ambiguous,
                }

                fn classify(
                    base: &BTreeMap<String, String>,
                    first: &BTreeMap<String, String>,
                    last: &BTreeMap<String, String>,
                    from: impl Fn(&BTreeMap<String, String>) -> bool,
                    to: impl Fn(&BTreeMap<String, String>) -> bool,
                ) -> InPlace {
                    if to(last) {
                        return InPlace::Done;
                    }
                    assert!(from(last), "the rows are in neither state after the shape: {last:?}");
                    assert!(
                        count(last, "guard_runs") == count(first, "guard_runs"),
                        "an evaluation ran after the shape was acknowledged and left the rows unchanged: first {first:?}, last {last:?}"
                    );
                    if count(first, "guard_runs") > count(base, "guard_runs") {
                        InPlace::Ambiguous
                    } else {
                        InPlace::NoTrigger
                    }
                }

                /// A press of Ctrl+Alt+Shift+`vk` over `f` that the guard hands to `f`: `f` in front with its focus
                /// before; its key line in its log over the press's interval; then a fresh state: nothing shown, `shows`
                /// and `notices` unchanged; `f` still in front; the final tail, read whole, holds the key and no loss of
                /// focus or activation.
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

                /// Ctrl+Alt+Shift+`vk` from the window in front summons: a new `shows` and `visible 1` together, the
                /// input window in front; then Esc, and `visible 0`.
                fn summon_shows(l: &Launcher, setup: &Setup, vk: u16) {
                    let shows = count(&fresh(l, setup), "shows");
                    hotkey_with(VIRTUAL_KEY(vk));
                    state(l, setup, &format!("{} shows the input window", name_of(vk)), |m| count(m, "shows") > shows && is(m, "visible", "1") && is(m, "mode", "launcher"));
                    assert!(wait_until(WAIT, || foreground() == l.hwnd), "the input window in front before Esc; {}", desk_report());
                    press(VK_ESCAPE);
                    state(l, setup, "hidden after Esc", |m| is(m, "visible", "0"));
                    l.wait_hidden("hidden after Esc");
                }

                /// The input window shown after `shows` showings, in front, with `origin` as the window it came from
                /// (`None`: no origin, `-`), from a fresh state.
                fn shown_from(l: &Launcher, setup: &Setup, shows: u64, origin: Option<HWND>) {
                    let want = origin.map_or("-".to_string(), |h| (h.0 as isize).to_string());
                    state(l, setup, &format!("shown with origin {want}"), |m| count(m, "shows") > shows && is(m, "visible", "1") && is(m, "mode", "launcher") && is(m, "origin", &want));
                    assert!(wait_until(WAIT, || foreground() == l.hwnd), "the input window in front; {}", desk_report());
                }

                /// A second start: it hands over and exits 0.
                fn second_start(setup: &Setup) {
                    let mut second = ChildGuard::spawn(std::process::Command::new(env!("CARGO_BIN_EXE_finaltools")).arg("--data-dir").arg(&setup.data).arg("--no-packaged"));
                    assert_eq!(second.wait_for(Duration::from_secs(15)), Some(0), "the second start hands over and exits");
                }

                fn tray_ready(l: &Launcher) {
                    l.wait("the tray icon shown", |s| s.tray.as_ref().is_some_and(|t| t.shown));
                }

                /// A click on the tray icon by the seam: the press, then the select.
                fn tray_click(l: &Launcher) {
                    tray_ready(l);
                    assert_eq!(l.tray(TRAY_PRESS), 1, "the tray's press");
                    assert_eq!(l.tray(TRAY_SELECT), 1, "the tray's select");
                }

                /// The input window hidden by a tray click while it shows (the press marks it shown, the select hides).
                fn hide_by_tray(l: &Launcher, setup: &Setup) {
                    tray_click(l);
                    state(l, setup, "hidden by the tray click", |m| is(m, "visible", "0"));
                    l.wait_hidden("hidden by the tray click");
                }

                /// Types 加入不呼出名单 into the shown input window, checks the action is the selected first line, and
                /// runs it by Enter.
                fn run_action(l: &Launcher) {
                    assert!(wait_until(WAIT, || foreground() == l.hwnd), "the input window in front before typing; {}", desk_report());
                    let s = l.search(ACTION);
                    assert_eq!(s.actions.first().map(|a| a.kind.as_str()), Some("no-summon-add"), "{ACTION} first: {:?}", s.actions);
                    assert_eq!(s.pick, Some(("action".to_string(), 0)), "the action's line is selected");
                    press(VK_RETURN);
                    l.wait_hidden("the action hides the input window");
                }

                /// Waits for a notice placed after `before` notices whose text holds `text`.
                fn notice_after(l: &Launcher, setup: &Setup, before: u64, text: &str) {
                    state(l, setup, "a new notice", |m| count(m, "notices") > before);
                    l.wait(&format!("the notice {text}"), |s| s.notice.as_deref().is_some_and(|n| n.contains(text)));
                }

                /// 免打扰 shown by the page command, the focus on its first control.
                fn to_quiet(l: &Launcher, setup: &Setup) -> BTreeMap<String, String> {
                    assert_eq!(l.command(WM_TEST_QUIET, Q_PAGE), 1, "the page command reached the window");
                    state(l, setup, "免打扰 shown with the focus on 全屏免打扰", |m| is(m, "settings_page", "免打扰") && is(m, "settings_focus", "fullscreen"))
                }

                /// The focus in 程序文件名 by the seam, then `text` typed and seen there.
                fn type_into_box(l: &Launcher, setup: &Setup, text: &str) -> BTreeMap<String, String> {
                    assert_eq!(l.command(WM_TEST_QUIET, Q_NAME), 1, "the box focused");
                    state(l, setup, "the focus in the box", |m| is(m, "settings_focus", "name"));
                    type_text(text);
                    state(l, setup, &format!("{text} in the box"), |m| is(m, "settings_quiet_edit", text))
                }

                /// K-412: over a full-screen program both hotkeys are handed to it; nothing shows, it keeps the
                /// foreground and its focus. K-412's third press (a command hotkey) waits for PR 8.
                #[test]
                fn k412_full_screen_hands_summon_and_history_to_the_program() {
                    let _one = serial();
                    let desk = Desk::new();
                    let setup = setup("pr6-k412");
                    let l = setup.start_test_build();
                    let _evidence = Evidence::new("k412_full_screen_hands_summon_and_history_to_the_program", &setup, &l);
                    let full = Fixture::full(&setup);
                    front(&desk, &full);
                    wait_rows(&l, &setup, "yielded");
                    goes_to(&l, &setup, &full, F9);
                    goes_to(&l, &setup, &full, F11);
                    println!("K-412: the third press, a command hotkey, waits for PR 8");
                    close_clean(l);
                }

                /// K-413 in place: the fixture, full screen in front with both rows yielded and the guard idle, leaves
                /// full screen with no switch. Covered when the rows are registered within the interval (an already
                /// completed transition included); then F9 summons. L3 when no evaluation ran after the shape and the
                /// rows stay yielded (logged; F9 goes to the fixture). A run after the first state taken past the shape's
                /// acknowledgement that left the rows yielded, or rows in any other state, fails ([`classify`]). An
                /// interval the foreground left, or one where only the transition saw a run, is tried again.
                #[test]
                fn k413_leaving_full_screen_in_place_with_no_trigger_is_a_named_limit() {
                    let _one = serial();
                    let desk = Desk::new();
                    let setup = setup("pr6-k413-place");
                    let l = setup.start_test_build();
                    let _evidence = Evidence::new("k413_leaving_full_screen_in_place_with_no_trigger_is_a_named_limit", &setup, &l);
                    let full = Fixture::full(&setup);
                    for attempt in 1..=TRIES {
                        full.shape(FULL);
                        front(&desk, &full);
                        wait_rows(&l, &setup, "yielded");
                        let base = settled(&l, &setup);
                        assert!(rows(&base, "yielded") && foreground() == full.hwnd, "the baseline: both rows yielded over the fixture: {base:?}");
                        full.shape(FRAMED);
                        let (first, last, disturbed) = observe(&l, &setup, &full, INTERVAL, registered);
                        if disturbed {
                            println!("K-413 in place, try {attempt}: the foreground left the fixture during the interval; discarded");
                            continue;
                        }
                        match classify(&base, &first, &last, |m| rows(m, "yielded"), registered) {
                            InPlace::Done => {
                                println!("K-413 in place: covered, the rows registered after the shape (runs {} to {})", need(&base, "guard_runs"), need(&last, "guard_runs"));
                                summon_shows(&l, &setup, F9);
                            }
                            InPlace::NoTrigger => {
                                println!("PR6-LIMIT L3: no evaluation ran after the shape; the rows stay yielded until the next event");
                                goes_to(&l, &setup, &full, F9);
                            }
                            InPlace::Ambiguous => {
                                println!("K-413 in place, try {attempt}: only the transition saw a run and the rows stayed yielded; ambiguous, retried");
                                continue;
                            }
                        }
                        close_clean(l);
                        return;
                    }
                    panic!("every interval of {TRIES} was disturbed by a foreground change or ambiguous; {}", desk_report());
                }

                /// K-413 by a switch: away from full screen to an unlisted program, F9 at once has one of three outcomes
                /// (recorded); once the rows are registered a second F9 must summon.
                #[test]
                fn k413_a_switch_away_from_full_screen_summons_again() {
                    let _one = serial();
                    let desk = Desk::new();
                    let setup = setup("pr6-k413-switch");
                    let l = setup.start_test_build();
                    let _evidence = Evidence::new("k413_a_switch_away_from_full_screen_summons_again", &setup, &l);
                    let other = Fixture::other(&setup);
                    let full = Fixture::full(&setup);
                    front(&desk, &full);
                    wait_rows(&l, &setup, "yielded");
                    let shows = count(&fresh(&l, &setup), "shows");
                    let from = other.mark();
                    click_client(other.hwnd, 200, 100, false);
                    assert!(wait_until(WAIT, || foreground() == other.hwnd), "the switch to {OTHER}; {}", desk_report());
                    hotkey();
                    let mut outcome = "";
                    wait_until(INTERVAL, || {
                        if count(&fresh(&l, &setup), "shows") > shows {
                            outcome = "delivered";
                        } else if other.read().and_then(|t| t.get(from..).map(|t| other.key_in(t, F9))).unwrap_or(false) {
                            outcome = "lost to the program (L1)";
                        }
                        !outcome.is_empty()
                    });
                    println!("PR6 K-413: the first press after the switch: {}", if outcome.is_empty() { "consumed with no key line (N1, L1)" } else { outcome });
                    if outcome == "delivered" {
                        state(&l, &setup, "the first press's window shown", |m| is(m, "visible", "1") && is(m, "mode", "launcher"));
                        assert!(wait_until(WAIT, || foreground() == l.hwnd), "the input window in front before Esc; {}", desk_report());
                        press(VK_ESCAPE);
                        state(&l, &setup, "hidden after Esc", |m| is(m, "visible", "0"));
                    }
                    assert!(is(&fresh(&l, &setup), "visible", "0"), "nothing shown before the second press");
                    if foreground() != other.hwnd {
                        click_client(other.hwnd, 200, 100, false);
                        assert!(wait_until(WAIT, || foreground() == other.hwnd), "{OTHER} back in front; {}", desk_report());
                    }
                    wait_registered(&l, &setup);
                    summon_shows(&l, &setup, F9);
                    close_clean(l);
                }

                /// K-414: 全屏免打扰 turned off by a hand edit while a full-screen program is in front: the rows are
                /// registered while it stays in front, and F9 shows the launcher over it; the fixture lives on.
                #[test]
                fn k414_with_do_not_disturb_off_the_summon_shows_over_full_screen() {
                    let _one = serial();
                    let desk = Desk::new();
                    let setup = setup("pr6-k414");
                    let l = setup.start_test_build();
                    let _evidence = Evidence::new("k414_with_do_not_disturb_off_the_summon_shows_over_full_screen", &setup, &l);
                    let mut full = Fixture::full(&setup);
                    front(&desk, &full);
                    wait_rows(&l, &setup, "yielded");
                    prefs_file(&setup, r#"{"fullscreen_dnd":false}"#);
                    state(&l, &setup, "do-not-disturb off and both rows registered", |m| is(m, "quiet_dnd", "0") && registered(m));
                    assert_eq!(foreground(), full.hwnd, "the fixture still full screen in front; {}", desk_report());
                    summon_shows(&l, &setup, F9);
                    assert!(full.alive(), "the fixture's process and window live on");
                    close_clean(l);
                }

                /// K-415: the action over a program lists it, hands the focus back, and is learned; the program then
                /// blocks both hotkeys, and an unlisted one does not.
                #[test]
                fn k415_the_named_action_lists_the_program_in_front() {
                    let _one = serial();
                    let desk = Desk::new();
                    let setup = setup("pr6-k415");
                    let l = setup.start_test_build();
                    let evidence = Evidence::new("k415_the_named_action_lists_the_program_in_front", &setup, &l);
                    let listed = Fixture::listed(&setup);
                    front(&desk, &listed);
                    let m = wait_registered(&l, &setup);
                    let (notices, shows) = (count(&m, "notices"), count(&m, "shows"));
                    hotkey();
                    shown_from(&l, &setup, shows, Some(listed.hwnd));
                    run_action(&l);
                    assert!(wait_until(WAIT, || foreground() == listed.hwnd), "the focus back on {LISTED}; {}", desk_report());
                    notice_after(&l, &setup, notices, &format!("已把 {LISTED} 加入不呼出名单。"));
                    state(&l, &setup, "one name listed", |m| is(m, "quiet_list", "1"));
                    wait_rows(&l, &setup, "yielded");
                    goes_to(&l, &setup, &listed, F9);
                    goes_to(&l, &setup, &listed, F11);
                    desk.focus_editor();
                    wait_registered(&l, &setup);
                    summon_shows(&l, &setup, F9);
                    close_clean(l);
                    drop(evidence);
                    assert!(learned(&setup), "the action is learned (positive control)");
                    let names: Vec<String> = saved_prefs(&setup).expect("preferences.json written").no_summon.iter().map(|n| n.as_str().to_string()).collect();
                    assert_eq!(names, [LISTED], "preferences.json holds the name");
                }

                /// K-415: summoned by a second start over a program already listed (the hotkey is blocked there), the
                /// action says so and changes nothing.
                #[test]
                fn k415_the_named_action_says_already_listed() {
                    let _one = serial();
                    let desk = Desk::new();
                    let setup = setup("pr6-k415-listed");
                    prefs_file(&setup, &format!(r#"{{"no_summon":["{LISTED}"]}}"#));
                    let l = setup.start_test_build();
                    let _evidence = Evidence::new("k415_the_named_action_says_already_listed", &setup, &l);
                    let listed = Fixture::listed(&setup);
                    front(&desk, &listed);
                    let m = wait_rows(&l, &setup, "yielded");
                    let (notices, shows) = (count(&m, "notices"), count(&m, "shows"));
                    second_start(&setup);
                    shown_from(&l, &setup, shows, Some(listed.hwnd));
                    run_action(&l);
                    notice_after(&l, &setup, notices, &format!("{LISTED} 已在不呼出名单中。"));
                    state(&l, &setup, "the list unchanged", |m| is(m, "quiet_list", "1"));
                    close_clean(l);
                }

                /// K-415 with no origin: needs a desk where no window is in front, which this desk does not give (the
                /// operator's windows stay); the unit test `the_named_action_with_no_origin_is_no_window` feeds the same
                /// `None` at the action boundary. Fails its precondition rather than passing when the new showing's
                /// origin is not `-`.
                #[test]
                #[ignore = "needs a desk with no window in front; the unit test the_named_action_with_no_origin_is_no_window holds the case"]
                fn k415_the_named_action_with_no_origin() {
                    let _one = serial();
                    let setup = setup("pr6-k415-none");
                    let l = setup.start_test_build();
                    let evidence = Evidence::new("k415_the_named_action_with_no_origin", &setup, &l);
                    let m = fresh(&l, &setup);
                    let (notices, shows) = (count(&m, "notices"), count(&m, "shows"));
                    second_start(&setup);
                    shown_from(&l, &setup, shows, None);
                    run_action(&l);
                    notice_after(&l, &setup, notices, NO_WINDOW);
                    close_clean(l);
                    drop(evidence);
                    assert!(!learned(&setup), "not learned");
                }

                /// K-415 over our own settings window: the origin is that window; the action refuses with the
                /// no-window notice, gives the focus back to it, writes nothing and is not learned.
                #[test]
                fn k415_the_named_action_over_our_settings_window() {
                    let _one = serial();
                    let _desk = Desk::new();
                    let setup = setup("pr6-k415-ours");
                    let l = setup.start_test_build();
                    let evidence = Evidence::new("k415_the_named_action_over_our_settings_window", &setup, &l);
                    let settings = open_settings(&l, &setup);
                    let m = fresh(&l, &setup);
                    let (notices, shows) = (count(&m, "notices"), count(&m, "shows"));
                    let bytes = prefs_bytes(&setup);
                    assert_eq!(foreground(), settings, "the settings window in front before the summon");
                    hotkey();
                    shown_from(&l, &setup, shows, Some(settings));
                    run_action(&l);
                    notice_after(&l, &setup, notices, NO_WINDOW);
                    assert!(wait_until(WAIT, || foreground() == settings), "the focus back on the settings window; {}", desk_report());
                    state(&l, &setup, "nothing listed", |m| is(m, "quiet_list", "0"));
                    assert_eq!(prefs_bytes(&setup), bytes, "preferences.json unchanged");
                    close_clean(l);
                    drop(evidence);
                    assert!(!learned(&setup), "not learned");
                }

                /// K-415 with the origin closed after the summon: the no-window notice; nothing written; not learned.
                #[test]
                fn k415_the_named_action_with_a_closed_origin() {
                    let _one = serial();
                    let desk = Desk::new();
                    let setup = setup("pr6-k415-closed");
                    let l = setup.start_test_build();
                    let evidence = Evidence::new("k415_the_named_action_with_a_closed_origin", &setup, &l);
                    let mut listed = Fixture::listed(&setup);
                    front(&desk, &listed);
                    let m = wait_registered(&l, &setup);
                    let (notices, shows) = (count(&m, "notices"), count(&m, "shows"));
                    let bytes = prefs_bytes(&setup);
                    hotkey();
                    shown_from(&l, &setup, shows, Some(listed.hwnd));
                    let s = l.search(ACTION);
                    assert_eq!(s.actions.first().map(|a| a.kind.as_str()), Some("no-summon-add"), "{:?}", s.actions);
                    close(listed.hwnd);
                    assert!(wait_until(WAIT, || !listed.alive()), "{LISTED} closed");
                    assert!(wait_until(WAIT, || foreground() == l.hwnd), "the input window still in front; {}", desk_report());
                    press(VK_RETURN);
                    l.wait_hidden("the action hides the input window");
                    notice_after(&l, &setup, notices, NO_WINDOW);
                    state(&l, &setup, "nothing listed", |m| is(m, "quiet_list", "0"));
                    assert_eq!(prefs_bytes(&setup), bytes, "preferences.json unchanged");
                    close_clean(l);
                    drop(evidence);
                    assert!(!learned(&setup), "not learned");
                }

                /// K-415 when the save fails: the hub's save refused (0x100), then two `Stale` answers (0x101); each
                /// time the unsaved notice, nothing listed, the file unchanged, and not learned.
                #[test]
                fn k415_the_named_action_when_the_save_fails() {
                    let _one = serial();
                    let desk = Desk::new();
                    let setup = setup("pr6-k415-unsaved");
                    let l = setup.start_test_build();
                    let evidence = Evidence::new("k415_the_named_action_when_the_save_fails", &setup, &l);
                    let listed = Fixture::listed(&setup);
                    let bytes = prefs_bytes(&setup);
                    for fault in [Q_SAVE_REFUSED, Q_STALE_TWICE] {
                        front(&desk, &listed);
                        let m = wait_registered(&l, &setup);
                        let (notices, shows) = (count(&m, "notices"), count(&m, "shows"));
                        assert_eq!(l.command(WM_TEST_QUIET, fault), 1, "the fault seam {fault:#x} armed");
                        hotkey();
                        shown_from(&l, &setup, shows, Some(listed.hwnd));
                        run_action(&l);
                        notice_after(&l, &setup, notices, UNSAVED);
                        state(&l, &setup, "nothing listed", |m| is(m, "quiet_list", "0"));
                        assert_eq!(prefs_bytes(&setup), bytes, "preferences.json unchanged after {fault:#x}");
                    }
                    close_clean(l);
                    drop(evidence);
                    assert!(!learned(&setup), "not learned");
                    assert_eq!(prefs_bytes(&setup), bytes, "preferences.json unchanged after the exit");
                }

                /// K-416: the tray click summons over a listed program (REQ-423). The `Ctrl+Alt+X` half waits for PR 8.
                #[test]
                fn k416_the_tray_summons_over_a_listed_program() {
                    let _one = serial();
                    let desk = Desk::new();
                    let setup = setup("pr6-k416");
                    prefs_file(&setup, &format!(r#"{{"no_summon":["{LISTED}"]}}"#));
                    let l = setup.start_test_build();
                    let _evidence = Evidence::new("k416_the_tray_summons_over_a_listed_program", &setup, &l);
                    let listed = Fixture::listed(&setup);
                    front(&desk, &listed);
                    let shows = count(&wait_rows(&l, &setup, "yielded"), "shows");
                    assert_eq!(foreground(), listed.hwnd, "the listed program in front before the click");
                    tray_click(&l);
                    state(&l, &setup, "the tray summons over the listed program", |m| count(m, "shows") > shows && is(m, "visible", "1") && is(m, "mode", "launcher"));
                    println!("K-416: the Ctrl+Alt+X half waits for PR 8");
                    close_clean(l);
                }

                /// K-417: 移除 on the page takes the name off; over the program the rows are registered again and F9
                /// summons; after a restart on the same folder the list is empty and the file holds no name (B10).
                #[test]
                fn k417_removing_the_program_summons_again() {
                    let _one = serial();
                    let desk = Desk::new();
                    let setup = setup("pr6-k417");
                    prefs_file(&setup, &format!(r#"{{"no_summon":["{LISTED}"]}}"#));
                    let l = setup.start_test_build();
                    let evidence = Evidence::new("k417_removing_the_program_summons_again", &setup, &l);
                    let listed = Fixture::listed(&setup);
                    front(&desk, &listed);
                    wait_rows(&l, &setup, "yielded");
                    tray_ready(&l);
                    assert_eq!(l.tray(TRAY_SETTINGS), 1, "the tray's 设置");
                    state(&l, &setup, "the settings window open", |m| m.contains_key("settings_hwnd"));
                    assert_eq!(l.command(WM_TEST_QUIET, Q_PAGE), 1, "the page command");
                    state(&l, &setup, "免打扰 shown", |m| is(m, "settings_page", "免打扰"));
                    assert_eq!(l.command(WM_TEST_QUIET, Q_SELECT), 1, "row 0 selected");
                    state(&l, &setup, "the name selected, 移除 enabled", |m| is(m, "settings_quiet_selected", LISTED) && is(m, "settings_quiet_remove", "1"));
                    assert_eq!(l.command(WM_TEST_QUIET, Q_REMOVE), 1, "移除");
                    state(&l, &setup, "the name removed", |m| is(m, "quiet_list", "0") && is(m, "settings_quiet_line", &format!("已移除 {LISTED}。")));
                    front(&desk, &listed);
                    wait_registered(&l, &setup);
                    summon_shows(&l, &setup, F9);
                    close_clean(l);
                    drop(evidence);
                    let saved = saved_prefs(&setup).expect("preferences.json written");
                    assert_eq!(saved.no_summon.iter().count(), 0, "preferences.json holds no name");
                    let l = setup.start_as_written();
                    let _evidence = Evidence::new("k417_removing_the_program_summons_again (restart)", &setup, &l);
                    state(&l, &setup, "the restart loads an empty list", |m| is(m, "quiet_list", "0"));
                    close_clean(l);
                }

                /// The page adds once by Enter in the box, by Tab to 加入 and Space, by Tab to 加入 and Enter, and by
                /// the menu's entry; an empty box at 加入 says so and adds nothing.
                #[test]
                fn the_page_adds_by_enter_by_tab_and_by_the_menu() {
                    let _one = serial();
                    let _desk = Desk::new();
                    let setup = setup("pr6-page-adds");
                    let l = setup.start_test_build();
                    let _evidence = Evidence::new("the_page_adds_by_enter_by_tab_and_by_the_menu", &setup, &l);
                    let _listed = Fixture::listed(&setup);
                    open_settings(&l, &setup);
                    let c0 = count(&to_quiet(&l, &setup), "quiet_commits");
                    let added = |name: &str, n: u64| {
                        let m = state(&l, &setup, &format!("{name} added"), |m| {
                            is(m, "settings_quiet_line", &format!("已加入 {name}。")) && is(m, "quiet_list", &n.to_string())
                        });
                        assert_eq!(count(&m, "quiet_commits"), c0 + n, "one commit for {name}");
                        assert_eq!(need(&m, "settings_quiet_edit"), "", "the box emptied after {name}");
                    };
                    type_into_box(&l, &setup, "a.exe");
                    press(VK_RETURN);
                    added("a.exe", 1);
                    for (name, key, n) in [("b.exe", VK_SPACE, 2), ("c.exe", VK_RETURN, 3)] {
                        type_into_box(&l, &setup, name);
                        press(VK_TAB);
                        state(&l, &setup, "the focus on 加入", |m| is(m, "settings_focus", "add"));
                        press(key);
                        added(name, n);
                    }
                    let m = state(&l, &setup, &format!("the menu offers {LISTED}"), |m| {
                        m.get("settings_quiet_menu").is_some_and(|v| v.split('\t').any(|n| n.eq_ignore_ascii_case(LISTED)))
                    });
                    let i = need(&m, "settings_quiet_menu").split('\t').position(|n| n.eq_ignore_ascii_case(LISTED)).unwrap();
                    assert_eq!(l.command(WM_TEST_QUIET, Q_MENU | (i << 16)), 1, "the menu's entry chosen");
                    added(LISTED, 4);
                    assert_eq!(l.command(WM_TEST_QUIET, Q_NAME), 1);
                    state(&l, &setup, "the empty box focused", |m| is(m, "settings_focus", "name") && is(m, "settings_quiet_edit", ""));
                    press(VK_TAB);
                    state(&l, &setup, "the focus on 加入", |m| is(m, "settings_focus", "add"));
                    press(VK_SPACE);
                    let m = state(&l, &setup, "the empty-box line", |m| is(m, "settings_quiet_line", "请输入程序文件名。"));
                    assert_eq!(count(&m, "quiet_commits"), c0 + 4, "nothing sent for an empty box");
                    assert_eq!(need(&m, "quiet_list"), "4");
                    close_clean(l);
                }

                /// G1 of the review: the real pick menu, opened by its button, is measured and drawn by the settings
                /// window through the menus' own helpers, with each program's name; Esc closes it and adds nothing.
                #[test]
                fn the_pick_menu_is_drawn_with_the_program_names() {
                    let _one = serial();
                    let desk = Desk::new();
                    let setup = setup("pr6-pick-menu");
                    let l = setup.start_test_build();
                    let _evidence = Evidence::new("the_pick_menu_is_drawn_with_the_program_names", &setup, &l);
                    let _listed = Fixture::listed(&setup);
                    let _other = Fixture::other(&setup);
                    // Opened by the tray's 设置, so no hotkey is sent before its ownership is known.
                    tray_ready(&l);
                    assert_eq!(l.tray(TRAY_SETTINGS), 1, "the tray's 设置");
                    let m = state(&l, &setup, "the settings window open", |m| m.contains_key("settings_hwnd"));
                    let settings = HWND(need(&m, "settings_hwnd").parse::<usize>().expect("a handle") as *mut _);
                    give(&desk, settings);
                    let m = to_quiet(&l, &setup);
                    let (commits, measured) = (count(&m, "quiet_commits"), count(&m, "settings_menu_measured"));
                    state(&l, &setup, "the menu offers both fixtures", |m| {
                        m.get("settings_quiet_menu").is_some_and(|v| [LISTED, OTHER].iter().all(|f| v.split('\t').any(|n| n.eq_ignore_ascii_case(f))))
                    });
                    assert_eq!(l.command(WM_TEST_QUIET, Q_PICK), 1, "the pick button's click posted");
                    let m = state(&l, &setup, "both names drawn by the settings window", |m| {
                        m.get("settings_menu_drawn").is_some_and(|v| [LISTED, OTHER].iter().all(|f| v.split('\t').any(|n| n.eq_ignore_ascii_case(f))))
                    });
                    assert!(count(&m, "settings_menu_measured") >= measured + 2, "each entry measured by the settings window: {m:?}");
                    let menus = || windows_of_process("#32768", l.pid()).into_iter().filter(|h| is_shown(*h)).count();
                    assert!(wait_until(WAIT, || menus() > 0), "the menu is shown");
                    assert!(wait_until(WAIT, || foreground() == settings), "the settings window in front with its menu; {}", desk_report());
                    press(VK_ESCAPE);
                    assert!(wait_until(WAIT, || menus() == 0), "Esc closed the menu");
                    let m = fresh(&l, &setup);
                    assert_eq!(count(&m, "quiet_commits"), commits, "nothing added");
                    assert_eq!(need(&m, "quiet_list"), "0");
                    close_clean(l);
                }

                /// Q11 (a): text left in the box is never added: Tab away, a click on the list, Alt, the window
                /// deactivated and back keep it; Esc, a page change, a close and 退出 discard it. No commit, no line, the
                /// list and the file unchanged.
                #[test]
                fn the_page_adds_nothing_when_the_edit_is_left() {
                    let _one = serial();
                    let desk = Desk::new();
                    let setup = setup("pr6-page-left");
                    let mut l = setup.start_test_build();
                    let evidence = Evidence::new("the_page_adds_nothing_when_the_edit_is_left", &setup, &l);
                    let settings = open_settings(&l, &setup);
                    let commits = count(&to_quiet(&l, &setup), "quiet_commits");
                    let bytes = prefs_bytes(&setup);
                    let nothing = |m: &BTreeMap<String, String>, route: &str| {
                        assert_eq!(count(m, "quiet_commits"), commits, "{route}: nothing sent");
                        assert_eq!(need(m, "quiet_list"), "0", "{route}: the list unchanged");
                        assert_eq!(m.get("settings_quiet_line").map_or("", String::as_str), "", "{route}: no line");
                    };
                    let kept = |route: &str, text: &str| {
                        let m = state(&l, &setup, &format!("{route}: the text kept"), |m| is(m, "settings_quiet_edit", text));
                        nothing(&m, route);
                    };
                    // Tab away.
                    type_into_box(&l, &setup, "tab.exe");
                    press(VK_TAB);
                    state(&l, &setup, "the focus on 加入", |m| is(m, "settings_focus", "add"));
                    kept("Tab", "tab.exe");
                    // A click on another control (the list).
                    assert_eq!(l.command(WM_TEST_QUIET, Q_NAME), 1);
                    state(&l, &setup, "the focus in the box", |m| is(m, "settings_focus", "name"));
                    click_client(control(settings, 184), 20, 10, false);
                    state(&l, &setup, "the focus on the list", |m| is(m, "settings_focus", "list"));
                    kept("a click on the list", "tab.exe");
                    // Alt pressed and released alone (the page's labels have no access keys).
                    assert_eq!(l.command(WM_TEST_QUIET, Q_NAME), 1);
                    state(&l, &setup, "the focus in the box", |m| is(m, "settings_focus", "name"));
                    press(VK_MENU);
                    kept("Alt", "tab.exe");
                    // The window deactivated, then back.
                    desk.focus_editor();
                    kept("deactivated", "tab.exe");
                    give(&desk, settings);
                    kept("active again", "tab.exe");
                    // Esc in the box.
                    assert_eq!(l.command(WM_TEST_QUIET, Q_NAME), 1);
                    state(&l, &setup, "the focus in the box", |m| is(m, "settings_focus", "name"));
                    press(VK_ESCAPE);
                    kept("Esc", "");
                    assert!(is_shown(settings), "Esc in the box left the window open");
                    // A page change and back.
                    type_into_box(&l, &setup, "page.exe");
                    assert_eq!(l.command(WM_TEST_SETTINGS, PAGE_HOTKEYS), 1);
                    state(&l, &setup, "快捷键 shown", |m| is(m, "settings_page", "快捷键"));
                    to_quiet(&l, &setup);
                    kept("a page change", "");
                    // A close, then the window opened again.
                    type_into_box(&l, &setup, "close.exe");
                    assert_eq!(l.command(WM_TEST_SETTINGS, CLOSE), 1);
                    assert!(wait_until(WAIT, || live(&l).into_iter().all(|h| !is_shown(h))), "the settings window closed");
                    nothing(&state(&l, &setup, "closed", |m| !m.contains_key("settings_hwnd")), "a close");
                    open_settings(&l, &setup);
                    to_quiet(&l, &setup);
                    kept("a close and a reopen", "");
                    // 退出, then a fresh start on the same folder.
                    type_into_box(&l, &setup, "quit.exe");
                    tray_ready(&l);
                    assert_eq!(l.tray(TRAY_QUIT), 1, "the tray's 退出");
                    assert_eq!(l.wait_exit(Duration::from_secs(15)), Some(0), "exits 0");
                    drop(evidence);
                    assert_eq!(prefs_bytes(&setup), bytes, "preferences.json unchanged after 退出");
                    let l = setup.start_as_written();
                    let _evidence = Evidence::new("the_page_adds_nothing_when_the_edit_is_left (restart)", &setup, &l);
                    state(&l, &setup, "nothing listed after the restart", |m| is(m, "quiet_list", "0") && is(m, "quiet_commits", "0"));
                    close_clean(l);
                }

                /// The page's switch turns 全屏免打扰 off and on, and the focus stays on it.
                #[test]
                fn the_page_switch_turns_do_not_disturb_off_and_on() {
                    let _one = serial();
                    let _desk = Desk::new();
                    let setup = setup("pr6-page-switch");
                    let l = setup.start_test_build();
                    let _evidence = Evidence::new("the_page_switch_turns_do_not_disturb_off_and_on", &setup, &l);
                    open_settings(&l, &setup);
                    let m = to_quiet(&l, &setup);
                    assert_eq!(need(&m, "quiet_dnd"), "1", "on by default");
                    assert_eq!(l.command(WM_TEST_QUIET, Q_SWITCH), 1);
                    state(&l, &setup, "off", |m| is(m, "quiet_dnd", "0") && is(m, "settings_focus", "fullscreen"));
                    assert_eq!(l.command(WM_TEST_QUIET, Q_SWITCH), 1);
                    state(&l, &setup, "on again", |m| is(m, "quiet_dnd", "1") && is(m, "settings_focus", "fullscreen"));
                    close_clean(l);
                }

                /// N3: with a full-screen program behind, the settings window and then the input window in front keep
                /// both rows registered.
                #[test]
                fn a_window_of_ours_never_yields() {
                    let _one = serial();
                    let desk = Desk::new();
                    let setup = setup("pr6-ours");
                    let l = setup.start_test_build();
                    let _evidence = Evidence::new("a_window_of_ours_never_yields", &setup, &l);
                    let settings = open_settings(&l, &setup);
                    let full = Fixture::full(&setup);
                    front(&desk, &full);
                    wait_rows(&l, &setup, "yielded");
                    give(&desk, settings);
                    let shows = count(&wait_registered(&l, &setup), "shows");
                    hotkey();
                    let m = state(&l, &setup, "the input window shown", |m| count(m, "shows") > shows && is(m, "visible", "1") && is(m, "mode", "launcher"));
                    assert!(registered(&m), "both rows registered with the input window shown: {m:?}");
                    assert!(wait_until(WAIT, || foreground() == l.hwnd), "the input window in front before Esc; {}", desk_report());
                    assert!(registered(&fresh(&l, &setup)), "both rows registered with the input window in front");
                    press(VK_ESCAPE);
                    state(&l, &setup, "hidden after Esc", |m| is(m, "visible", "0"));
                    assert!(wait_until(WAIT, || foreground() == settings), "the settings window back in front");
                    assert!(registered(&settled(&l, &setup)), "registered with the settings window in front");
                    close_clean(l);
                }

                /// REQ-423, SAFE-401: over a full-screen program, a second start, the tray click and the tray menu's
                /// 显示输入窗 each summon; the menu's labels are reported; the shown window works as without the guard.
                #[test]
                fn the_exempt_paths_work_over_full_screen() {
                    let _one = serial();
                    let desk = Desk::new();
                    let setup = setup("pr6-exempt");
                    let l = setup.start_test_build();
                    let _evidence = Evidence::new("the_exempt_paths_work_over_full_screen", &setup, &l);
                    let full = Fixture::full(&setup);
                    let reset = || {
                        full.shape(FULL);
                        front(&desk, &full);
                        count(&wait_rows(&l, &setup, "yielded"), "shows")
                    };
                    let shows = reset();
                    second_start(&setup);
                    shown_from(&l, &setup, shows, Some(full.hwnd));
                    l.search("abc");
                    press(VK_ESCAPE);
                    l.wait("the text cleared", |s| s.text.is_empty());
                    l.search("shezhi");
                    press(VK_RETURN);
                    assert!(wait_until(WAIT, || live(&l).into_iter().any(is_shown)), "设置 opened the settings window");
                    assert_eq!(l.command(WM_TEST_SETTINGS, CLOSE), 1);
                    assert!(wait_until(WAIT, || live(&l).into_iter().all(|h| !is_shown(h))), "the settings window closed");
                    state(&l, &setup, "the input window hidden", |m| is(m, "visible", "0"));
                    let shows = reset();
                    tray_click(&l);
                    state(&l, &setup, "the tray click summons", |m| count(m, "shows") > shows && is(m, "visible", "1") && is(m, "mode", "launcher"));
                    hide_by_tray(&l, &setup);
                    let shows = reset();
                    tray_ready(&l);
                    assert_eq!(l.tray(TRAY_MENU), 1, "the tray's menu");
                    let s = l.wait("the menu's labels", |s| s.tray_menu.is_some());
                    assert_eq!(s.tray_menu.unwrap(), MENU_LABELS, "the tray menu's labels");
                    assert_eq!(l.tray(TRAY_SHOW_INPUT), 1, "显示输入窗");
                    state(&l, &setup, "显示输入窗 summons", |m| count(m, "shows") > shows && is(m, "visible", "1") && is(m, "mode", "launcher"));
                    hide_by_tray(&l, &setup);
                    close_clean(l);
                }

                /// SAFE-401: with the tray hidden and the summon taken by another program, a second start shows the
                /// input window and 设置 opens the settings window.
                #[test]
                fn settings_reachable_with_the_tray_hidden_and_summon_unavailable() {
                    let _one = serial();
                    let _desk = Desk::new();
                    let setup = setup("pr6-reachable");
                    prefs_file(&setup, r#"{"tray":false}"#);
                    let rival = Rival::take(F9);
                    assert!(rival.granted(), "this test holds F9");
                    let l = setup.start_test_build();
                    let _evidence = Evidence::new("settings_reachable_with_the_tray_hidden_and_summon_unavailable", &setup, &l);
                    let m = state(&l, &setup, "the summon taken", |m| m.get("hotkey summon").is_some_and(|v| v.ends_with("\ttaken")));
                    l.wait("the tray icon not shown", |s| s.tray.as_ref().is_some_and(|t| !t.shown));
                    second_start(&setup);
                    state(&l, &setup, "shown by the second start", |s| count(s, "shows") > count(&m, "shows") && is(s, "visible", "1") && is(s, "mode", "launcher"));
                    assert!(wait_until(WAIT, || foreground() == l.hwnd), "the input window in front; {}", desk_report());
                    l.search("shezhi");
                    press(VK_RETURN);
                    state(&l, &setup, "the settings window open", |m| m.contains_key("settings_hwnd") && m.contains_key("settings_page"));
                    assert!(live(&l).into_iter().any(is_shown), "the settings window shown");
                    assert_eq!(rival.release(), Ok(()));
                    close_clean(l);
                }

                /// L2: a combination taken by another program while yielded is Lost at the next foreground that wants
                /// it, with its notice; once released, the full-screen fixture is seen in front (history yielded, the
                /// summon still Lost) before the switch back, which registers it again.
                #[test]
                fn a_combination_taken_while_yielded_is_lost_then_returns() {
                    let _one = serial();
                    let desk = Desk::new();
                    let setup = setup("pr6-lost");
                    let l = setup.start_test_build();
                    let _evidence = Evidence::new("a_combination_taken_while_yielded_is_lost_then_returns", &setup, &l);
                    let full = Fixture::full(&setup);
                    front(&desk, &full);
                    wait_rows(&l, &setup, "yielded");
                    let rival = Rival::take(F9);
                    assert!(rival.granted(), "F9 was released while yielded, so this test can take it");
                    desk.focus_editor();
                    state(&l, &setup, "the summon lost", |m| m.get("hotkey summon").is_some_and(|v| v.ends_with("\tlost")));
                    l.wait("the lost notice", |s| s.notice.as_deref().is_some_and(|n| n.contains(&format!("{} 暂时无法重新启用。", name_of(F9)))));
                    assert_eq!(rival.release(), Ok(()), "the rival's release");
                    front(&desk, &full);
                    state(&l, &setup, "over the fixture: history yielded, the summon still lost", |m| {
                        m.get("hotkey history").is_some_and(|v| v.ends_with("\tyielded")) && m.get("hotkey summon").is_some_and(|v| v.ends_with("\tlost"))
                    });
                    desk.focus_editor();
                    wait_registered(&l, &setup);
                    summon_shows(&l, &setup, F9);
                    close_clean(l);
                }

                /// F3's desktop check, the reverse of K-413 in place: the fixture framed in front with both rows seen
                /// registered for it and the guard idle goes full screen in place. Seen when the rows are yielded within
                /// the interval (an already completed transition included). OPEN-CLAIM OC6 (logged) only when no
                /// evaluation ran after the shape; a run after the first state taken past the acknowledgement that left
                /// the rows registered, or rows in any other state, fails ([`classify`]). An interval the foreground
                /// left, or one where only the transition saw a run, is tried again.
                #[test]
                fn full_screen_in_place_is_seen() {
                    let _one = serial();
                    let desk = Desk::new();
                    let setup = setup("pr6-in-place");
                    let l = setup.start_test_build();
                    let _evidence = Evidence::new("full_screen_in_place_is_seen", &setup, &l);
                    let full = Fixture::full(&setup);
                    for attempt in 1..=TRIES {
                        // The fixture is seen by the guard first: full screen in front, both rows yielded.
                        full.shape(FULL);
                        front(&desk, &full);
                        wait_rows(&l, &setup, "yielded");
                        // Then framed and seen so: a switch away and back makes the framed fixture a fresh foreground.
                        full.shape(FRAMED);
                        desk.focus_editor();
                        front(&desk, &full);
                        wait_registered(&l, &setup);
                        let base = settled(&l, &setup);
                        assert!(registered(&base) && foreground() == full.hwnd, "the baseline: both rows registered over the framed fixture: {base:?}");
                        full.shape(FULL);
                        let (first, last, disturbed) = observe(&l, &setup, &full, INTERVAL, |m| rows(m, "yielded"));
                        if disturbed {
                            println!("F3, try {attempt}: the foreground left the fixture during the interval; discarded");
                            continue;
                        }
                        match classify(&base, &first, &last, registered, |m| rows(m, "yielded")) {
                            InPlace::Done => println!("F3: full screen in place seen, both rows yielded"),
                            InPlace::NoTrigger => println!("OPEN-CLAIM OC6: no evaluation ran after going full screen in place within {INTERVAL:?}"),
                            InPlace::Ambiguous => {
                                println!("F3, try {attempt}: only the transition saw a run and the rows stayed registered; ambiguous, retried");
                                continue;
                            }
                        }
                        close_clean(l);
                        return;
                    }
                    panic!("every interval of {TRIES} was disturbed by a foreground change or ambiguous; {}", desk_report());
                }

                /// N9: with 全屏免打扰 off and an empty list nothing is watched, so no hook is installed.
                #[test]
                fn nothing_is_hooked_when_nothing_is_watched() {
                    let _one = serial();
                    let setup = setup("pr6-no-hooks");
                    prefs_file(&setup, r#"{"fullscreen_dnd":false}"#);
                    let l = setup.start_test_build();
                    let _evidence = Evidence::new("nothing_is_hooked_when_nothing_is_watched", &setup, &l);
                    state(&l, &setup, "no hook installed", |m| is(m, "guard_hooks", "0\t0") && is(m, "quiet_dnd", "0"));
                    close_clean(l);
                }

                /// PR 8: command hotkeys (04-preferences' REQ-417 to REQ-419; K-409, K-410, K-411, K-412's third press,
                /// K-416's command half; D8, D11). Each row is written in `preferences.json` with a chord no person uses
                /// here, its target a named action the test build records instead of running (03's recorder) or a copy
                /// of the probe as a user item, whose start writes the setup's record file. A row's state is the
                /// `command` line of the state file: binding, hotkey, target key, status, and the target's state.
                mod commands {
                    use super::*;
                    use ft_launcher_win::windows::Win32::UI::Input::KeyboardAndMouse::VK_HOME;

                    const F4: u16 = 0x73;
                    const F18: u16 = 0x81;
                    const F20: u16 = 0x83;
                    const LOCK: &str = "action|lock";
                    const SLEEP: &str = "action|sleep";
                    const SHUT_DOWN: &str = "action|shut-down";
                    const NO_SUMMON: &str = "action|no-summon-add";
                    const F19: u16 = 0x82;

                    /// A hotkey as `preferences.json` writes it.
                    fn hk(ctrl: bool, alt: bool, shift: bool, vk: u16) -> String {
                        format!(r#"{{"ctrl":{ctrl},"alt":{alt},"shift":{shift},"win":false,"virtual_key":{vk}}}"#)
                    }

                    fn json_str(s: &str) -> String {
                        s.replace('\\', "\\\\").replace('"', "\\\"")
                    }

                    /// The `command_hotkeys` member with one row: `hotkey` (as [`hk`] writes it) runs `target`.
                    fn one_command(hotkey: &str, target: &str) -> String {
                        format!(r#""command_hotkeys":[{{"hotkey":{hotkey},"target":"{}"}}]"#, json_str(target))
                    }

                    /// A copy of the probe as a user item of `setup`: its path, and its key as the session keys it.
                    fn user_item(setup: &Setup, name: &str) -> (PathBuf, String) {
                        let exe = setup.root.0.join("Apps").join(name);
                        probe_copy(&exe);
                        let key = EntryKey::for_user_item(&exe.display().to_string()).as_str().to_string();
                        setup.write_user_data(&crate::user_with(&[(&exe, false)]));
                        (exe, key)
                    }

                    /// The one `command` line, split.
                    fn command(m: &BTreeMap<String, String>) -> Vec<String> {
                        need(m, "command").split('\t').map(str::to_string).collect()
                    }

                    /// The one command row's status starts with `status` and its target is `target_state`.
                    fn command_is(m: &BTreeMap<String, String>, status: &str, target_state: &str) -> bool {
                        m.get("command").is_some_and(|v| {
                            let f: Vec<&str> = v.split('\t').collect();
                            f.len() == 5 && f[3].starts_with(status) && f[4] == target_state
                        })
                    }

                    /// The probe started by a launch has written its record.
                    fn opened(setup: &Setup) -> bool {
                        wait_until(WAIT, || crate::record(setup).is_some())
                    }

                    /// How long a check that nothing opened watches the record file.
                    const NOTHING_FOR: Duration = Duration::from_secs(3);

                    /// Nothing opened: the record file stays absent for [`NOTHING_FOR`]. A probe that wrote it fails the
                    /// test, and so does a read error other than "not found", which is never taken for absence.
                    fn nothing_opened(setup: &Setup, why: &str) {
                        let start = Instant::now();
                        while start.elapsed() < NOTHING_FOR {
                            match std::fs::metadata(&setup.record) {
                                Ok(_) => panic!("{why}: the target opened: {:?}", crate::record(setup)),
                                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                                Err(e) => panic!("{why}: the record file could not be read: {e}"),
                            }
                            std::thread::sleep(Duration::from_millis(100));
                        }
                    }

                    /// Every `command` line of one complete state file, each split; the shared `raw` keeps only the last
                    /// line of a key.
                    fn command_rows(setup: &Setup) -> Option<Vec<Vec<String>>> {
                        let text = std::fs::read_to_string(setup.state_file()).ok()?;
                        if !text.lines().any(|l| l.starts_with("catalog\t")) {
                            return None;
                        }
                        Some(text.lines().filter_map(|l| l.strip_prefix("command\t")).map(|v| v.split('\t').map(str::to_string).collect()).collect())
                    }

                    /// G2 4: before any chord is sent, the command lines are exactly `want` (chord, target), in order, each
                    /// registered and its target ready; asked for within the wait, failing with the last lines seen.
                    fn rows_ready(l: &Launcher, setup: &Setup, want: &[(String, &str)]) {
                        let mut last = None;
                        let ok = wait_until(WAIT, || {
                            assert_eq!(l.command(WM_TEST_SETTINGS, QUERY), 1, "the launcher answered the query");
                            last = command_rows(setup);
                            last.as_ref().is_some_and(|rows| {
                                rows.len() == want.len()
                                    && rows.iter().zip(want).all(|(r, (chord, target))| {
                                        r.len() == 5 && r[1] == *chord && r[2] == *target && r[3].starts_with("registered ") && r[4] == "ready"
                                    })
                            })
                        });
                        assert!(ok, "the command rows {want:?} registered and ready: not reached; last {last:?}");
                    }

                    /// The live pick's own overlay, `overlay`, holds the foreground: that very window, the only overlay, and
                    /// the pick still up. Checked right before a key meant for it, so a pick ended by a deactivation never
                    /// passes as one ended by the key.
                    fn overlay_in_front(l: &Launcher, overlay: HWND, what: &str) {
                        assert_eq!(foreground(), overlay, "{what}: the live overlay in front; {}", desk_report());
                        assert_eq!(windows_of_process(ft_launcher_win::picker::CLASS, l.pid()), [overlay], "{what}: the same overlay");
                        assert_eq!(l.state().picker.as_deref(), Some("up"), "{what}: the pick is live");
                    }

                    /// C3: the command presses dropped so far, as the state says.
                    fn dropped(l: &Launcher, setup: &Setup) -> u64 {
                        count(&state(l, setup, "the presses dropped", |m| m.contains_key("presses_dropped")), "presses_dropped")
                    }

                    /// The press after `before` drops was dropped (C3), and the confirm step for `action` shows as it did:
                    /// confirm-only, 取消 selected, nothing run.
                    fn dropped_with_the_step_kept(l: &Launcher, setup: &Setup, before: u64, action: &str, what: &str) {
                        let m = state(l, setup, &format!("C3: {what} dropped"), |m| count(m, "presses_dropped") > before);
                        assert_eq!(count(&m, "presses_dropped"), before + 1, "C3: {what}: one press, one drop");
                        assert_eq!(need(&m, "confirm_only"), "1", "C3: {what}: the step stays");
                        let s = l.state();
                        assert_eq!(s.confirm, Some((action.to_string(), "cancel".to_string())), "C3: {what}: 取消 still selected");
                        assert!(s.ran.is_empty(), "C3: {what}: nothing run: {:?}", s.ran);
                    }

                    /// Tab (or Shift+Tab when `back`) until the settings window's focus is on `name`; each key seen to move
                    /// the focus before the next.
                    fn focus_to(l: &Launcher, setup: &Setup, name: &str, back: bool) {
                        for _ in 0..16 {
                            let m = state(l, setup, "the focus", |m| m.contains_key("settings_focus"));
                            let now = need(&m, "settings_focus").to_string();
                            if now == name {
                                return;
                            }
                            if back {
                                send_keys(&[key_input(VK_SHIFT, false), key_input(VK_TAB, false), key_input(VK_TAB, true), key_input(VK_SHIFT, true)]);
                            } else {
                                press(VK_TAB);
                            }
                            state(l, setup, &format!("the focus moved from {now}"), |m| m.get("settings_focus").is_some_and(|f| *f != now));
                        }
                        panic!("the focus never reached {name}");
                    }

                    /// K-409: the command hotkey for 锁屏 pressed with the input window hidden: the session is locked (the
                    /// recorder logs `lock`), and the input window is never shown.
                    #[test]
                    fn k409_a_command_hotkey_locks_with_the_input_window_hidden() {
                        let _one = serial();
                        let _desk = Desk::new();
                        let setup = setup("pr8-k409");
                        prefs_file(&setup, &format!("{{{}}}", one_command(&hk(true, true, true, F18), LOCK)));
                        let l = setup.start_test_build();
                        let _evidence = Evidence::new("k409_a_command_hotkey_locks_with_the_input_window_hidden", &setup, &l);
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

                    /// K-410 and D8: the command hotkey for 关机, Ctrl+Alt+F4 as K-410 says, held down for two seconds over
                    /// an isolated fixture, its F4 repeating into the input window once that window shows the step and is in
                    /// front: the confirm step shows in the confirm-only state, 取消 selected, the box (the control itself)
                    /// empty while the session keeps the retained query; nothing is shut down. Whether the held key's
                    /// repeats reach the edit as Alt+F4 key-downs with their previous-state bit set is not established by
                    /// any documented contract: the two arms of the repeat filter are proved by `app.rs`'s unit tests, and
                    /// this test prints the launcher's counter as `PR8-OPEN-CLAIM repeats delivered: <n>` either way. A
                    /// fresh Alt+F4 then closes the step and hides the window. The query retained before is there at the
                    /// next summon.
                    #[test]
                    fn k410_a_held_command_hotkey_shows_the_confirm_step_and_a_fresh_alt_f4_closes_it() {
                        let _one = serial();
                        let desk = Desk::new();
                        let mut setup = setup("pr8-k410");
                        setup.settings.input_retention = InputRetention::After { seconds: 60 };
                        prefs_file(&setup, &format!("{{{}}}", one_command(&hk(true, true, false, F4), SHUT_DOWN)));
                        let l = setup.start_test_build();
                        let _evidence = Evidence::new("k410_a_held_command_hotkey_shows_the_confirm_step_and_a_fresh_alt_f4_closes_it", &setup, &l);
                        state(&l, &setup, "the row registered", |m| command_is(m, "registered", "ready"));
                        l.summon();
                        type_text("kept");
                        l.wait("the query typed", |s| s.text == "kept");
                        // Hidden by the summon hotkey's toggle: Esc would clear the query first (REQ-04).
                        hotkey();
                        l.wait_hidden("hidden by the summon hotkey, the query retained");
                        assert_eq!(l.state().text, "kept", "the query retained");
                        let fixture = Fixture::other(&setup);
                        front(&desk, &fixture);
                        let before = count(&state(&l, &setup, "the counter before", |m| m.contains_key("repeats_swallowed")), "repeats_swallowed");
                        let mut keys = KeysHeld::press(&[VK_CONTROL, VK_MENU, VIRTUAL_KEY(F4)]);
                        l.wait_step("K-410: the confirm step painted");
                        assert!(wait_until(WAIT, || foreground() == l.hwnd), "the input window in front before the repeats; {}", desk_report());
                        let start = Instant::now();
                        let mut repeats = 0;
                        while start.elapsed() < Duration::from_secs(2) {
                            if foreground() == l.hwnd {
                                send_keys(&[key_input(VIRTUAL_KEY(F4), false)]);
                                repeats += 1;
                            }
                            std::thread::sleep(Duration::from_millis(50));
                        }
                        keys.release(&[VIRTUAL_KEY(F4), VK_MENU, VK_CONTROL]);
                        println!("K-410: {repeats} repeated key-downs of F4 sent while the input window was in front");
                        assert!(repeats > 0, "K-410: the input window took the foreground, so the held key repeated into it");
                        let s = l.wait_shown("the step still shown after the hold", |s| s.confirm.is_some());
                        assert_eq!(s.confirm, Some(("shut-down".to_string(), "cancel".to_string())), "K-410: 取消 selected");
                        assert!(s.ran.is_empty(), "K-410: nothing shut down: {:?}", s.ran);
                        assert_eq!(text_of(l.edit()), "", "D8: the box is empty in the confirm-only state");
                        assert_eq!(s.text, "kept", "D8: the session keeps the retained query");
                        let m = state(&l, &setup, "the confirm-only state and the counter", |m| m.contains_key("confirm_only") && m.contains_key("repeats_swallowed"));
                        assert_eq!(need(&m, "confirm_only"), "1");
                        let swallowed = count(&m, "repeats_swallowed");
                        // G2 2: evidence only; the gate report quotes this line.
                        println!("PR8-OPEN-CLAIM repeats delivered: {}", swallowed - before);
                        // A fresh Alt+F4: PR 3's SC_CLOSE as Esc closes the step, and the confirm-only window hides.
                        assert!(wait_until(WAIT, || foreground() == l.hwnd), "the input window in front before Alt+F4");
                        send_keys(&[key_input(VK_MENU, false), key_input(VIRTUAL_KEY(F4), false), key_input(VIRTUAL_KEY(F4), true), key_input(VK_MENU, true)]);
                        l.wait_hidden("a fresh Alt+F4 ends the step and hides the window");
                        assert!(l.state().ran.is_empty(), "nothing shut down after Alt+F4");
                        let m = state(&l, &setup, "the confirm-only state ended", |m| is(m, "confirm_only", "0"));
                        assert_eq!(need(&m, "visible"), "0");
                        // The close above is the fresh arm observed; that a fresh Alt+F4 is never swallowed is
                        // `repeated_close`'s unit test. The counter is not compared here: a repeat still queued can be
                        // counted after the sample above.
                        let s = l.summon();
                        assert_eq!(s.text, "kept", "D8: the retained query and its clock were left alone");
                        assert!(wait_until(WAIT, || text_of(l.edit()) == "kept"), "the box shows it again");
                        hotkey();
                        l.wait_hidden("hidden");
                        l.quit();
                    }

                    /// K-411 and REQ-419: the command hotkey for user item X; X removed through its menu; the hotkey
                    /// pressed: a failure notice names the hotkey and X, nothing opens, the launcher lives on; on 快捷键 the
                    /// row is marked 目标已失效 and stays.
                    #[test]
                    fn k411_a_removed_target_gives_a_notice_and_the_row_is_marked() {
                        let _one = serial();
                        let _desk = Desk::new();
                        let setup = setup("pr8-k411");
                        let (_exe, key) = user_item(&setup, "ft-x.exe");
                        prefs_file(&setup, &format!("{{{}}}", one_command(&hk(true, true, true, F20), &key)));
                        let mut l = setup.start_test_build();
                        let _evidence = Evidence::new("k411_a_removed_target_gives_a_notice_and_the_row_is_marked", &setup, &l);
                        state(&l, &setup, "the row registered, its target there", |m| command_is(m, "registered", "ready"));
                        l.summon();
                        let s = l.search("ft-x");
                        assert_eq!(s.names().first(), Some(&"ft-x.exe"), "X found: {:?}", s.names());
                        l.choose("移除条目");
                        l.wait_shown("X removed", |s| !s.names().contains(&"ft-x.exe"));
                        // The query stays after the removal; the summon hotkey's toggle hides the window.
                        hotkey();
                        l.wait_hidden("hidden");
                        state(&l, &setup, "the row still registered, its target gone", |m| command_is(m, "registered", "gone"));
                        front_editor_if_needed();
                        hotkey_with(VIRTUAL_KEY(F20));
                        let s = l.wait("K-411: the failure notice", |s| s.notice.as_deref().is_some_and(|n| n.contains(&name_of(F20)) && n.contains("已不存在")));
                        let notice = s.notice.unwrap_or_default();
                        println!("K-411: notice {notice:?}");
                        assert!(notice.contains("「FT-X.EXE」"), "K-411: the notice names X: {notice}");
                        nothing_opened(&setup, "K-411");
                        assert!(!l.shown(), "the input window stays hidden");
                        assert!(l.alive(), "K-411: the launcher lives on");
                        open_settings(&l, &setup);
                        to_hotkeys(&l, &setup);
                        let m = state(&l, &setup, "K-411: the row marked", |m| m.get("settings_cmd_rows").is_some_and(|r| r.contains("（目标已失效）")));
                        assert!(need(&m, "settings_cmd_rows").starts_with(&name_of(F20)), "the row names its hotkey: {m:?}");
                        l.quit();
                    }

                    /// The probe's window opened by a launch: awaited, closed, and seen to go.
                    fn close_the_target() {
                        let targets = || windows_of("FtProbe", "ft-probe target").into_iter().filter(|h| driven(*h)).collect::<Vec<_>>();
                        assert!(wait_until(WAIT, || !targets().is_empty()), "the target's window; {}", desk_report());
                        crate::close_targets();
                        assert!(wait_until(WAIT, || targets().is_empty()), "the target's window closed; {}", desk_report());
                    }

                    /// REQ-419 with REQ-425: a disabled target gives the failure notice naming it; enabled again by a hand
                    /// edit of `preferences.json`, the same row (the same binding) opens it, with no new binding.
                    #[test]
                    fn a_target_that_comes_back_works_again_without_a_new_binding() {
                        let _one = serial();
                        let _desk = Desk::new();
                        let setup = setup("pr8-back");
                        let (_exe, key) = user_item(&setup, "ft-x.exe");
                        let command_json = one_command(&hk(true, true, true, F20), &key);
                        prefs_file(&setup, &format!(r#"{{"disabled_entries":["{}"],{command_json}}}"#, json_str(&key)));
                        let l = setup.start_test_build();
                        let _evidence = Evidence::new("a_target_that_comes_back_works_again_without_a_new_binding", &setup, &l);
                        let m = state(&l, &setup, "the row registered, its target disabled", |m| command_is(m, "registered", "disabled"));
                        let binding = command(&m)[0].clone();
                        front_editor_if_needed();
                        hotkey_with(VIRTUAL_KEY(F20));
                        let s = l.wait("the failure notice", |s| s.notice.as_deref().is_some_and(|n| n.contains(&name_of(F20)) && n.contains("已停用")));
                        assert!(s.notice.unwrap_or_default().contains("「ft-x.exe」"), "the notice names the target");
                        nothing_opened(&setup, "a disabled target");
                        prefs_file(&setup, &format!("{{{command_json}}}"));
                        let m = state(&l, &setup, "the target enabled again", |m| command_is(m, "registered", "ready"));
                        assert_eq!(command(&m)[0], binding, "the same row: no new binding");
                        front_editor_if_needed();
                        hotkey_with(VIRTUAL_KEY(F20));
                        assert!(opened(&setup), "the same hotkey opens the target that came back");
                        close_the_target();
                        l.quit();
                    }

                    /// K-412's third press: over a full-screen program, the command hotkey is handed to it as the summon
                    /// and history are (PR 6's guard before the command press): nothing shows and nothing is locked. The
                    /// program's key and its focus are read from one bounded sample of its log that holds the key.
                    #[test]
                    fn k412_a_command_hotkey_over_full_screen_is_handed_to_the_program() {
                        let _one = serial();
                        let desk = Desk::new();
                        let setup = setup("pr8-k412");
                        prefs_file(&setup, &format!("{{{}}}", one_command(&hk(true, true, true, F18), LOCK)));
                        let l = setup.start_test_build();
                        let _evidence = Evidence::new("k412_a_command_hotkey_over_full_screen_is_handed_to_the_program", &setup, &l);
                        let full = Fixture::full(&setup);
                        front(&desk, &full);
                        state(&l, &setup, "every row yielded", |m| rows(m, "yielded") && command_is(m, "yielded", "ready"));
                        assert_eq!(foreground(), full.hwnd, "the program in front before the press; {}", desk_report());
                        let before = state(&l, &setup, "the counts before the press", |m| m.contains_key("shows") && m.contains_key("notices"));
                        let from = full.mark();
                        hotkey_with(VIRTUAL_KEY(F18));
                        let sample = full.wait_log(from, "the program logged the key", |t| full.key_in(t, F18));
                        assert!(full.key_in(&sample, F18), "the sample holds the key:\n{sample}");
                        assert!(!full.lost_focus_in(&sample), "the program kept its focus and activation over the press:\n{sample}");
                        let after = state(&l, &setup, "the state after the program logged the key", |m| m.contains_key("shows"));
                        assert_eq!(need(&after, "visible"), "0", "nothing shown");
                        assert_eq!(count(&after, "shows"), count(&before, "shows"), "no showing");
                        assert_eq!(count(&after, "notices"), count(&before, "notices"), "no notice");
                        assert_eq!(foreground(), full.hwnd, "the program still in front; {}", desk_report());
                        assert!(l.state().ran.is_empty(), "K-412: nothing was locked");
                        l.quit();
                    }

                    /// K-416's command half (REQ-422): ft-listed.exe on the do-not-summon list and in front, the summon and
                    /// history yielded to it and the command row still registered; the command hotkey for user item X
                    /// opens X, whose window is awaited and closed; then a click on the tray icon shows the input window.
                    #[test]
                    fn k416_the_do_not_summon_list_never_blocks_a_command_hotkey() {
                        let _one = serial();
                        let desk = Desk::new();
                        let setup = setup("pr8-k416");
                        let (_exe, key) = user_item(&setup, "ft-x.exe");
                        prefs_file(&setup, &format!(r#"{{"no_summon":["{LISTED}"],{}}}"#, one_command(&hk(true, true, true, F20), &key)));
                        let l = setup.start_test_build();
                        let _evidence = Evidence::new("k416_the_do_not_summon_list_never_blocks_a_command_hotkey", &setup, &l);
                        let listed = Fixture::listed(&setup);
                        front(&desk, &listed);
                        state(&l, &setup, "the summon and history yielded, the command row registered", |m| rows(m, "yielded") && command_is(m, "registered", "ready"));
                        hotkey_with(VIRTUAL_KEY(F20));
                        assert!(opened(&setup), "K-416: X opened over the listed program");
                        close_the_target();
                        tray_click(&l);
                        l.wait_shown("K-416: the tray click shows the input window", |_| true);
                        hide_by_tray(&l, &setup);
                        l.quit();
                    }

                    /// D11 at start: a command row equal to the summon hotkey waits; the summon is registered first and
                    /// summons (the input window in front before Esc); the row is kept, not registered, marked 不可用 on 快捷键,
                    /// and its line, with the row selected, names the summon.
                    #[test]
                    fn d11_a_command_row_equal_to_the_summon_waits_and_the_summon_wins() {
                        let _one = serial();
                        let _desk = Desk::new();
                        let setup = setup("pr8-d11");
                        prefs_file(&setup, &format!("{{{}}}", one_command(&hk(true, true, true, F9), LOCK)));
                        let l = setup.start_test_build();
                        let _evidence = Evidence::new("d11_a_command_row_equal_to_the_summon_waits_and_the_summon_wins", &setup, &l);
                        let m = state(&l, &setup, "the summon registered, the row waiting", |m| registered(m) && command_is(m, "same", "ready"));
                        assert_eq!(command(&m)[1], name_of(F9));
                        let binding = command(&m)[0].clone();
                        front_editor_if_needed();
                        summon_shows(&l, &setup, F9);
                        assert!(l.state().ran.is_empty(), "D11: the summon summoned; nothing was locked");
                        open_settings(&l, &setup);
                        to_hotkeys(&l, &setup);
                        let m = state(&l, &setup, "the row marked", |m| m.get("settings_cmd_rows").is_some_and(|r| r.contains("（不可用）")));
                        assert_eq!(need(&m, "settings_cmd_rows"), format!("{}\u{3000}锁屏（不可用）", name_of(F9)));
                        focus_to(&l, &setup, "cmd_list", false);
                        press(VK_HOME);
                        // The row's own binding and its reason, together: no other selection or line passes.
                        state(&l, &setup, "D11: the row selected and its line naming the summon", |m| {
                            is(m, "settings_cmd_selected", &binding) && is(m, "settings_cmd_reason", "与呼出快捷键相同，现在不可用。请录制另一个快捷键。")
                        });
                        l.quit();
                    }

                    /// 锁屏 picked through 查找指令 and 新增… pressed on the page: the field records for it.
                    fn start_add_for_lock(l: &Launcher, setup: &Setup) {
                        focus_to(l, setup, "cmd_find", false);
                        type_text("锁屏");
                        state(l, setup, "锁屏 first among the matches", |m| m.get("settings_cmd_picks").is_some_and(|p| p.starts_with("锁屏\u{3000}命名动作")));
                        focus_to(l, setup, "cmd_picks", false);
                        press(VK_HOME);
                        state(l, setup, "锁屏 picked", |m| is(m, "settings_cmd_picked", "锁屏"));
                        focus_to(l, setup, "cmd_add", true);
                        press(VK_RETURN);
                        state(l, setup, "the new row recording", |m| is(m, "settings_recording", "command new") && is(m, "settings_cmd_status", "请按下「锁屏」的快捷键…"));
                    }

                    /// `preferences.json` holds `text`, read within the wait (the page's answer proves only a queued save).
                    fn saved_with(setup: &Setup, text: &str) -> bool {
                        wait_until(WAIT, || prefs_bytes(setup).is_some_and(|b| String::from_utf8_lossy(&b).contains(text)))
                    }

                    /// REQ-417 on the page: 锁屏 found through 查找指令, 新增… then records Ctrl+Alt+Shift+F18; the row is
                    /// listed and saved, the hotkey works at once (the recorder logs `lock`), and again after a restart.
                    #[test]
                    fn the_page_adds_a_command_hotkey_that_works_at_once_and_after_a_restart() {
                        let _one = serial();
                        let _desk = Desk::new();
                        let setup = setup("pr8-page");
                        let l = setup.start_test_build();
                        let _evidence = Evidence::new("the_page_adds_a_command_hotkey_that_works_at_once_and_after_a_restart", &setup, &l);
                        open_settings(&l, &setup);
                        to_hotkeys(&l, &setup);
                        let m = state(&l, &setup, "the empty list and every named action", |m| m.contains_key("settings_cmd_rows"));
                        assert_eq!(need(&m, "settings_cmd_rows"), "还没有指令快捷键。");
                        assert!(need(&m, "settings_cmd_picks").contains("锁屏\u{3000}命名动作"), "empty 查找指令 lists the named actions: {m:?}");
                        start_add_for_lock(&l, &setup);
                        hotkey_with(VIRTUAL_KEY(F18));
                        let done = format!("已为「锁屏」新增 {}。", name_of(F18));
                        let m = state(&l, &setup, "the row added", |m| is(m, "settings_cmd_status", &done) && command_is(m, "registered", "ready"));
                        assert_eq!(need(&m, "settings_cmd_rows"), format!("{}\u{3000}锁屏", name_of(F18)));
                        assert!(saved_with(&setup, LOCK), "saved in preferences.json");
                        hotkey_with(VIRTUAL_KEY(F18));
                        l.wait("locked at once", |s| s.ran == ["lock"]);
                        l.quit();
                        let l = setup.start_test_build();
                        let m = state(&l, &setup, "the row after a restart", |m| command_is(m, "registered", "ready"));
                        assert_eq!(command(&m)[2], LOCK);
                        front_editor_if_needed();
                        hotkey_with(VIRTUAL_KEY(F18));
                        l.wait("locked after the restart", |s| s.ran == ["lock"]);
                        l.quit();
                    }

                    /// G2-2: a 新增 waiting for its combination ends when the list is edited by hand; the status says the
                    /// file changed, nothing records, and a later chord adds nothing without a new 新增.
                    #[test]
                    fn a_pending_add_ends_when_the_list_is_edited_by_hand() {
                        let _one = serial();
                        let _desk = Desk::new();
                        let setup = setup("pr8-pending");
                        let l = setup.start_test_build();
                        let _evidence = Evidence::new("a_pending_add_ends_when_the_list_is_edited_by_hand", &setup, &l);
                        open_settings(&l, &setup);
                        to_hotkeys(&l, &setup);
                        start_add_for_lock(&l, &setup);
                        prefs_file(&setup, &format!("{{{}}}", one_command(&hk(true, true, true, F19), SLEEP)));
                        let m = state(&l, &setup, "the 新增 ended by the hand edit", |m| {
                            is(m, "settings_cmd_status", "设置已被文件更改，请重试。") && is(m, "settings_recording", "none") && command_is(m, "registered", "ready")
                        });
                        assert_eq!(need(&m, "settings_cmd_rows"), format!("{}\u{3000}睡眠", name_of(F19)));
                        hotkey_with(VIRTUAL_KEY(F18));
                        // The chord is a plain key now: the next state shows the one row, and the file never gains 锁屏.
                        let m = state(&l, &setup, "after the chord", |m| m.contains_key("settings_cmd_rows"));
                        assert_eq!(need(&m, "settings_cmd_rows"), format!("{}\u{3000}睡眠", name_of(F19)), "no row added");
                        assert!(m.get("command").is_some_and(|c| c.contains(SLEEP)), "{m:?}");
                        assert!(!saved_with(&setup, LOCK), "nothing added to preferences.json");
                        l.quit();
                    }

                    /// REQ-425's 绑定快捷键 on the 指令 page: 锁屏 selected there, the button opens 快捷键 with 锁屏 chosen in the
                    /// picker and its 新增 recording; the chord recorded is a command hotkey that works.
                    #[test]
                    fn bind_on_the_commands_page_records_a_working_command_hotkey() {
                        const PAGE_COMMANDS: usize = 6 | (7 << 16);
                        const SCRIPT: usize = 7;
                        let _one = serial();
                        let _desk = Desk::new();
                        let setup = setup("pr8-bind");
                        let l = setup.start_test_build();
                        let _evidence = Evidence::new("bind_on_the_commands_page_records_a_working_command_hotkey", &setup, &l);
                        open_settings(&l, &setup);
                        assert_eq!(l.command(WM_TEST_SETTINGS, PAGE_COMMANDS), 1);
                        state(&l, &setup, "the 指令 page", |m| is(m, "settings_page", "指令"));
                        std::fs::write(setup.data.join("commands-script.txt"), "select\t锁屏\nclick\t绑定快捷键\n").unwrap();
                        assert_eq!(l.command(WM_TEST_SETTINGS, SCRIPT), 1, "the script ran");
                        state(&l, &setup, "快捷键 with 锁屏 chosen and its 新增 recording", |m| {
                            is(m, "settings_page", "快捷键")
                                && is(m, "settings_cmd_picked", "锁屏")
                                && is(m, "settings_recording", "command new")
                                && is(m, "settings_cmd_status", "请按下「锁屏」的快捷键…")
                        });
                        hotkey_with(VIRTUAL_KEY(F18));
                        let done = format!("已为「锁屏」新增 {}。", name_of(F18));
                        state(&l, &setup, "the row added", |m| is(m, "settings_cmd_status", &done) && command_is(m, "registered", "ready"));
                        assert!(saved_with(&setup, LOCK), "saved in preferences.json");
                        hotkey_with(VIRTUAL_KEY(F18));
                        l.wait("locked", |s| s.ran == ["lock"]);
                        l.quit();
                    }

                    /// C1: summoned from A, then the 加入不呼出名单 hotkey pressed with the input window in front: the press
                    /// had no outside window, so A is never added. Then the same hotkey during a confirm-only step over A:
                    /// the press is dropped (C3), the step stays with 取消 selected, A is not added and nothing is shut
                    /// down.
                    #[test]
                    fn c1_a_command_hotkey_acts_on_the_window_in_front_at_its_own_press() {
                        let _one = serial();
                        let desk = Desk::new();
                        let setup = setup("pr8-c1");
                        let rows = format!(
                            r#""command_hotkeys":[{{"hotkey":{},"target":"{NO_SUMMON}"}},{{"hotkey":{},"target":"{SHUT_DOWN}"}}]"#,
                            hk(true, true, true, F18),
                            hk(true, true, true, F20)
                        );
                        prefs_file(&setup, &format!("{{{rows}}}"));
                        let l = setup.start_test_build();
                        let _evidence = Evidence::new("c1_a_command_hotkey_acts_on_the_window_in_front_at_its_own_press", &setup, &l);
                        state(&l, &setup, "the summon and history registered", registered);
                        rows_ready(&l, &setup, &[(name_of(F18), NO_SUMMON), (name_of(F20), SHUT_DOWN)]);
                        let a = Fixture::other(&setup);
                        front(&desk, &a);
                        hotkey();
                        let s = l.wait_shown("summoned from A", |_| true);
                        assert_eq!(s.origin, Some(a.hwnd.0 as isize), "the input window came from A");
                        assert!(wait_until(WAIT, || foreground() == l.hwnd), "the input window in front; {}", desk_report());
                        let notices = count(&state(&l, &setup, "the notices before", |m| m.contains_key("notices")), "notices");
                        hotkey_with(VIRTUAL_KEY(F18));
                        let m = state(&l, &setup, "C1: the no-window notice", |m| count(m, "notices") > notices && m.contains_key("quiet_list"));
                        assert!(l.state().notice.unwrap_or_default().contains(NO_WINDOW), "C1: no outside window at the press");
                        assert_eq!(need(&m, "quiet_list"), "0", "C1: A was not added");
                        // The same hotkey during a confirm-only step over A, the window hidden first: dropped.
                        if l.shown() {
                            assert!(wait_until(WAIT, || foreground() == l.hwnd), "the input window in front before the toggle; {}", desk_report());
                            hotkey();
                            l.wait_hidden("hidden by the summon hotkey");
                        }
                        front(&desk, &a);
                        hotkey_with(VIRTUAL_KEY(F20));
                        l.wait_step("the confirm-only step");
                        assert!(wait_until(WAIT, || foreground() == l.hwnd), "the step's window in front; {}", desk_report());
                        let notices = count(&state(&l, &setup, "the notices before", |m| m.contains_key("notices")), "notices");
                        let before = dropped(&l, &setup);
                        hotkey_with(VIRTUAL_KEY(F18));
                        dropped_with_the_step_kept(&l, &setup, before, "shut-down", "加入不呼出名单 during the step");
                        let m = state(&l, &setup, "the list and the notices after", |m| m.contains_key("quiet_list") && m.contains_key("notices"));
                        assert_eq!(need(&m, "quiet_list"), "0", "C1: A was not added");
                        assert_eq!(count(&m, "notices"), notices, "C1: the dropped press said nothing");
                        press(VK_ESCAPE);
                        l.wait_hidden("Esc ends the step");
                        assert!(l.state().ran.is_empty(), "nothing shut down");
                        assert!(!saved_with(&setup, OTHER), "the list in preferences.json never names A");
                        l.quit();
                    }

                    /// C2: with the launcher hidden and a fixture in front, 窗口信息's hotkey shows that window's facts,
                    /// 取色's starts the pick, and 设置's opens the settings window and, pressed again over the fixture,
                    /// brings it forward. The input window never shows.
                    #[test]
                    fn c2_the_named_tools_work_from_a_hidden_launcher() {
                        const CLOSE_SETTINGS: usize = 3;
                        let _one = serial();
                        let desk = Desk::new();
                        let setup = setup("pr8-c2");
                        let rows = format!(
                            r#""command_hotkeys":[{{"hotkey":{},"target":"action|window-info"}},{{"hotkey":{},"target":"action|color-picker"}},{{"hotkey":{},"target":"action|settings"}}]"#,
                            hk(true, true, true, F18),
                            hk(true, true, true, F19),
                            hk(true, true, true, F20)
                        );
                        prefs_file(&setup, &format!("{{{rows}}}"));
                        let l = setup.start_test_build();
                        let _evidence = Evidence::new("c2_the_named_tools_work_from_a_hidden_launcher", &setup, &l);
                        rows_ready(
                            &l,
                            &setup,
                            &[(name_of(F18), "action|window-info"), (name_of(F19), "action|color-picker"), (name_of(F20), "action|settings")],
                        );
                        let a = Fixture::other(&setup);
                        let shows = count(&state(&l, &setup, "the showings before", |m| m.contains_key("shows")), "shows");
                        // 窗口信息: A's facts.
                        front(&desk, &a);
                        hotkey_with(VIRTUAL_KEY(F18));
                        let s = l.wait("C2: window info up", |s| s.info_up);
                        assert!(s.info.iter().any(|(_, v)| v.contains(OTHER)), "C2: window info shows A: {:?}", s.info);
                        let info = windows_of_process(ft_launcher_win::info::CLASS, l.pid()).into_iter().find(|h| is_shown(*h)).expect("the window info window");
                        assert!(wait_until(WAIT, || foreground() == info), "window info has the foreground");
                        press(VK_ESCAPE);
                        assert!(wait_until(WAIT, || windows_of_process(ft_launcher_win::info::CLASS, l.pid()).is_empty()), "window info closed");
                        // 取色: the pick starts over A.
                        front(&desk, &a);
                        hotkey_with(VIRTUAL_KEY(F19));
                        l.wait("C2: the pick up", |s| s.picker.as_deref() == Some("up"));
                        let overlays = windows_of_process(ft_launcher_win::picker::CLASS, l.pid());
                        assert_eq!(overlays.len(), 1, "one overlay");
                        std::thread::sleep(double_click_time() + Duration::from_millis(150));
                        overlay_in_front(&l, overlays[0], "C2: before Esc");
                        press(VK_ESCAPE);
                        assert!(wait_until(WAIT, || windows_of_process(ft_launcher_win::picker::CLASS, l.pid()).is_empty()), "the pick ended");
                        l.wait("the pick gone", |s| s.picker.is_none());
                        // 设置: opens, then comes forward.
                        front(&desk, &a);
                        hotkey_with(VIRTUAL_KEY(F20));
                        let mut settings = HWND::default();
                        assert!(
                            wait_until(WAIT, || {
                                settings = live(&l).into_iter().find(|h| is_shown(*h)).unwrap_or_default();
                                !settings.is_invalid() && foreground() == settings
                            }),
                            "C2: the settings window opened in front; {}",
                            desk_report()
                        );
                        front(&desk, &a);
                        hotkey_with(VIRTUAL_KEY(F20));
                        assert!(wait_until(WAIT, || foreground() == settings), "C2: the open settings window came forward; {}", desk_report());
                        assert_eq!(live(&l).len(), 1, "one settings window");
                        let m = state(&l, &setup, "the showings after", |m| m.contains_key("shows"));
                        assert_eq!(count(&m, "shows"), shows, "C2: the input window never showed");
                        assert_eq!(l.command(WM_TEST_SETTINGS, CLOSE_SETTINGS), 1);
                        assert!(wait_until(WAIT, || live(&l).into_iter().all(|h| !is_shown(h))), "the settings window closed");
                        l.quit();
                    }

                    /// C3 with the recorder: 关机's confirm-only step over A (K-410's Ctrl+Alt+F4), then the hotkeys of 设置,
                    /// 取色 and 加入不呼出名单 in turn: each press is dropped, the step stays with 取消 selected, no settings
                    /// window opens, no pick starts, A is not added, nothing is shut down. Esc then ends the step.
                    #[test]
                    fn c3_command_presses_during_a_confirm_step_start_nothing() {
                        let _one = serial();
                        let desk = Desk::new();
                        let setup = setup("pr8-c3-step");
                        let rows = format!(
                            r#""command_hotkeys":[{{"hotkey":{},"target":"{SHUT_DOWN}"}},{{"hotkey":{},"target":"action|settings"}},{{"hotkey":{},"target":"action|color-picker"}},{{"hotkey":{},"target":"{NO_SUMMON}"}}]"#,
                            hk(true, true, false, F4),
                            hk(true, true, true, F18),
                            hk(true, true, true, F19),
                            hk(true, true, true, F20)
                        );
                        prefs_file(&setup, &format!("{{{rows}}}"));
                        let l = setup.start_test_build();
                        let _evidence = Evidence::new("c3_command_presses_during_a_confirm_step_start_nothing", &setup, &l);
                        rows_ready(
                            &l,
                            &setup,
                            &[
                                ("Ctrl+Alt+F4".to_string(), SHUT_DOWN),
                                (name_of(F18), "action|settings"),
                                (name_of(F19), "action|color-picker"),
                                (name_of(F20), NO_SUMMON),
                            ],
                        );
                        let a = Fixture::other(&setup);
                        front(&desk, &a);
                        let f4 = VIRTUAL_KEY(F4);
                        send_keys(&[key_input(VK_CONTROL, false), key_input(VK_MENU, false), key_input(f4, false), key_input(f4, true), key_input(VK_MENU, true), key_input(VK_CONTROL, true)]);
                        l.wait_step("关机's confirm-only step");
                        assert!(wait_until(WAIT, || foreground() == l.hwnd), "the step's window in front; {}", desk_report());
                        for (vk, what) in [(F18, "设置"), (F19, "取色"), (F20, "加入不呼出名单")] {
                            let before = dropped(&l, &setup);
                            hotkey_with(VIRTUAL_KEY(vk));
                            dropped_with_the_step_kept(&l, &setup, before, "shut-down", what);
                            assert!(live(&l).into_iter().all(|h| !is_shown(h)), "C3: {what}: no settings window");
                            assert!(windows_of_process(ft_launcher_win::picker::CLASS, l.pid()).is_empty(), "C3: {what}: no pick");
                            assert!(l.state().picker.is_none(), "C3: {what}: no pick");
                        }
                        let m = state(&l, &setup, "the list after", |m| m.contains_key("quiet_list"));
                        assert_eq!(need(&m, "quiet_list"), "0", "C3: A was not added");
                        assert!(wait_until(WAIT, || foreground() == l.hwnd), "the step's window in front before Esc");
                        press(VK_ESCAPE);
                        l.wait_hidden("Esc ends the step");
                        assert!(l.state().ran.is_empty(), "nothing shut down: {:?}", l.state().ran);
                        l.quit();
                    }

                    /// C3 with a live pick: 取色's hotkey twice over A. The first starts the pick; the second is dropped and
                    /// the same pick stays live, one overlay; Esc ends it with no colour taken. Nothing here writes the
                    /// clipboard: the test sends no copy and the pick ends by Esc.
                    #[test]
                    fn c3_a_second_pick_press_leaves_the_live_pick() {
                        let _one = serial();
                        let desk = Desk::new();
                        let setup = setup("pr8-c3-pick");
                        prefs_file(&setup, &format!("{{{}}}", one_command(&hk(true, true, true, F19), "action|color-picker")));
                        let l = setup.start_test_build();
                        let _evidence = Evidence::new("c3_a_second_pick_press_leaves_the_live_pick", &setup, &l);
                        rows_ready(&l, &setup, &[(name_of(F19), "action|color-picker")]);
                        let a = Fixture::other(&setup);
                        front(&desk, &a);
                        hotkey_with(VIRTUAL_KEY(F19));
                        l.wait("the pick up", |s| s.picker.as_deref() == Some("up"));
                        let overlays = windows_of_process(ft_launcher_win::picker::CLASS, l.pid());
                        assert_eq!(overlays.len(), 1, "one overlay");
                        let notices = count(&state(&l, &setup, "the notices before", |m| m.contains_key("notices")), "notices");
                        let before = dropped(&l, &setup);
                        overlay_in_front(&l, overlays[0], "C3: before the second press");
                        hotkey_with(VIRTUAL_KEY(F19));
                        let m = state(&l, &setup, "C3: the second press dropped", |m| count(m, "presses_dropped") > before);
                        assert_eq!(count(&m, "presses_dropped"), before + 1, "C3: one press, one drop");
                        assert_eq!(l.state().picker.as_deref(), Some("up"), "C3: the pick is still live");
                        assert_eq!(windows_of_process(ft_launcher_win::picker::CLASS, l.pid()), overlays, "C3: the same overlay, not destroyed");
                        std::thread::sleep(double_click_time() + Duration::from_millis(150));
                        overlay_in_front(&l, overlays[0], "C3: before Esc");
                        press(VK_ESCAPE);
                        assert!(wait_until(WAIT, || windows_of_process(ft_launcher_win::picker::CLASS, l.pid()).is_empty()), "Esc ends the pick");
                        l.wait("the pick gone", |s| s.picker.is_none());
                        let m = state(&l, &setup, "the notices after", |m| m.contains_key("notices"));
                        assert_eq!(count(&m, "notices"), notices, "no colour taken: no notice");
                        assert!(!l.state().notice.unwrap_or_default().contains("已复制颜色值"), "no colour taken");
                        l.quit();
                    }
                }
            }
        }
        /// K-431's declared values: the fallback time after closing; the line for the second readings, taken after the
        /// drawing factory is replaced, above the reference after the query read the same way (4 MiB, the owner's
        /// ruling after evidence round 3); and the total limit for the first readings.
        const FALLBACK: Duration = Duration::from_secs(10);
        const K431_LINE: usize = 4 * 1024 * 1024;
        const K431_LIMIT: usize = 50 * 1024 * 1024;
        /// K-431's open and close cycles in one run, the first included.
        const K431_CYCLES: usize = 5;
        /// The size of the software rasteriser's per-worker text scratch blocks (`docs/02-clipboard/design.md:211-230`).
        /// It is the system's implementation, so it only counts blocks for diagnostics and is in no pass condition.
        const K431_BUCKET: usize = 932_576;
        /// Where the capture goes: outside the repository, never committed.
        const CAPTURES: &str = "C:/dev/ft-plans/04-preferences/captures";
        /// The capture's covering check: a point every this many pixels of the visible bounds, both ways.
        const GRID: usize = 4;
        /// Where a failing test's evidence and K-431's memory reports go: outside the repository, never committed.
        const GATE: &str = "C:/dev/ft-plans/04-preferences/gate-pr2";

        /// The foreground window by class and process (never its title), whether the input window is shown, and each
        /// settings window of the launcher with its rectangle, DPI and whether it is shown.
        fn desk_line(launcher: HWND, pid: u32) -> String {
            let fg = foreground();
            let image = image_of(pid_of(fg)).and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned())).unwrap_or_default();
            let settings: Vec<String> = windows_of_process(CLASS, pid)
                .into_iter()
                .map(|w| {
                    let r = rect_of(w);
                    // SAFETY: a plain query.
                    let dpi = unsafe { GetDpiForWindow(w) };
                    let front = if w == fg { ", in front" } else { "" };
                    format!("({}, {}, {}, {}) dpi {dpi} shown {}{front}", r.left, r.top, r.right, r.bottom, is_shown(w))
                })
                .collect();
            format!(
                "foreground: class {:?} process {image}; input window shown {}; settings windows {settings:?}",
                if fg.is_invalid() { String::new() } else { class_of(fg) },
                is_shown(launcher)
            )
        }

        /// A file under [`GATE`] for this run: `<what>-<time>-<pid>.<ext>`.
        fn gate_file(what: &str, ext: &str) -> PathBuf {
            let _ = std::fs::create_dir_all(GATE);
            let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
            Path::new(GATE).join(format!("{what}-{secs}-{}.{ext}", std::process::id()))
        }

        /// A failing test's evidence. Made after the launcher starts, it drops before the launcher and the data
        /// folder do; when the test is failing it saves the launcher's log and its last state file under [`GATE`],
        /// named by the test, and prints and saves the desk as it stands.
        struct Evidence {
            name: &'static str,
            log: PathBuf,
            state: PathBuf,
            launcher: HWND,
            pid: u32,
        }

        impl Evidence {
            fn new(name: &'static str, setup: &Setup, l: &Launcher) -> Evidence {
                EDITOR.store(EDITOR_UNTOUCHED, Ordering::SeqCst);
                Evidence { name, log: setup.data.join("launcher.log"), state: setup.state_file(), launcher: l.hwnd, pid: l.pid() }
            }
        }

        impl Drop for Evidence {
            fn drop(&mut self) {
                if !std::thread::panicking() {
                    return;
                }
                // The test is unwinding, so nothing here may panic: every write may fail and a failed one is let go,
                // and each file is tried on its own.
                let mut err = std::io::stderr();
                let desk = desk_line(self.launcher, self.pid);
                let when = match EDITOR.load(Ordering::SeqCst) {
                    EDITOR_ASIDE => " (taken with the desk's editor hidden, before it came back)",
                    EDITOR_BACK => " (taken after the desk's editor came back)",
                    EDITOR_NOT_BACK => " (taken after the desk's editor was asked back; it did not come back)",
                    _ => "",
                };
                let _ = writeln!(err, "{}: at the failure{when}, {desk}", self.name);
                for (what, from, ext) in [("launcher-log", &self.log, "log"), ("state", &self.state, "txt")] {
                    let to = gate_file(&format!("{}-{what}", self.name), ext);
                    let _ = match std::fs::copy(from, &to) {
                        Ok(_) => writeln!(err, "{}: {what} saved as {}", self.name, to.display()),
                        Err(e) => writeln!(err, "{}: {what} not saved ({e})", self.name),
                    };
                }
                let to = gate_file(&format!("{}-desk", self.name), "txt");
                let _ = match std::fs::write(&to, format!("at the failure{when}, {desk}")) {
                    Ok(()) => writeln!(err, "{}: desk saved as {}", self.name, to.display()),
                    Err(e) => writeln!(err, "{}: desk not saved ({e})", self.name),
                };
            }
        }

        /// What became of the desk's editor in the capture test, so a failure's desk line says whether it was taken
        /// before or after the editor came back. Every test resets it when its evidence guard is made; the tests run
        /// one at a time.
        static EDITOR: AtomicU8 = AtomicU8::new(EDITOR_UNTOUCHED);
        const EDITOR_UNTOUCHED: u8 = 0;
        const EDITOR_ASIDE: u8 = 1;
        const EDITOR_BACK: u8 = 2;
        const EDITOR_NOT_BACK: u8 = 3;

        /// A setup whose input window keeps no text across a hide: 设置 leaves `shezhi` in it otherwise, and the next
        /// summon within the default 30 s would show it.
        fn setup(name: &str) -> Setup {
            let mut s = Setup::new(name);
            s.settings.input_retention = InputRetention::Immediately;
            s
        }

        /// The settings window's lines of a complete state file, by key without the `settings_` prefix, and the
        /// launcher's settings in effect as `in_effect`.
        fn lines_of(setup: &Setup) -> Option<BTreeMap<String, String>> {
            let text = std::fs::read_to_string(setup.state_file()).ok()?;
            if !text.lines().any(|l| l.starts_with("catalog\t")) {
                return None;
            }
            let mut m: BTreeMap<String, String> = text
                .lines()
                .filter_map(|l| l.strip_prefix("settings_"))
                .filter_map(|l| l.split_once('\t'))
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect();
            if let Some(v) = text.lines().find_map(|l| l.strip_prefix("settings\tlauncher\t")) {
                m.insert("in_effect".to_string(), v.to_string());
            }
            Some(m)
        }

        /// Asks the launcher to write the settings window's controls as they stand, until they pass `pred`; panics
        /// with the last ones seen. The launcher writes them once the command is handled, so a change made only
        /// inside the window is seen without any other event.
        fn query(l: &Launcher, setup: &Setup, what: &str, pred: impl Fn(&BTreeMap<String, String>) -> bool) -> BTreeMap<String, String> {
            let mut last = None;
            let ok = wait_until(WAIT, || {
                assert_eq!(l.command(WM_TEST_SETTINGS, QUERY), 1, "the launcher answered the query");
                last = lines_of(setup);
                last.as_ref().is_some_and(&pred)
            });
            assert!(ok, "{what}: not reached; last settings lines {last:?}\n{}\n{}", desk_line(l.hwnd, l.pid()), desk_report());
            last.unwrap()
        }

        fn line<'a>(m: &'a BTreeMap<String, String>, key: &str) -> &'a str {
            m.get(key).map_or("", String::as_str)
        }

        /// The launcher's settings in effect, from its `settings` line.
        fn in_effect(m: &BTreeMap<String, String>) -> Settings {
            match decode(Group::Launcher, line(m, "in_effect")) {
                Ok(Value::Launcher(s)) => s,
                other => panic!("the launcher's settings line does not decode: {other:?}"),
            }
        }

        /// Waits until the settings window reports the focus on control `name` (`settings_focus`).
        fn focus_on(l: &Launcher, setup: &Setup, name: &str) -> BTreeMap<String, String> {
            query(l, setup, &format!("the focus on {name}"), |m| line(m, "focus") == name)
        }

        /// The ids of the pinned named actions the launcher reports, in order (`action` lines of section Pinned).
        fn pinned_ids(s: &kit::State) -> Vec<&str> {
            s.actions.iter().filter(|a| a.section == "Pinned").map(|a| a.kind.as_str()).collect()
        }

        /// This test's launcher's alias prompt, if it shows one.
        fn own_prompt(l: &Launcher) -> Option<HWND> {
            windows_of_process(ft_launcher_win::dialogs::PROMPT_CLASS, l.pid()).into_iter().find(|h| is_shown(*h))
        }

        fn live(l: &Launcher) -> Vec<HWND> {
            windows_of_process(CLASS, l.pid())
        }

        /// The number of pins seeded, all named actions, none of which asks before running.
        fn five_pins() -> UserData {
            let ids = ["lock", "sleep", "window-info", "screenshot", "color-picker"];
            UserData { pinned: ids.iter().map(|id| EntryKey::new(format!("action|{id}"))).collect(), ..UserData::default() }
        }

        /// Runs 设置 from a summon: the input window hides and the settings window is in front on its first page.
        fn open_settings(l: &Launcher, setup: &Setup) -> HWND {
            l.summon();
            l.search("shezhi");
            press(VK_RETURN);
            let mut hwnd = HWND::default();
            assert!(
                wait_until(WAIT, || {
                    hwnd = live(l).into_iter().find(|h| is_shown(*h)).unwrap_or_default();
                    !hwnd.is_invalid() && foreground() == hwnd && !l.shown()
                }),
                "the settings window in front and the input window hidden\n{}\n{}",
                desk_line(l.hwnd, l.pid()),
                desk_report()
            );
            // 04's PR 3 opens on 常规; these tests drive 输入窗, so the launcher is asked to show it first.
            assert_eq!(l.command(WM_TEST_SETTINGS, PAGE_LAUNCHER), 1);
            let lines = query(l, setup, "the settings window's state", |m| m.contains_key("hwnd"));
            assert_eq!(lines["hwnd"], (hwnd.0 as usize).to_string());
            assert_eq!(lines["page"], "输入窗");
            hwnd
        }

        /// From the first control (呼出位置), Tab to 固定区显示数量, which selects its text; returns once the window
        /// reports the focus there, so the Tabs have arrived.
        fn to_pinned_field(l: &Launcher, setup: &Setup) {
            for _ in 0..4 {
                press(VK_TAB);
            }
            focus_on(l, setup, "pinned");
        }

        fn file_text(setup: &Setup) -> String {
            std::fs::read_to_string(setup.data.join(SETTINGS_FILE)).unwrap_or_default()
        }

        fn file_settings(setup: &Setup) -> Option<Settings> {
            decode_settings(&file_text(setup)).ok()
        }

        /// The reason line under 固定区显示数量.
        fn refusal(m: &BTreeMap<String, String>) -> String {
            m.get("refusal").and_then(|r| r.split('\t').next()).unwrap_or("").to_string()
        }

        /// K-401: `shezhi` then Enter opens the window on 输入窗 and hides the input window; a second run brings the
        /// same window, and there is one.
        #[test]
        fn k401_shezhi_opens_settings_and_a_second_run_brings_the_same_window() {
            let _one = serial();
            let _desk = Desk::new();
            let setup = setup("k401");
            let l = setup.start_test_build();
            let _evidence = Evidence::new("k401_shezhi_opens_settings_and_a_second_run_brings_the_same_window", &setup, &l);
            let first = open_settings(&l, &setup);
            let second = open_settings(&l, &setup);
            assert_eq!(first, second, "the same window");
            assert_eq!(live(&l).len(), 1, "one window of the class");
            l.quit();
        }

        /// 1.3: a second run restores the window from minimized, and the focus comes back to the control that had it
        /// at the minimize: a key typed then goes to 固定区显示数量.
        #[test]
        fn settings_a_second_run_restores_it_from_minimized() {
            let _one = serial();
            let _desk = Desk::new();
            let setup = setup("settings-restore");
            let l = setup.start_test_build();
            let _evidence = Evidence::new("settings_a_second_run_restores_it_from_minimized", &setup, &l);
            let hwnd = open_settings(&l, &setup);
            to_pinned_field(&l, &setup);
            assert_eq!(l.command(WM_TEST_SETTINGS, MINIMIZE), 1);
            query(&l, &setup, "minimized", |m| line(m, "iconic") == "true");
            // `summon` brings the desk's editor back first: the minimized window left nothing driven in front.
            assert_eq!(open_settings(&l, &setup), hwnd);
            query(&l, &setup, "restored", |m| line(m, "iconic") == "false");
            focus_on(&l, &setup, "pinned");
            type_text("3");
            query(&l, &setup, "the key went to 固定区显示数量", |m| line(m, "pinned_text").contains('3'));
            press(VK_ESCAPE);
            query(&l, &setup, "Esc put the value in effect back", |m| line(m, "pinned_text") == "10");
            l.quit();
        }

        /// 固定区显示数量 at 3 shows the first three of five pins. The pins are named actions, which the launcher reports
        /// as `action` lines, not entry rows; each count is read from the view of an empty input.
        #[test]
        fn settings_a_pinned_limit_shows_in_the_launcher() {
            let _one = serial();
            let _desk = Desk::new();
            let setup = setup("settings-pinned");
            setup.write_user_data(&five_pins());
            let l = setup.start_test_build();
            let _evidence = Evidence::new("settings_a_pinned_limit_shows_in_the_launcher", &setup, &l);
            let ids = ["lock", "sleep", "window-info", "screenshot", "color-picker"];
            l.summon();
            l.wait("five pins in an empty view", |s| s.text.is_empty() && pinned_ids(s) == ids);
            press(VK_ESCAPE);
            l.wait_hidden("hidden");
            open_settings(&l, &setup);
            to_pinned_field(&l, &setup);
            type_text("3");
            press(VK_RETURN);
            assert!(wait_until(WAIT, || file_settings(&setup).is_some_and(|s| s.pinned_limit == 3)), "settings.json holds 3: {}", file_text(&setup));
            query(&l, &setup, "the field shows 3", |m| line(m, "pinned_text") == "3" && in_effect(m).pinned_limit == 3);
            l.summon();
            l.wait("the first three pins in an empty view", |s| s.text.is_empty() && pinned_ids(s) == ids[..3]);
            l.quit();
        }

        /// REQ-405: each refused text, the 17-digit number among them, leaves the field showing the value in effect,
        /// the file's bytes alone and the launcher's settings unchanged, with its reason beside the field; ` 12 ` is
        /// saved as 12. Typed, not pasted: the clipboard is not touched.
        #[test]
        fn settings_bad_numbers_keep_the_old_value_and_say_why() {
            let _one = serial();
            let _desk = Desk::new();
            let setup = setup("settings-bad");
            let l = setup.start_test_build();
            let _evidence = Evidence::new("settings_bad_numbers_keep_the_old_value_and_say_why", &setup, &l);
            let old = setup.settings.pinned_limit.to_string();
            open_settings(&l, &setup);
            let bytes = file_text(&setup);
            let in_effect = query(&l, &setup, "the settings in effect", |m| m.contains_key("in_effect"))["in_effect"].clone();
            to_pinned_field(&l, &setup);
            let cases: [(&str, &str); 5] = [
                ("", "不能为空，请填 1～50 的整数"),
                ("abc", "「abc」不是整数，请填 1～50 的整数"),
                ("0", "「0」超出范围，请填 1～50 的整数"),
                ("51", "「51」超出范围，请填 1～50 的整数"),
                ("00000000000000123", "「0000000000…」超出范围，请填 1～50 的整数"),
            ];
            for (typed, why) in cases {
                // After Tab or a refused Enter the field's text is selected: typing replaces it.
                if typed.is_empty() {
                    press(VK_BACK);
                } else {
                    type_text(typed);
                }
                press(VK_RETURN);
                let m = query(&l, &setup, &format!("refused {typed:?}"), |m| refusal(m) == why);
                assert_eq!(m["pinned_text"], old, "{typed:?}: the field shows the value in effect");
                assert_eq!(m["in_effect"], in_effect, "{typed:?}: the launcher's settings are unchanged");
                assert_eq!(file_text(&setup), bytes, "{typed:?}: settings.json is unchanged");
            }
            type_text(" 12 ");
            press(VK_RETURN);
            query(&l, &setup, "12 saved", |m| line(m, "pinned_text") == "12" && refusal(m).is_empty());
            assert!(wait_until(WAIT, || file_settings(&setup).is_some_and(|s| s.pinned_limit == 12)));
            l.quit();
        }

        /// REQ-404: typed text is not a change; leaving the field makes it one.
        #[test]
        fn settings_a_number_commits_when_focus_leaves() {
            let _one = serial();
            let _desk = Desk::new();
            let setup = setup("settings-leave");
            let l = setup.start_test_build();
            let _evidence = Evidence::new("settings_a_number_commits_when_focus_leaves", &setup, &l);
            open_settings(&l, &setup);
            to_pinned_field(&l, &setup);
            type_text("7");
            let m = query(&l, &setup, "7 typed", |m| line(m, "pinned_text") == "7");
            assert_eq!(in_effect(&m).pinned_limit, 10, "typing alone applies nothing");
            assert_eq!(file_settings(&setup).map(|s| s.pinned_limit), Some(10), "typing alone saves nothing");
            press(VK_TAB);
            query(&l, &setup, "the focus on the next field, 7 in effect", |m| {
                line(m, "focus") == "recents" && line(m, "pinned_text") == "7" && in_effect(m).pinned_limit == 7
            });
            assert!(wait_until(WAIT, || file_settings(&setup).is_some_and(|s| s.pinned_limit == 7)), "Tab committed 7: {}", file_text(&setup));
            l.quit();
        }

        /// REQ-402: the input window and the history summon over it; Esc gives the foreground back to it (D9: it is
        /// the origin of those summons).
        #[test]
        fn settings_the_input_window_and_history_summon_over_it() {
            let _one = serial();
            let _clip = Clipboard::save();
            let _desk = Desk::new();
            let setup = setup("settings-over");
            let l = setup.start_test_build();
            let _evidence = Evidence::new("settings_the_input_window_and_history_summon_over_it", &setup, &l);
            copy_text("settings over seed");
            let hwnd = open_settings(&l, &setup);
            l.summon();
            l.wait("an empty input: one Esc hides it", |s| s.text.is_empty());
            press(VK_ESCAPE);
            l.wait_hidden("the input window hid");
            assert!(wait_until(WAIT, || foreground() == hwnd), "Esc gave the foreground back to the settings window; {}", desk_line(l.hwnd, l.pid()));
            l.history();
            press(VK_ESCAPE);
            l.wait_hidden("the history hid");
            assert!(wait_until(WAIT, || foreground() == hwnd), "Esc gave the foreground back to the settings window; {}", desk_line(l.hwnd, l.pid()));
            l.quit();
        }

        /// Sends a test command to this test's launcher and returns its answer and the milliseconds the send took. The
        /// send's own status is checked, so a failed or timed-out send fails the test, with its error code and time,
        /// and is never read as an answer. `what` names the send in that message.
        fn send_checked(l: &Launcher, msg: u32, wp: usize, what: &str) -> (usize, u128) {
            // SAFETY: a plain query.
            let alive = unsafe { IsWindow(Some(l.hwnd)) }.as_bool();
            assert!(alive && pid_of(l.hwnd) == l.pid(), "not this test's launcher");
            let mut out = 0usize;
            let started = Instant::now();
            // SAFETY: a message to the window of a process this test started, its result written to a local. The last
            // error is cleared first, as the SendMessageTimeout page asks when the reason for a failure matters.
            let (sent, code) = unsafe {
                SetLastError(ERROR_SUCCESS);
                let sent = SendMessageTimeoutW(l.hwnd, msg, WPARAM(wp), LPARAM(0), SMTO_ABORTIFHUNG, 5_000, Some(&mut out));
                (sent.0 != 0, GetLastError())
            };
            let took = started.elapsed().as_millis();
            assert!(
                sent,
                "{what} failed after {took} ms with error {} ({}); {}",
                code.0,
                if code == ERROR_TIMEOUT {
                    "timed out"
                } else if code == ERROR_SUCCESS {
                    "no code: a generic failure"
                } else {
                    "the send's own error"
                },
                desk_line(l.hwnd, l.pid())
            );
            (out, took)
        }

        /// D9's Front command, sent by the test itself so that a failed send and the launcher's answer are told apart.
        /// A failed send fails the test, with its error code and the time it took. An answer is printed as it came:
        /// Front answers what `SetForegroundWindow` returned, or 0 with no settings window, and that call returns 0
        /// when the window was not brought to the foreground, so nothing leans on a 0 being harmless.
        fn send_front(l: &Launcher, what: &str) -> isize {
            let (out, took) = send_checked(l, WM_TEST_SETTINGS, FRONT, &format!("D9 {what}: the Front command's send"));
            let meaning = if out == 0 { "0: SetForegroundWindow returned false, or there was no settings window" } else { "SetForegroundWindow returned true" };
            eprintln!(
                "D9 {what}: the launcher answered the Front command after {took} ms with {out} ({meaning}); settings windows {}; right after it, {}",
                live(l).len(),
                desk_line(l.hwnd, l.pid())
            );
            out as isize
        }

        /// How long D9's outcome must still hold after it was first seen whole.
        const D9_HOLD: Duration = Duration::from_millis(500);

        /// D9's outcome as one observation: the launcher hidden and the settings window in front at the same moment
        /// (the foreground read on both sides of the visibility read, all three agreeing), and still so [`D9_HOLD`]
        /// later. The waits before it, one condition at a time, keep their own messages.
        fn d9_outcome_holds(l: &Launcher, hwnd: HWND, what: &str, front: isize) {
            let observe = || {
                let before = foreground() == hwnd;
                let hidden = !l.shown();
                let after = foreground() == hwnd;
                (before && hidden && after, format!("settings window in front before {before}, launcher hidden {hidden}, settings window in front after {after}"))
            };
            let (whole, seen) = observe();
            assert!(whole, "D9 {what}: the launcher hidden and the settings window in front at one moment ({seen}); Front returned {front}; {}", desk_line(l.hwnd, l.pid()));
            std::thread::sleep(D9_HOLD);
            let (whole, seen) = observe();
            assert!(
                whole,
                "D9 {what}: both still held {} ms later ({seen}); Front returned {front}; {}",
                D9_HOLD.as_millis(),
                desk_line(l.hwnd, l.pid())
            );
            eprintln!("D9 {what}: outcome held at one moment and {} ms later; {}", D9_HOLD.as_millis(), desk_line(l.hwnd, l.pid()));
        }

        /// The Front command over a shown launcher: D9 is judged by its outcome, the launcher hidden and the settings
        /// window in front, seen together and held. The command's answer is printed, not asserted.
        fn front_hides(l: &Launcher, hwnd: HWND, what: &str) {
            let front = send_front(l, &format!("over {what}"));
            assert!(wait_until(WAIT, || !l.shown()), "{what} hid when the settings window came forward; Front returned {front}; {}", desk_line(l.hwnd, l.pid()));
            assert!(wait_until(WAIT, || foreground() == hwnd), "the settings window in front; Front returned {front}; {}", desk_line(l.hwnd, l.pid()));
            d9_outcome_holds(l, hwnd, &format!("over {what}"), front);
        }

        /// D9: activating the settings window hides the input window, the history and the alias prompt.
        #[test]
        fn settings_d9_activating_it_hides_the_input_window_history_and_prompt() {
            let _one = serial();
            let _clip = Clipboard::save();
            let _desk = Desk::new();
            let setup = setup("settings-d9");
            let exe = setup.root.0.join("Apps").join("Tool").join("tool.exe");
            probe_copy(&exe);
            make_lnk(&setup.start_menu.join("Tool.lnk"), &exe, "", None);
            let l = setup.start_test_build();
            let _evidence = Evidence::new("settings_d9_activating_it_hides_the_input_window_history_and_prompt", &setup, &l);
            copy_text("settings d9 seed");
            let hwnd = open_settings(&l, &setup);
            l.summon();
            front_hides(&l, hwnd, "the input window");
            l.history();
            front_hides(&l, hwnd, "the history");
            l.summon();
            let s = l.search("tool");
            let selected = match &s.pick {
                Some((list, i)) if list == "row" => s.rows.get(*i).map(|r| r.name.as_str()),
                _ => None,
            };
            assert_eq!(selected, Some("Tool"), "the selected pick is the Tool row: {:?}, {:?}", s.pick, s.names());
            l.choose("添加别名…");
            let mut prompt = HWND::default();
            assert!(
                wait_until(WAIT, || {
                    prompt = own_prompt(&l).unwrap_or_default();
                    !prompt.is_invalid() && foreground() == prompt
                }),
                "this launcher's alias prompt in front"
            );
            let front = send_front(&l, "with the prompt");
            assert!(
                wait_until(WAIT, || !windows_of_process(ft_launcher_win::dialogs::PROMPT_CLASS, l.pid()).contains(&prompt)),
                "this launcher's prompt was cancelled; Front returned {front}; {}",
                desk_line(l.hwnd, l.pid())
            );
            assert!(wait_until(WAIT, || !l.shown()), "the input window hid after the prompt; {}", desk_line(l.hwnd, l.pid()));
            assert!(wait_until(WAIT, || foreground() == hwnd), "the settings window in front; {}", desk_line(l.hwnd, l.pid()));
            d9_outcome_holds(&l, hwnd, "with the prompt", front);
            l.quit();
        }

        /// 1.6 and Q6: Esc does not close; Alt+F4 and the close command end only the window; the program and its
        /// hotkey stay.
        #[test]
        fn settings_esc_alt_f4_and_close_end_only_the_window() {
            let _one = serial();
            let _desk = Desk::new();
            let setup = setup("settings-close");
            let mut l = setup.start_test_build();
            let _evidence = Evidence::new("settings_esc_alt_f4_and_close_end_only_the_window", &setup, &l);
            let hwnd = open_settings(&l, &setup);
            press(VK_ESCAPE);
            std::thread::sleep(Duration::from_millis(300));
            assert!(is_shown(hwnd) && foreground() == hwnd, "Esc closes nothing");
            chord(VK_MENU, VK_F4);
            assert!(wait_until(WAIT, || live(&l).is_empty()), "Alt+F4 closed the window");
            assert!(l.alive(), "the program runs on");
            l.summon();
            l.wait("an empty input: one Esc hides it", |s| s.text.is_empty());
            press(VK_ESCAPE);
            l.wait_hidden("hidden");
            open_settings(&l, &setup);
            assert_eq!(l.command(WM_TEST_SETTINGS, CLOSE), 1);
            assert!(wait_until(WAIT, || live(&l).is_empty()), "the close command closed the window");
            assert!(l.alive(), "the program runs on");
            l.summon();
            l.quit();
        }

        #[test]
        fn settings_close_with_a_refused_value_stays_open() {
            let _one = serial();
            let _desk = Desk::new();
            let setup = setup("settings-close-refused");
            let l = setup.start_test_build();
            let _evidence = Evidence::new("settings_close_with_a_refused_value_stays_open", &setup, &l);
            let hwnd = open_settings(&l, &setup);
            let bytes = file_text(&setup);
            to_pinned_field(&l, &setup);
            type_text("51");
            query(&l, &setup, "51 typed", |m| line(m, "pinned_text") == "51");
            assert_eq!(l.command(WM_TEST_SETTINGS, CLOSE), 1);
            let m = query(&l, &setup, "the reason shown", |m| refusal(m) == "「51」超出范围，请填 1～50 的整数");
            assert_eq!(m["pinned_text"], "10", "the field shows the value in effect");
            assert!(is_shown(hwnd), "the window stays open");
            assert_eq!(file_text(&setup), bytes);
            assert_eq!(l.command(WM_TEST_SETTINGS, CLOSE), 1);
            assert!(wait_until(WAIT, || live(&l).is_empty()), "a second close closes");
            l.quit();
        }

        /// REQ-406 (5.5 row 1): a hand edit while 固定区显示数量 holds typed text refreshes the other fields and keeps
        /// the typed text; Enter then commits it over the hand edit.
        #[test]
        fn settings_req406_a_hand_edit_while_typing_keeps_the_typed_field() {
            let _one = serial();
            let _desk = Desk::new();
            let setup = setup("settings-req406");
            let l = setup.start_test_build();
            let _evidence = Evidence::new("settings_req406_a_hand_edit_while_typing_keeps_the_typed_field", &setup, &l);
            open_settings(&l, &setup);
            to_pinned_field(&l, &setup);
            type_text("20");
            query(&l, &setup, "typed", |m| line(m, "pinned_text") == "20");
            let edited = Settings { show_recents: !setup.settings.show_recents, ..setup.settings.clone() };
            std::fs::write(setup.data.join(SETTINGS_FILE), encode_settings(&edited)).unwrap();
            let want = edited.show_recents.to_string();
            let m = query(&l, &setup, "the hand edit shown", |m| line(m, "show_recents") == want);
            assert_eq!(m["pinned_text"], "20", "the typed text stays");
            press(VK_RETURN);
            assert!(
                wait_until(WAIT, || file_settings(&setup).is_some_and(|s| s.pinned_limit == 20 && s.show_recents == edited.show_recents)),
                "the commit landed over the hand edit: {}",
                file_text(&setup)
            );
            l.quit();
        }

        /// 5.5 row 4: a hand edit that makes settings.json unusable; the next commit keeps it under another name and
        /// says so.
        #[test]
        fn settings_an_unusable_file_is_kept_at_the_next_commit() {
            let _one = serial();
            let _desk = Desk::new();
            let setup = setup("settings-unusable");
            let l = setup.start_test_build();
            let _evidence = Evidence::new("settings_an_unusable_file_is_kept_at_the_next_commit", &setup, &l);
            open_settings(&l, &setup);
            // The watcher's record of an unusable launcher settings file: after the time, its line starts so; the other
            // groups' lines start with their own names.
            let seen = |l: &Launcher| {
                let text = l.log_text();
                text.lines().filter(|t| t.split_once(' ').is_some_and(|(_, r)| r.starts_with("settings file changed but could not be used"))).count()
            };
            let before = seen(&l);
            let bad = "这不是设置 {";
            std::fs::write(setup.data.join(SETTINGS_FILE), bad).unwrap();
            assert!(wait_until(WAIT, || seen(&l) > before), "the launcher saw the unusable file\n{}", l.log_text());
            to_pinned_field(&l, &setup);
            type_text("9");
            press(VK_RETURN);
            let s = l.wait("the kept-file notice", |s| s.notice.as_deref().is_some_and(|n| n.contains("设置文件的内容无法使用")));
            let notice = s.notice.unwrap();
            let names: Vec<String> = kept(&setup.data).into_iter().filter(|n| n.starts_with("settings.json.unreadable-")).collect();
            assert_eq!(names.len(), 1, "one kept file: {names:?}");
            assert_eq!(std::fs::read_to_string(setup.data.join(&names[0])).unwrap(), bad, "the kept file holds the bad bytes");
            assert_eq!(file_settings(&setup).map(|s| s.pinned_limit), Some(9), "settings.json holds the saved replacement: {}", file_text(&setup));
            let want = ft_prefs_core::notice::kept_notice(ft_prefs_core::groups::Holder::Group(Group::Launcher), &names[0], false, true);
            assert!(notice.contains(&want), "the notice for a saved replacement: {notice:?}, want {want:?}");
            l.quit();
        }

        /// Replaces the launcher's drawing factory through the test build's command (K-431's seam, which calls 01's own
        /// `Renderer::release_at_history_hide`): the software rasteriser's per-worker scratch goes with it. A positive
        /// answer means the factory is a new object afterwards. Fails the test, saying only what is known, when the
        /// send failed or timed out, when the launcher had no renderer, or when the factory was not replaced. Returns
        /// the time the launcher reported for the replacement and the send's round trip.
        fn release_renderer(l: &Launcher, what: &str) -> (Duration, Duration) {
            use ft_launcher_win::memprobe::{RELEASE_FACTORY_KEPT, RELEASE_NO_RENDERER, WM_RENDERER_RELEASE};
            let started = Instant::now();
            let (out, _) = send_checked(l, WM_RENDERER_RELEASE, 0, &format!("K-431 {what}: the drawing factory's replacement command's send"));
            let round = started.elapsed();
            let answer = out as isize;
            assert!(answer != RELEASE_NO_RENDERER, "K-431 {what}: the drawing factory was not replaced: the launcher had no renderer (answer {answer})");
            assert!(
                answer != RELEASE_FACTORY_KEPT,
                "K-431 {what}: the drawing factory was not replaced: it was the same object after the release, the old one kept (answer {answer}; the launcher's log has the renderer's error)"
            );
            assert!(answer > 0, "K-431 {what}: the replacement command answered {answer}, an answer it never gives");
            (Duration::from_micros(answer as u64 - 1), round)
        }

        /// The test build's memory probe report: heaps, blocks outside them, stacks, images, threads and modules, and
        /// when the accepted attempt's send began (the reading's time). Each attempt removes the last report, checks
        /// that it is gone and sends with the send itself checked, so a report there afterwards was written by that
        /// send: a report that was not rewritten is never read as a new reading. 02's probe answers 1 whether or not
        /// it wrote, and discards a write's error. Another program briefly holding the file can leave the removal
        /// pending and the write failing, so a failed step (removal, absence, a missing, unreadable or incomplete
        /// report) is printed and the attempt repeated, up to four attempts 30 ms apart; then the test fails, naming
        /// the reading and the last failed step. Why a write failed is not known to the test. A failed send fails at
        /// once.
        fn mem_report(l: &Launcher, setup: &Setup, what: &str) -> (String, Instant) {
            const ATTEMPTS: u32 = 4;
            const PAUSE: Duration = Duration::from_millis(30);
            let file = setup.data.join("memprobe.txt");
            let mut failed = String::new();
            for attempt in 1..=ATTEMPTS {
                if attempt > 1 {
                    eprintln!("K-431 {what}: attempt {} of {ATTEMPTS} for the report failed: {failed}; again in {} ms", attempt - 1, PAUSE.as_millis());
                    std::thread::sleep(PAUSE);
                }
                match std::fs::remove_file(&file) {
                    Ok(()) => {}
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                    Err(e) => {
                        failed = format!("the last report could not be removed ({e})");
                        continue;
                    }
                }
                if file.exists() {
                    failed = "the last report is still there after its removal".to_string();
                    continue;
                }
                let sent = Instant::now();
                let (out, _) = send_checked(l, ft_launcher_win::memprobe::WM_MEMPROBE, 0, &format!("K-431 {what}: the memory probe's send"));
                match std::fs::read_to_string(&file).map_err(|e| e.to_string()).and_then(|r| report_whole(&r).map(|()| r)) {
                    Ok(report) => {
                        if attempt > 1 {
                            eprintln!("K-431 {what}: the report of attempt {attempt} accepted; the reading's time is that attempt's");
                        }
                        return (report, sent);
                    }
                    Err(why) => failed = format!("no new whole report after the probe's send (answer {}): {why}", out as isize),
                }
            }
            panic!("K-431 {what}: no new whole report in {ATTEMPTS} attempts {} ms apart; the last: {failed} (why a write failed is not known to the test)", PAUSE.as_millis())
        }

        /// Whether a report is whole: it ends with a whole line, starts with the private row, and its last row before
        /// the module rows is the `mapped` row, which the probe writes after every row the test reads. A report cut
        /// off between two module rows passes; the module list is a diagnostic only.
        fn report_whole(report: &str) -> Result<(), String> {
            if !report.ends_with('\n') {
                return Err(format!("the report does not end with a whole line ({} bytes)", report.len()));
            }
            if !report.starts_with("private ") {
                return Err("the report's first row is not the private row".to_string());
            }
            match report.lines().rev().find(|l| !l.starts_with("module ")) {
                Some(l) if l.starts_with("mapped ") => Ok(()),
                Some(l) => Err(format!("the report's last row before the modules is not the mapped row: {l:?}")),
                None => Err("the report has no mapped row".to_string()),
            }
        }

        /// The private bytes of a report (the probe's `private <before> <after>` row; the figure is `after`, read when
        /// the probe has walked the process), or why they are unavailable. The probe writes 0 when
        /// `GetProcessMemoryInfo` fails, and a running process always has private bytes, so 0 is unavailable too.
        fn private_of(report: &str) -> Result<usize, String> {
            let Some(row) = report.lines().find_map(|l| l.strip_prefix("private ")) else { return Err("the report has no private row".to_string()) };
            match row.split(' ').nth(1).map(str::parse::<usize>) {
                Some(Ok(0)) => Err("private 0: the probe could not read the process's memory counters".to_string()),
                Some(Ok(n)) => Ok(n),
                _ => Err(format!("the private row is unreadable: {row:?}")),
            }
        }

        /// A report in one line: the private bytes, the heaps' committed total, the blocks outside the heaps (their
        /// total, and those of 1 MB or more, the largest first), the threads' stacks, the images' writable pages,
        /// threads and modules.
        fn digest(report: &str) -> String {
            let field = |l: &str, key: &str| l.split(' ').find_map(|f| f.strip_prefix(key)).and_then(|v| v.parse::<usize>().ok());
            let rows: Vec<&str> = report.lines().filter(|l| l.starts_with("heap ")).collect();
            let heaps: Result<usize, String> = if rows.is_empty() {
                Err("the report lists no heap".to_string())
            } else {
                rows.iter().map(|l| field(l, "committed_regions=").ok_or_else(|| format!("a heap row without its committed size: {l:?}"))).sum()
            };
            let mut others: Vec<usize> = report.lines().filter_map(|l| l.strip_prefix("other ")).filter_map(|l| l.split(' ').nth(1)?.parse().ok()).collect();
            others.sort_unstable_by(|a, b| b.cmp(a));
            let stacks: Vec<usize> = report.lines().filter_map(|l| l.strip_prefix("stack ")).filter_map(|l| l.split(' ').nth(1)?.parse().ok()).collect();
            let large: Vec<usize> = others.iter().copied().filter(|b| *b >= 1 << 20).collect();
            let images: usize = report.lines().filter_map(|l| l.strip_prefix("image ")).filter_map(|l| l.split(' ').next()?.parse::<usize>().ok()).sum();
            let modules = report.lines().filter(|l| l.starts_with("module ")).count();
            let modules: Result<usize, String> = if modules == 0 { Err("the report lists no module".to_string()) } else { Ok(modules) };
            format!(
                "private {}; heaps {}; outside the heaps {} in {} blocks, of 1 MB or more {large:?}; stacks {} in {}; images {images}; threads {}; modules {}",
                figure(&private_of(report)),
                figure(&heaps),
                others.iter().sum::<usize>(),
                others.len(),
                stacks.iter().sum::<usize>(),
                stacks.len(),
                figure(&threads_of(report)),
                figure(&modules)
            )
        }

        /// The file names of the modules a report lists.
        fn modules_of(report: &str) -> BTreeSet<String> {
            report.lines().filter_map(|l| l.strip_prefix("module ")).map(|m| m.rsplit(['\\', '/']).next().unwrap_or(m).to_lowercase()).collect()
        }

        /// Saves a K-431 report under [`GATE`] and prints its digest. A report that could not be saved is added to
        /// `unsaved`, with the error, for the summary.
        fn keep_report(run: &str, label: &str, report: &str, unsaved: &mut Vec<String>) {
            let to = Path::new(GATE).join(format!("k431-{run}-{label}.txt"));
            let _ = std::fs::create_dir_all(GATE);
            let saved = match std::fs::write(&to, report) {
                Ok(()) => to.display().to_string(),
                Err(e) => {
                    unsaved.push(format!("{label} ({e})"));
                    format!("not saved ({e})")
                }
            };
            eprintln!("K-431 {label}: {}; report {saved}", digest(report));
        }

        /// A figure as printed: its value, or `unavailable` with the reason the report gives.
        fn figure<T: std::fmt::Display>(f: &Result<T, String>) -> String {
            f.as_ref().map_or_else(|why| format!("unavailable ({why})"), ToString::to_string)
        }

        /// Waits, up to [`WAIT`], until the launcher's window has no update region left, so painting the frame showing
        /// what the state file reports has begun (`BeginPaint` validates the region before the frame is drawn, so this
        /// does not prove it was drawn); prints what it saw and fails nothing. The state file is written when an
        /// event is handled, before the window paints, and records no drawn frame of these lines. `GetUpdateRect`
        /// reads another thread's window as well (checked on the private station across threads; across processes it
        /// is not checked).
        fn frame_drawn(l: &Launcher, what: &str) {
            let started = Instant::now();
            // SAFETY: a plain query on the launcher's window; with no rectangle and no erase, nothing is sent to it.
            let drawn = wait_until(WAIT, || !unsafe { GetUpdateRect(l.hwnd, None, false) }.as_bool());
            eprintln!(
                "K-431 {what}: {} after {} ms",
                if drawn { "no update region left, its painting has begun" } else { "an update region still pending at the bound" },
                started.elapsed().as_millis()
            );
        }

        /// The count and total bytes of a report's heap blocks of one size (`hblock <size> <count> <bytes>`). The
        /// blocks are counted in the default heap only, so they are known only when the report lists that heap as
        /// walked; with no row for the size, it then has none. Otherwise the figure is unavailable, and the reason
        /// quotes the heap's row (`default=1 walked=0`).
        fn bucket_of(report: &str, size: usize) -> Result<(usize, usize), String> {
            let default = report.lines().filter(|l| l.starts_with("heap ")).find(|l| l.split(' ').any(|f| f == "default=1"));
            let Some(default) = default else { return Err("the report lists no default heap".to_string()) };
            if !default.split(' ').any(|f| f == "walked=1") {
                let flags: Vec<&str> = default.split(' ').filter(|f| f.starts_with("default=") || f.starts_with("walked=")).collect();
                return Err(format!("the default heap was not walked: {}", flags.join(" ")));
            }
            Ok(report
                .lines()
                .filter_map(|l| l.strip_prefix("hblock "))
                .map(|l| l.split(' ').filter_map(|f| f.parse::<usize>().ok()).collect::<Vec<_>>())
                .find(|f| f.len() == 3 && f[0] == size)
                .map_or((0, 0), |f| (f[1], f[2])))
        }

        /// A report's largest heap block size, with its count and total bytes.
        fn largest_bucket(report: &str) -> (usize, usize, usize) {
            report
                .lines()
                .filter_map(|l| l.strip_prefix("hblock "))
                .map(|l| l.split(' ').filter_map(|f| f.parse::<usize>().ok()).collect::<Vec<_>>())
                .filter(|f| f.len() == 3)
                .map(|f| (f[0], f[1], f[2]))
                .max()
                .unwrap_or_default()
        }

        /// A report's blocks outside the heaps, by base address.
        fn others_of(report: &str) -> BTreeMap<String, usize> {
            report
                .lines()
                .filter_map(|l| l.strip_prefix("other "))
                .filter_map(|l| {
                    let mut f = l.split(' ');
                    Some((f.next()?.to_string(), f.next()?.parse().ok()?))
                })
                .collect()
        }

        /// A report's thread count. The probe runs on one of the launcher's threads, so a count of 0 means the
        /// report's thread list is empty, not that there were none; that, a missing row and an unreadable one make the
        /// figure unavailable.
        fn threads_of(report: &str) -> Result<usize, String> {
            let Some(row) = report.lines().find_map(|l| l.strip_prefix("threads ")) else { return Err("the report has no threads row".to_string()) };
            match row.parse::<usize>() {
                Ok(0) => Err("threads 0: the report's thread list is empty".to_string()),
                Ok(n) => Ok(n),
                Err(_) => Err(format!("the threads row is unreadable: {row:?}")),
            }
        }

        /// The launcher's GDI and USER object counts.
        fn gui_objects(l: &Launcher) -> (u32, u32) {
            // SAFETY: a query handle on the launcher's process, closed here.
            unsafe {
                let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, l.pid()).expect("the launcher's process");
                let counts = (GetGuiResources(h, GR_GDIOBJECTS), GetGuiResources(h, GR_USEROBJECTS));
                let _ = CloseHandle(h);
                counts
            }
        }

        /// K-431 (section 9): after browsing every page and closing, the private bytes fall back within the declared
        /// 10 s. Every point is read twice (the owner's ruling after the stopped gate). Each reading is the probe's
        /// private bytes (the commit charge, `PrivateUsage`), printed and saved. The first reading is the process at
        /// that time, asserted against 50 MiB only. The second follows after the input window's drawing factory is
        /// replaced through the test build's command: that lets go of the software rasteriser's per-worker text
        /// scratch, whose number changes frame by frame with no bound found (`docs/02-clipboard/design.md:211-230`,
        /// design.md section 4). It is compared with the reference after the query read the same way, at most 4 MiB
        /// above it.
        ///
        /// The reference is taken after the open's own warm-up: the query `shezhi` shown and drawn, cleared, hidden
        /// as a user would, 6.5 s; in this setup it shows action lines only. Its first reading is checked against
        /// 50 MiB like every later first reading. The empty baseline before it and the open window (`2-open`) are
        /// printed only: the baseline was below the reference in every run, and the scenario bounds the window
        /// once it is closed, not while it is open. Four samples follow the first close, the first at 10 s and then
        /// about 1.2 s apart; the window is then opened and closed until there have been five cycles, each read as long
        /// after its close as sample one was. The 10 s fall-back is judged on the first reading's time; the second is
        /// later by the delay printed per reading, measured from the first report's return to the second's.
        ///
        /// What each first reading is: sample 1's and each later cycle's are the process as the close leaves it.
        /// Samples 2 to 4 follow the previous sample's replacement with no frame between, so their factory is cold and
        /// holds no scratch; they are labelled so. This order keeps two readings at every point, as ruled: no order
        /// gives both four untouched samples and four immediate second readings.
        ///
        /// Asserted, all collected before the test fails: the limit on the first readings of the reference, the four
        /// samples and cycles 2 to 5; the line on the second readings of the samples and cycles 2 to 5; GDI and USER
        /// after every later cycle no higher than after the first. A pass condition whose figure the report did not
        /// give fails, naming why. A measurement that cannot be made stops the test at once, since nothing after it
        /// could be compared: a send that failed or timed out, a report that was not rewritten, a replacement that the
        /// launcher did not confirm. Printed, never compared: the count of the rasteriser's blocks before and after
        /// each replacement and the time it took; per cycle the private bytes, threads, the region outside the heaps
        /// that the open grew, GDI and USER; a summary from cycle to cycle. The private bytes, heap total, threads,
        /// modules and block counts are printed as unavailable, with the reason, where the report does not give them.
        /// The summary names those of the five cycle records (both readings' private bytes, the first reading's blocks
        /// and threads) and every report that could not be saved. Every report is saved under [`GATE`]. Each reading
        /// prints when its report was asked for and when it was back, and each second reading its delay after the
        /// first's.
        ///
        /// A frame after a replacement: the test cannot see pixels. The rasteriser's blocks come only from a frame with
        /// text, so a later cycle's first reading with none means no evidence that its open drew one after the last
        /// replacement; that is printed as a warning and named in the summary, never a pass condition. A replacement
        /// leaves the factory cold: the next summon's first frame makes the rasteriser's state again (02 measured
        /// about 4 ms more).
        #[test]
        fn k431_after_closing_settings_memory_falls_back() {
            let _one = serial();
            let _desk = Desk::new();
            let setup = setup("k431");
            let l = setup.start_test_build();
            let _evidence = Evidence::new("k431_after_closing_settings_memory_falls_back", &setup, &l);
            let run = {
                let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
                format!("{secs}-{}", std::process::id())
            };
            // The reports that could not be saved, for the summary.
            let mut unsaved: Vec<String> = Vec::new();
            // Every pass condition that failed, all printed before the test fails.
            let mut failures: Vec<String> = Vec::new();
            // The limit, for a first reading, and a pass condition whose figure is unavailable.
            let over_limit = |now: usize, when: &str| (now > K431_LIMIT).then(|| format!("K-431: {now} bytes {when}, over 50 MiB"));
            let missing = |why: &str, when: &str, check: &str| format!("K-431: the private bytes {when} are unavailable ({why}); not checked against {check}");
            l.summon();
            press(VK_ESCAPE);
            l.wait_hidden("hidden");
            std::thread::sleep(Duration::from_millis(6500));
            let (base_report, _) = mem_report(&l, &setup, "1-baseline");
            keep_report(&run, "1-baseline", &base_report, &mut unsaved);
            let base = private_of(&base_report);
            let base_objects = gui_objects(&l);
            // SAFETY: a plain query.
            eprintln!("K-431 the launcher's window DPI {}", unsafe { GetDpiForWindow(l.hwnd) });
            // The open's warm-up: the query every open through 设置 runs, shown and drawn, then hidden as a user would.
            // This setup's index is empty, so `shezhi` shows action lines only (设置 and the web searches): no entry
            // row and no icon request. With text in the input the first Esc only clears it; the second hides. The
            // retention setting (Immediately) keeps no text for the next summon either way.
            l.summon();
            l.search("shezhi");
            let shown = l.wait("the 设置 action line for shezhi", |s| s.text == "shezhi" && s.actions.iter().any(|a| a.kind == "settings"));
            eprintln!(
                "K-431 the query shows lines {:?}: actions {:?}, entry rows {}, index entries {}",
                shown.lines,
                shown.actions.iter().map(|a| a.kind.as_str()).collect::<Vec<_>>(),
                shown.rows.len(),
                shown.entries
            );
            frame_drawn(&l, "the query's frame");
            press(VK_ESCAPE);
            l.wait("the query cleared", |s| s.text.is_empty());
            press(VK_ESCAPE);
            l.wait_hidden("hidden after the query");
            let hidden = Instant::now();
            std::thread::sleep(Duration::from_millis(6500));
            let (query_report, query_sent) = mem_report(&l, &setup, "1b-after-query");
            let query_done = hidden.elapsed();
            eprintln!(
                "K-431 1b-after-query: report at {} ms after the hide, back at {} ms (the reference, first reading)",
                query_sent.duration_since(hidden).as_millis(),
                query_done.as_millis()
            );
            keep_report(&run, "1b-after-query", &query_report, &mut unsaved);
            let after_query = private_of(&query_report);
            eprintln!("K-431 GDI, USER after the query {:?}", gui_objects(&l));
            let reference_when = "at 1b-after-query (the reference, first reading)";
            match &after_query {
                Ok(now) => failures.extend(over_limit(*now, reference_when)),
                Err(why) => failures.push(missing(why, reference_when, "50 MiB")),
            }
            // The second reading of a point: the drawing factory replaced, then a report, timed when the report is
            // back, before anything is printed or saved; printed with the rasteriser's blocks before and after (a
            // diagnostic) and saved under its own label.
            let released = |label: &str, first: &str, unsaved: &mut Vec<String>| {
                let (took, round) = release_renderer(&l, label);
                let (report, _) = mem_report(&l, &setup, label);
                let done = Instant::now();
                eprintln!(
                    "K-431 {label}: the drawing factory replaced in {} us (round trip {} us); diagnostic, not compared: blocks of {K431_BUCKET} bytes {} before, {} after",
                    took.as_micros(),
                    round.as_micros(),
                    figure(&bucket_of(first, K431_BUCKET).map(|b| b.0)),
                    figure(&bucket_of(&report, K431_BUCKET).map(|b| b.0))
                );
                keep_report(&run, label, &report, unsaved);
                (report, done)
            };
            // The line: the reference after the query with its factory replaced the same way, plus 4 MiB.
            let (reference, reference_done) = released("1c-after-query-released", &query_report, &mut unsaved);
            let reference_at = reference_done.duration_since(hidden);
            eprintln!(
                "K-431 1c-after-query-released: report back at {} ms after the hide, {} ms after the first's",
                reference_at.as_millis(),
                reference_at.saturating_sub(query_done).as_millis()
            );
            let line_base = private_of(&reference)
                .unwrap_or_else(|why| panic!("K-431 1c-after-query-released: the reference's private bytes are unavailable ({why}); no second reading could be compared"));
            eprintln!("K-431 the line: 1c-after-query-released {line_base} + 4 MiB = {}", line_base + K431_LINE);
            // A difference between two figures, or unavailable when either is.
            let diff = |now: &Result<usize, String>, then: &Result<usize, String>| match (now, then) {
                (Ok(a), Ok(b)) => format!("{:+}", *a as i64 - *b as i64),
                _ => "unavailable".to_string(),
            };
            let against = |now: &Result<usize, String>| format!("against 1b-after-query {}, against 1-baseline {}", diff(now, &after_query), diff(now, &base));
            // A diagnostic, compared with nothing: the change against the reference with the change in the blocks of
            // K431_BUCKET bytes taken out (their count swings from run to run and cycle to cycle).
            let query_blocks = bucket_of(&query_report, K431_BUCKET);
            let without_blocks = |report: &str| {
                let shown = match (&query_blocks, bucket_of(report, K431_BUCKET), private_of(report), &after_query) {
                    (Ok((then, _)), Ok((now, _)), Ok(private), Ok(reference)) => {
                        let blocks = now as i64 - *then as i64;
                        let rest = private as i64 - *reference as i64 - blocks * K431_BUCKET as i64;
                        format!("{rest:+} ({blocks:+} blocks)")
                    }
                    (Err(why), ..) => format!("unavailable (at 1b-after-query: {why})"),
                    (_, Err(why), ..) => format!("unavailable ({why})"),
                    (_, _, Err(why), _) => format!("unavailable ({why})"),
                    (.., Err(why)) => format!("unavailable (at 1b-after-query: {why})"),
                };
                format!("diagnostic, not compared: against 1b-after-query without the blocks of {K431_BUCKET} bytes {shown}")
            };
            // The line, for a second reading.
            let over_line = |now: usize, when: &str| {
                (now > line_base + K431_LINE)
                    .then(|| format!("K-431: {now} bytes {when}, factory replaced, more than 4 MiB above 1c-after-query-released {line_base}"))
            };
            let second_line = |now: &Result<usize, String>| {
                format!("private {}; against 1c-after-query-released {}", figure(now), diff(now, &Ok(line_base)))
            };
            open_settings(&l, &setup);
            // From 呼出位置, Tab six times to the page list, then Down through every page. The Tab after the Downs
            // lands on 关于's notices box, the last page's first control, only once they are handled, so the close comes
            // after them.
            for _ in 0..6 {
                press(VK_TAB);
            }
            focus_on(&l, &setup, "pages");
            for _ in 0..ft_launcher_win::settings::PageId::ALL.len() {
                press(VK_DOWN);
            }
            press(VK_TAB);
            focus_on(&l, &setup, "notices");
            // Printed only: the open window, which the scenario does not bound.
            let (open_report, _) = mem_report(&l, &setup, "2-open");
            keep_report(&run, "2-open", &open_report, &mut unsaved);
            // The region outside the heaps that the open grew most, followed through every cycle by its base address.
            let region = {
                let before = others_of(&query_report);
                others_of(&open_report)
                    .into_iter()
                    .max_by_key(|(base, size)| *size as i64 - before.get(base).copied().unwrap_or(0) as i64)
                    .map(|(base, _)| base)
                    .unwrap_or_default()
            };
            eprintln!("K-431 the region the open grew: {region}");
            assert_eq!(l.command(WM_TEST_SETTINGS, CLOSE), 1);
            assert!(wait_until(WAIT, || live(&l).is_empty()), "closed");
            let t = Instant::now();
            std::thread::sleep(FALLBACK);
            let mut first_at = Duration::ZERO;
            /// One cycle's figures, for the summary. A figure the report did not give holds the reason.
            struct Cycle {
                k: usize,
                private: Result<usize, String>,
                /// The private bytes of the second reading, after the factory was replaced.
                released: Result<usize, String>,
                blocks: Result<usize, String>,
                threads: Result<usize, String>,
                grown: usize,
                objects: (u32, u32),
            }
            let mut cycles: Vec<Cycle> = Vec::new();
            // The later cycles whose first reading gives no evidence of a text frame after the last replacement.
            let mut no_frame: Vec<String> = Vec::new();
            // Prints one cycle's line from figures already read; nothing here touches the disk.
            let cycle_line = |k: usize, report: &str, objects: (u32, u32), objects_at: Duration, report_at: Duration, report_back: Duration| {
                let private = private_of(report);
                let bucket = bucket_of(report, K431_BUCKET);
                let largest = largest_bucket(report);
                let threads = threads_of(report);
                let grown = others_of(report).get(&region).copied().unwrap_or(0);
                eprintln!(
                    "K-431 cycle {k}: GDI, USER {objects:?} at {} ms after close {k}; report at {} ms, back at {} ms (first reading, as the close leaves it): private {}; {}; \
                     blocks of {K431_BUCKET} bytes: {}; largest block size {} x {} ({} bytes); threads {}; region {region} {grown}; {}",
                    objects_at.as_millis(),
                    report_at.as_millis(),
                    report_back.as_millis(),
                    figure(&private),
                    against(&private),
                    bucket.as_ref().map_or_else(|why| format!("unavailable ({why})"), |(n, bytes)| format!("{n} ({bytes} bytes)")),
                    largest.0,
                    largest.1,
                    largest.2,
                    figure(&threads),
                    without_blocks(report)
                );
                Cycle { k, private, released: Err("not read".to_string()), blocks: bucket.map(|(n, _)| n), threads, grown, objects }
            };
            for k in 1..=4 {
                let sampled = t.elapsed();
                // Cycle 1's GDI and USER counts at its time, before the report; the later cycles read theirs as long
                // after their own close.
                let objects = (k == 1).then(|| {
                    first_at = sampled;
                    (gui_objects(&l), sampled)
                });
                let (report, sent) = mem_report(&l, &setup, &format!("3-sample{k}"));
                let first_done = t.elapsed();
                let report_at = sent.duration_since(t);
                let state = if k == 1 {
                    "first reading, as the close leaves it".to_string()
                } else {
                    format!("first reading, the factory cold since sample {}'s replacement with no frame between", k - 1)
                };
                let now = private_of(&report);
                eprintln!(
                    "K-431 sample {k}, {} ms after closing ({state}; report back at {} ms): private {}; {}; {}",
                    report_at.as_millis(),
                    first_done.as_millis(),
                    figure(&now),
                    against(&now),
                    without_blocks(&report)
                );
                if let Some((objects, objects_at)) = objects {
                    cycles.push(cycle_line(1, &report, objects, objects_at, report_at, first_done));
                }
                keep_report(&run, &format!("3-sample{k}"), &report, &mut unsaved);
                let when = format!("{} ms after closing (sample {k}, {state})", report_at.as_millis());
                match &now {
                    Ok(now) => failures.extend(over_limit(*now, &when)),
                    Err(why) => failures.push(missing(why, &when, "50 MiB")),
                }
                let (second_report, second_done) = released(&format!("3-sample{k}-released"), &report, &mut unsaved);
                let second_at = second_done.duration_since(t);
                let second = private_of(&second_report);
                eprintln!(
                    "K-431 sample {k}, second reading (factory replaced), report back at {} ms, {} ms after the first's: {}",
                    second_at.as_millis(),
                    second_at.saturating_sub(first_done).as_millis(),
                    second_line(&second)
                );
                let when = format!("{} ms after closing (sample {k}, second reading)", second_at.as_millis());
                match &second {
                    Ok(now) => failures.extend(over_line(*now, &when)),
                    Err(why) => failures.push(missing(why, &when, "the line")),
                }
                if k == 1 {
                    cycles[0].released = second;
                }
                if k == 4 {
                    let loaded: Vec<String> = modules_of(&report).difference(&modules_of(&base_report)).cloned().collect();
                    let unloaded: Vec<String> = modules_of(&base_report).difference(&modules_of(&report)).cloned().collect();
                    eprintln!("K-431 modules loaded since the baseline {loaded:?}; unloaded {unloaded:?}");
                }
                std::thread::sleep(Duration::from_secs(1));
            }
            let first = cycles[0].objects;
            eprintln!("K-431 GDI, USER: before the first open {base_objects:?}, after the first close {first:?}");
            for k in 2..=K431_CYCLES {
                open_settings(&l, &setup);
                assert_eq!(l.command(WM_TEST_SETTINGS, CLOSE), 1);
                assert!(wait_until(WAIT, || live(&l).is_empty()), "closed in cycle {k}");
                let tk = Instant::now();
                // As long after this close as sample one was after the first: GDI and USER at that time, then the
                // first reading, then the second; each report is saved only after it is timed.
                std::thread::sleep(first_at.saturating_sub(tk.elapsed()));
                let objects_at = tk.elapsed();
                let objects = gui_objects(&l);
                let (report, sent) = mem_report(&l, &setup, &format!("4-cycle{k}"));
                let first_done = tk.elapsed();
                let report_at = sent.duration_since(tk);
                let cycle = cycle_line(k, &report, objects, objects_at, report_at, first_done);
                // The evidence that this cycle's open drew a text frame after the last replacement: the blocks come only
                // from a frame with text. A diagnostic, never a pass condition.
                match &cycle.blocks {
                    Ok(0) => {
                        eprintln!(
                            "K-431 WARNING (diagnostic, not a pass condition): cycle {k}'s first reading holds no blocks of {K431_BUCKET} bytes: \
                             no evidence that a text frame was drawn after the last replacement"
                        );
                        no_frame.push(format!("cycle {k} (no blocks)"));
                    }
                    Err(why) => no_frame.push(format!("cycle {k} (blocks unavailable: {why})")),
                    Ok(_) => {}
                }
                let now = cycle.private.clone();
                cycles.push(cycle);
                keep_report(&run, &format!("4-cycle{k}"), &report, &mut unsaved);
                let when = format!("{} ms after close {k} (cycle {k}, first reading, as the close leaves it)", report_at.as_millis());
                match &now {
                    Ok(now) => failures.extend(over_limit(*now, &when)),
                    Err(why) => failures.push(missing(why, &when, "50 MiB")),
                }
                let (second_report, second_done) = released(&format!("4-cycle{k}-released"), &report, &mut unsaved);
                let second_at = second_done.duration_since(tk);
                let second = private_of(&second_report);
                eprintln!(
                    "K-431 cycle {k}, second reading (factory replaced), report back at {} ms after close {k}, {} ms after the first's: {}",
                    second_at.as_millis(),
                    second_at.saturating_sub(first_done).as_millis(),
                    second_line(&second)
                );
                let when = format!("{} ms after close {k} (cycle {k}, second reading)", second_at.as_millis());
                match &second {
                    Ok(now) => failures.extend(over_line(*now, &when)),
                    Err(why) => failures.push(missing(why, &when, "the line")),
                }
                if let Some(c) = cycles.last_mut() {
                    c.released = second;
                }
                if objects.0 > first.0 || objects.1 > first.1 {
                    failures.push(format!("K-431: cycle {k} added objects: {objects:?} against {first:?} after the first"));
                }
            }
            let summary: Vec<String> = cycles
                .windows(2)
                .map(|w| {
                    let (a, b) = (&w[0], &w[1]);
                    format!(
                        "cycle {} - {}: private {}, factory replaced {}, blocks of {K431_BUCKET} {}, threads {}, region {:+}, GDI {:+}, USER {:+}",
                        b.k,
                        a.k,
                        diff(&b.private, &a.private),
                        diff(&b.released, &a.released),
                        diff(&b.blocks, &a.blocks),
                        diff(&b.threads, &a.threads),
                        b.grown as i64 - a.grown as i64,
                        b.objects.0 as i64 - a.objects.0 as i64,
                        b.objects.1 as i64 - a.objects.1 as i64
                    )
                })
                .collect();
            eprintln!("K-431 summary, each cycle against the one before (printed; the line and the limit are asserted per reading above):\n  {}", summary.join("\n  "));
            let unavailable: Vec<String> = cycles
                .iter()
                .flat_map(|c| {
                    let private = c.private.as_ref().err().map(|why| format!("cycle {} private, first reading ({why})", c.k));
                    let released = c.released.as_ref().err().map(|why| format!("cycle {} private, second reading ({why})", c.k));
                    let blocks = c.blocks.as_ref().err().map(|why| format!("cycle {} blocks of {K431_BUCKET} ({why})", c.k));
                    let threads = c.threads.as_ref().err().map(|why| format!("cycle {} threads ({why})", c.k));
                    [private, released, blocks, threads].into_iter().flatten()
                })
                .collect();
            let named = |v: &[String]| if v.is_empty() { "none".to_string() } else { v.join("; ") };
            eprintln!("K-431 figures unavailable: {}", named(&unavailable));
            eprintln!("K-431 later cycles with no evidence of a text frame after a replacement (diagnostic): {}", named(&no_frame));
            eprintln!("K-431 reports not saved: {}", named(&unsaved));
            assert!(failures.is_empty(), "{}", failures.join("\n"));
            l.quit();
        }

        /// Q6: a quit with typed text and the window open ends the program cleanly, saves nothing, and logs the
        /// field not committed.
        #[test]
        fn settings_quit_with_the_window_open_ends_cleanly() {
            let _one = serial();
            let _desk = Desk::new();
            let setup = setup("settings-quit");
            let mut l = setup.start_test_build();
            let _evidence = Evidence::new("settings_quit_with_the_window_open_ends_cleanly", &setup, &l);
            open_settings(&l, &setup);
            let bytes = file_text(&setup);
            to_pinned_field(&l, &setup);
            type_text("7");
            query(&l, &setup, "typed", |m| line(m, "pinned_text") == "7");
            let pid = l.pid();
            l.command(WM_CLOSE, 0);
            assert_eq!(l.wait_exit(WAIT), Some(0), "the program exits 0");
            assert!(windows_of_process(CLASS, pid).is_empty(), "no window left");
            assert_eq!(file_text(&setup), bytes, "settings.json is unchanged");
            assert!(l.log_text().contains("settings: not committed at close: PinnedLimit"), "{}", l.log_text());
        }

        /// 1.5: the DPI command applies the suggested rectangle, and the controls hold a font at the new DPI; then back
        /// again. The machine's monitor may be at 144, so the first change goes to 96 there and to 144 elsewhere.
        #[test]
        fn settings_dpi_change_applies_the_suggested_rectangle() {
            let _one = serial();
            let _desk = Desk::new();
            let setup = setup("settings-dpi");
            let l = setup.start_test_build();
            let _evidence = Evidence::new("settings_dpi_change_applies_the_suggested_rectangle", &setup, &l);
            let hwnd = open_settings(&l, &setup);
            let m = query(&l, &setup, "the DPI", |m| m.contains_key("dpi"));
            let from: u32 = m["dpi"].parse().unwrap();
            let mut last_rect = m.get("dpi_rect").cloned();
            for to in [if from == 144 { 96 } else { 144 }, from] {
                assert_eq!(l.command(WM_TEST_SETTINGS, DPI | ((to as usize) << 16)), 1);
                let m = query(&l, &setup, &format!("DPI {to}"), |m| line(m, "dpi") == to.to_string() && m.get("dpi_rect") != last_rect.as_ref());
                assert_eq!(m["font_px"], Dpi(to).px(15).to_string(), "the font the controls hold at {to}");
                let r: Vec<i32> = m["dpi_rect"].split('\t').map(|v| v.parse().unwrap()).collect();
                let got = rect_of(hwnd);
                assert_eq!((got.left, got.top, got.right, got.bottom), (r[0], r[1], r[2], r[3]), "at {to}: the window took the suggested rectangle");
                last_rect = m.get("dpi_rect").cloned();
            }
            l.quit();
        }

        /// The visible bounds of a window: its rectangle without the invisible resize borders `GetWindowRect` may
        /// include (`DWMWA_EXTENDED_FRAME_BOUNDS`; not adjusted for DPI, and this process is per-monitor aware).
        fn visible_bounds(hwnd: HWND) -> RECT {
            let mut r = RECT::default();
            // SAFETY: a documented attribute read into a local rectangle of its size.
            unsafe { DwmGetWindowAttribute(hwnd, DWMWA_EXTENDED_FRAME_BOUNDS, &mut r as *mut RECT as *mut _, std::mem::size_of::<RECT>() as u32) }
                .expect("the visible bounds");
            r
        }

        /// The points of a grid `GRID` pixels apart over `r`, its last column and row included, where the top window is
        /// not `window`.
        fn covered_points(window: HWND, r: RECT) -> Vec<(i32, i32)> {
            let xs: Vec<i32> = (r.left..r.right).step_by(GRID).chain([r.right - 1]).collect();
            let ys: Vec<i32> = (r.top..r.bottom).step_by(GRID).chain([r.bottom - 1]).collect();
            let mut covered = Vec::new();
            for &y in &ys {
                for &x in &xs {
                    let at = window_at(x, y);
                    // SAFETY: a plain query.
                    let root = if at.is_invalid() { at } else { unsafe { GetAncestor(at, GA_ROOT) } };
                    if root != window {
                        covered.push((x, y));
                    }
                }
            }
            covered
        }

        /// Fails, saving nothing, when any point of the grid over `r` shows a window other than `window`.
        fn assert_all_its_own(window: HWND, r: RECT, when: &str) {
            let covered = covered_points(window, r);
            assert!(
                covered.is_empty(),
                "{when}: {} points of the settings window's visible bounds show another window, the first at {:?} ({}); nothing is saved",
                covered.len(),
                covered.first(),
                covered.first().map_or(String::new(), |p| describe_window(window_at(p.0, p.1)))
            );
        }

        /// The desk's editor, which is topmost (`ft-probe editor`), hidden while this lives and shown again where it
        /// was, topmost, without activation, when it ends: the kit's desk as the kit made it. Both requests are the
        /// asynchronous forms, posted to the probe's thread, so neither can block the test; each is followed by a
        /// bounded wait for its effect. The guard exists before the hide, so a failure in that wait still restores.
        struct EditorAside(HWND);

        impl EditorAside {
            fn new(editor: HWND) -> EditorAside {
                let aside = EditorAside(editor);
                EDITOR.store(EDITOR_ASIDE, Ordering::SeqCst);
                // SAFETY: hiding the test's own probe window; the request is posted to its thread.
                let started = unsafe { ShowWindowAsync(editor, SW_HIDE) }.as_bool();
                assert!(started, "the desk's editor: the hide request was not posted");
                assert!(wait_until(WAIT, || !is_shown(editor)), "the desk's editor hidden for the capture");
                aside
            }
        }

        impl Drop for EditorAside {
            fn drop(&mut self) {
                // SAFETY: showing the test's own probe window again, topmost, without activating it; the editor's
                // thread is in another process, so SWP_ASYNCWINDOWPOS posts the request there and this does not wait.
                let asked = unsafe {
                    SetWindowPos(self.0, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_ASYNCWINDOWPOS | SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW)
                };
                let back = wait_until(WAIT, || is_shown(self.0));
                EDITOR.store(if back { EDITOR_BACK } else { EDITOR_NOT_BACK }, Ordering::SeqCst);
                if !back {
                    // Possibly while unwinding: printed, never a panic.
                    let request = match &asked {
                        Ok(()) => String::from("was accepted"),
                        Err(e) => format!("failed ({e})"),
                    };
                    let _ = writeln!(std::io::stderr(), "the desk's editor was not shown again within {} ms; the request {request}", WAIT.as_millis());
                }
            }
        }

        /// The settings window's visible bounds, as the screen shows them, saved under the plans folder for the
        /// owner's look review; never committed. The desk's editor is topmost and may overlap the window, so it is
        /// set aside for the capture and put back after. Every point of a dense grid over the bounds must be the
        /// window's, before and after the copy, or nothing is saved.
        #[test]
        fn settings_window_capture_is_saved() {
            let _one = serial();
            let desk = Desk::new();
            let setup = setup("settings-capture");
            let l = setup.start_test_build();
            let _evidence = Evidence::new("settings_window_capture_is_saved", &setup, &l);
            let hwnd = open_settings(&l, &setup);
            let editor_rect = rect_of(desk.editor);
            let aside = EditorAside::new(desk.editor);
            assert_eq!(foreground(), hwnd, "the settings window stays in front with the editor aside; {}", desk_line(l.hwnd, l.pid()));
            std::thread::sleep(Duration::from_millis(300));
            let r = visible_bounds(hwnd);
            let outer = rect_of(hwnd);
            assert!(
                r.left >= outer.left && r.top >= outer.top && r.right <= outer.right && r.bottom <= outer.bottom,
                "the visible bounds {r:?} lie in the window's rectangle {outer:?}"
            );
            let (w, h) = (r.right - r.left, r.bottom - r.top);
            let mut client = RECT::default();
            // SAFETY: a plain query on the launcher's window.
            unsafe { GetClientRect(hwnd, &mut client) }.expect("the client area");
            let inner = RECT { left: 12, top: 40, right: (w - 12).max(13), bottom: (h - 12).max(41) };
            let mut pixels = Vec::new();
            let painted_now = wait_until(WAIT, || {
                assert_all_its_own(hwnd, r, "before the capture");
                pixels = window_pixels(r.left, r.top, w, h);
                assert_all_its_own(hwnd, r, "after the capture");
                painted(&pixels, w, inner)
            });
            assert!(painted_now, "the settings window was painted");
            drop(aside);
            assert!(wait_until(WAIT, || is_shown(desk.editor)), "the desk's editor shown again");
            let back = rect_of(desk.editor);
            assert_eq!(
                (back.left, back.top, back.right, back.bottom),
                (editor_rect.left, editor_rect.top, editor_rect.right, editor_rect.bottom),
                "the desk's editor where it was"
            );
            assert_eq!(foreground(), hwnd, "the settings window still in front; {}", desk_line(l.hwnd, l.pid()));
            let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
            let path = Path::new(CAPTURES).join(format!("settings-window-{secs}-{}.bmp", std::process::id()));
            save_bmp(&path, w, h, &pixels);
            println!(
                "the settings window's visible bounds, {w} x {h} (window {} x {}, client {} x {}), are saved as {}",
                outer.right - outer.left,
                outer.bottom - outer.top,
                client.right,
                client.bottom,
                path.display()
            );
            l.quit();
        }

        /// 04-preferences PR 3: the tray icon, 退出, Alt+F4 and `SC_CLOSE`, autostart and the 常规 page. The tray is
        /// reached through its seam (`WM_TEST_TRAY`, the launcher's own `on_tray`), never through the shell's icon;
        /// the startup entry is the test build's fake file under the data folder, never the machine's. Each
        /// assertion reads an outcome the launcher wrote once a seam command returned, or a window state read from
        /// the window itself; before a key is sent the focus or the foreground it needs has been seen. Nothing waits
        /// to win a race. Where the window is summoned from the tray, whether it is in front is printed, not
        /// asserted: no page grants the owner the foreground after a click on a notification icon (sketch 2.3).
        mod pr3 {
            use super::*;
            use ft_launcher_core::persist::{decode_user_data, USER_DATA_FILE};
            use ft_launcher_win::settings::general::text;
            use ft_launcher_win::startup::RawEntry;
            use ft_launcher_win::windows::core::w;
            use ft_launcher_win::windows::Win32::UI::Input::KeyboardAndMouse::VK_SPACE;
            use ft_launcher_win::windows::Win32::UI::WindowsAndMessaging::{
                GetGUIThreadInfo, GetWindowThreadProcessId, PostMessageW, RegisterWindowMessageW, GUITHREADINFO, GUI_INMENUMODE, GUI_POPUPMENUMODE,
                GUI_SYSTEMMENUMODE, SC_CLOSE, SC_KEYMENU, WM_CANCELMODE, WM_SYSCOMMAND,
            };
            use ft_prefs_core::startup::{command_line, decode_fake, encode_fake, APPROVAL_LEN, DISABLED_TAG, ENABLED_TAG};

            /// The seam's events (sketch 2.5).
            const HOVER: usize = 1;
            const PRESS: usize = 2;
            const SELECT: usize = 3;
            const KEYSELECT: usize = 4;
            const MENU: usize = 5;
            /// The seam's menu items: 10 + the entry's index in the menu, the separator counted.
            const SHOW_INPUT: usize = 10;
            const HISTORY: usize = 11;
            const SETTINGS: usize = 13;
            const QUIT: usize = 14;
            /// `TestCommand::Page(PageId::General)`: 6 with row 0.
            const PAGE_GENERAL: usize = 6;
            const INPUT_CLASS: &str = ft_launcher_win::instance::CLASS;
            const NOTICE_CLASS: &str = "FinalTools.Notice";
            /// A startup entry that names a FinalTools somewhere else.
            const OTHER_EXE: &str = r"C:\ft-desktop-other-place\FinalTools.exe";
            /// 03's 前往 on a folder that does not exist: the one notice a test can raise at will.
            const MISSING: &str = r"C:\ft-desktop-no-such-folder\x";
            const MENU_LABELS: [&str; 4] = ["显示输入窗", "剪贴板历史", "设置", "退出"];
            /// Where a failing PR 3 test's evidence goes: its own folder beside PR 2's [`GATE`], which stays as it is;
            /// outside the repository, never committed.
            const GATE_PR3: &str = "C:/dev/ft-plans/04-preferences/gate-pr3";
            /// The line the tray writes when a nested loop of ours refuses the seam's 退出.
            const QUIT_IGNORED: &str = "tray: Quit ignored, a menu, prompt or dialog of ours is open";

            /// A file under [`GATE_PR3`] for this run: `<what>-<time>-<pid>.<ext>`.
            fn pr3_file(what: &str, ext: &str) -> PathBuf {
                let _ = std::fs::create_dir_all(GATE_PR3);
                let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
                Path::new(GATE_PR3).join(format!("{what}-{secs}-{}.{ext}", std::process::id()))
            }

            /// PR 2's [`super::Evidence`] for this module, saving under [`GATE_PR3`]: made after the launcher starts, it
            /// drops before the launcher and the data folder do; when the test is failing it saves the launcher's log
            /// and its last state file, named by the test, and prints and saves the desk as it stands.
            struct Evidence {
                name: &'static str,
                log: PathBuf,
                state: PathBuf,
                launcher: HWND,
                pid: u32,
            }

            impl Evidence {
                fn new(name: &'static str, setup: &Setup, l: &Launcher) -> Evidence {
                    Evidence { name, log: setup.data.join("launcher.log"), state: setup.state_file(), launcher: l.hwnd, pid: l.pid() }
                }
            }

            impl Drop for Evidence {
                fn drop(&mut self) {
                    if !std::thread::panicking() {
                        return;
                    }
                    // The test is unwinding, so nothing here may panic: every write may fail and a failed one is let
                    // go, and each file is tried on its own.
                    let mut err = std::io::stderr();
                    let desk = desk_line(self.launcher, self.pid);
                    let _ = writeln!(err, "{}: at the failure, {desk}", self.name);
                    for (what, from, ext) in [("launcher-log", &self.log, "log"), ("state", &self.state, "txt")] {
                        let to = pr3_file(&format!("{}-{what}", self.name), ext);
                        let _ = match std::fs::copy(from, &to) {
                            Ok(_) => writeln!(err, "{}: {what} saved as {}", self.name, to.display()),
                            Err(e) => writeln!(err, "{}: {what} not saved ({e})", self.name),
                        };
                    }
                    let to = pr3_file(&format!("{}-desk", self.name), "txt");
                    let _ = match std::fs::write(&to, format!("at the failure, {desk}")) {
                        Ok(()) => writeln!(err, "{}: desk saved as {}", self.name, to.display()),
                        Err(e) => writeln!(err, "{}: desk not saved ({e})", self.name),
                    };
                }
            }

            /// Waits until the launcher's log, read once per attempt, meets `pred`: the log is written by the launcher's
            /// own writer thread, so a line logged before a seam call returned may reach the file a moment after.
            /// The last snapshot read is in the failure message.
            fn wait_log(l: &Launcher, what: &str, pred: impl Fn(&str) -> bool) -> String {
                let mut text = String::new();
                let met = wait_until(WAIT, || {
                    text = l.log_text();
                    pred(&text)
                });
                assert!(met, "{what}\n{text}");
                text
            }

            fn tray_line(l: &Launcher) -> TrayLine {
                l.state().tray.expect("the launcher reports its tray")
            }

            /// Waits until the shell holds the icon: the add is retried while the shell is not ready.
            fn tray_shown(l: &Launcher) -> TrayLine {
                l.wait("the tray icon shown", |s| s.tray.as_ref().is_some_and(|t| t.shown)).tray.unwrap()
            }

            /// A mouse click on the icon with the window shown: the press marks it, the select hides it.
            fn hide_by_click(l: &Launcher, what: &str) {
                assert_eq!(l.tray(PRESS), 1, "{what}: the press");
                assert_eq!(tray_line(l).mark, "shown", "{what}: the press saw the window shown");
                assert_eq!(l.tray(SELECT), 1, "{what}: the select");
                l.wait_hidden(what);
            }

            fn this_exe() -> PathBuf {
                PathBuf::from(env!("CARGO_BIN_EXE_finaltools"))
            }

            fn fake_text(setup: &Setup) -> Option<String> {
                std::fs::read_to_string(setup.startup_fake_path()).ok()
            }

            fn fake(setup: &Setup) -> Option<RawEntry> {
                fake_text(setup).map(|t| decode_fake(&t).expect("the fake decodes"))
            }

            /// Writes the fake as the system would hold it: the command for `exe`, and the approval bytes.
            fn stage(setup: &Setup, exe: Option<&Path>, approved: Option<Vec<u8>>) {
                let raw = RawEntry { command: exe.map(|p| command_line(p).expect("a short path")), approved };
                std::fs::write(setup.startup_fake_path(), encode_fake(&raw)).unwrap();
            }

            /// Twelve approval bytes with this tag: the rule of sketch 5.1.
            fn approval(tag: u8) -> Vec<u8> {
                let mut v = vec![0u8; APPROVAL_LEN];
                v[0] = tag;
                v
            }

            fn write_prefs(setup: &Setup, tray: bool) {
                std::fs::write(setup.data.join(Group::Preferences.file()), format!(r#"{{"v":1,"data":{{"tray":{tray}}}}}"#)).unwrap();
            }

            /// 托盘图标 as `preferences.json` holds it; the default when the file is not there.
            fn prefs_tray(setup: &Setup) -> bool {
                match std::fs::read_to_string(setup.data.join(Group::Preferences.file())) {
                    Ok(t) => match decode(Group::Preferences, &t) {
                        Ok(Value::Preferences(p)) => p.tray,
                        other => panic!("preferences.json does not decode: {other:?}"),
                    },
                    Err(_) => true,
                }
            }

            /// The `settings_autostart` line: the switch, the entry (`this`, `other`, `none` or `error`), its path and
            /// the approval.
            struct Autostart {
                on: bool,
                entry: String,
                exe: String,
                approval: String,
            }

            fn autostart(m: &BTreeMap<String, String>) -> Autostart {
                let f: Vec<&str> = line(m, "autostart").split('\t').collect();
                match f.len() {
                    4 => Autostart { on: f[0] == "on", entry: f[1].to_string(), exe: f[2].to_string(), approval: f[3].to_string() },
                    3 => Autostart { on: f[0] == "on", entry: f[1].to_string(), exe: String::new(), approval: f[2].to_string() },
                    _ => panic!("the autostart line: {f:?}"),
                }
            }

            /// Runs 设置 from a summon as `open_settings` does, but leaves the window on the page it opens on and
            /// asserts that page is 常规 (REQ-403).
            fn open_on_general(l: &Launcher, setup: &Setup) -> HWND {
                l.summon();
                l.search("shezhi");
                press(VK_RETURN);
                let mut hwnd = HWND::default();
                assert!(
                    wait_until(WAIT, || {
                        hwnd = live(l).into_iter().find(|h| is_shown(*h)).unwrap_or_default();
                        !hwnd.is_invalid() && foreground() == hwnd && !l.shown()
                    }),
                    "the settings window in front and the input window hidden\n{}\n{}",
                    desk_line(l.hwnd, l.pid()),
                    desk_report()
                );
                let lines = query(l, setup, "the settings window's state", |m| m.contains_key("hwnd"));
                assert_eq!(lines["hwnd"], (hwnd.0 as usize).to_string());
                assert_eq!(lines["page"], "常规", "the window opens on 常规");
                hwnd
            }

            /// Leaves 常规 for 输入窗 and comes back, which reads the startup entry again (REQ-410); the lines after.
            fn reread_general(l: &Launcher, setup: &Setup) -> BTreeMap<String, String> {
                assert_eq!(l.command(WM_TEST_SETTINGS, PAGE_LAUNCHER), 1);
                query(l, setup, "输入窗 shown", |m| line(m, "page") == "输入窗");
                assert_eq!(l.command(WM_TEST_SETTINGS, PAGE_GENERAL), 1);
                query(l, setup, "常规 shown again", |m| line(m, "page") == "常规" && m.contains_key("autostart"))
            }

            /// The UI thread of `hwnd` is in a menu, as the system reports it.
            fn in_menu(hwnd: HWND) -> bool {
                let mut info = GUITHREADINFO { cbSize: std::mem::size_of::<GUITHREADINFO>() as u32, ..Default::default() };
                // SAFETY: the structure is sized as the page requires; a query on a thread of a process this test started.
                let ok = unsafe { GetGUIThreadInfo(GetWindowThreadProcessId(hwnd, None), &mut info) }.is_ok();
                ok && (info.flags & (GUI_INMENUMODE | GUI_POPUPMENUMODE | GUI_SYSTEMMENUMODE)).0 != 0
            }

            /// Types `quit` and checks 退出 is the first pick (REQ-407's Latin names).
            fn quit_first(l: &Launcher) {
                let s = l.search("quit");
                let kinds: Vec<&str> = s.actions.iter().map(|a| a.kind.as_str()).collect();
                assert_eq!(kinds.first().copied(), Some("quit"), "退出 first: {kinds:?}");
                assert_eq!(s.pick, Some(("action".to_string(), 0)), "the first line selected");
            }

            /// No window of the process is left: input, notice or settings. Every caller runs it after the process
            /// has ended, where it holds for any ended process: it shows the exit, not that the close path destroyed
            /// each window itself.
            fn no_windows_left(pid: u32) {
                for class in [INPUT_CLASS, NOTICE_CLASS, CLASS] {
                    assert!(windows_of_process(class, pid).is_empty(), "a {class} window is left");
                }
            }

            /// 1.4, 2.3: the icon is there at start; a click hides the shown window with its text kept, a click with
            /// no mark shows it, and the keyboard's select shows it whatever the mark says.
            /// Writes: the launcher, at each seam call's return. Reads: the `tray` line and the window's own state.
            #[test]
            fn tray_is_shown_at_start_and_select_toggles_the_input_window() {
                let _one = serial();
                let _desk = Desk::new();
                // The default retention: the text must survive a hide.
                let setup = Setup::new("tray-toggle");
                let l = setup.start_test_build();
                let _evidence = Evidence::new("tray_is_shown_at_start_and_select_toggles_the_input_window", &setup, &l);
                let t = tray_shown(&l);
                assert_eq!((t.resyncs, t.fails, t.mark.as_str()), (0, 0, "none"), "{t:?}");
                l.summon();
                l.search("ab");
                hide_by_click(&l, "the click hid the window");
                let s = l.state();
                assert_eq!(s.text, "ab", "the text is kept (REQ-411)");
                assert_eq!(s.tray.unwrap().mark, "none", "the select consumed the mark");
                // A select with no mark acts on the state now: hidden, so it shows.
                assert_eq!(l.tray(SELECT), 1);
                l.wait_shown("the select showed the window", |s| s.text == "ab");
                println!("after the tray's summon the window is in front: {}", front_is(l.hwnd));
                hide_by_click(&l, "hidden again");
                // The keyboard's select ignores the mark (here: a press that saw it hidden) and acts on the state now.
                assert_eq!(l.tray(PRESS), 1);
                assert_eq!(tray_line(&l).mark, "hidden");
                assert_eq!(l.tray(KEYSELECT), 1);
                l.wait_shown("the keyboard select showed the window", |_| true);
                assert_eq!(tray_line(&l).mark, "none");
                l.quit();
            }

            /// 2.3: the select acts on what the press saw, not on the state now; a hover between them changes nothing;
            /// a select without a press acts on the state now.
            /// Writes: the launcher at each seam return. Reads: `mark` and the window's own state right after the
            /// synchronous seam call.
            #[test]
            fn a_select_after_a_press_acts_on_the_state_at_the_press() {
                let _one = serial();
                let _desk = Desk::new();
                let setup = setup("tray-mark");
                let l = setup.start_test_build();
                let _evidence = Evidence::new("a_select_after_a_press_acts_on_the_state_at_the_press", &setup, &l);
                tray_shown(&l);
                l.summon();
                assert_eq!(l.tray(PRESS), 1);
                assert_eq!(tray_line(&l).mark, "shown");
                assert_eq!(l.tray(HOVER), 1);
                assert_eq!(tray_line(&l).mark, "shown", "a hover never replaces the mark");
                // The window hides by Esc meanwhile, as a deactivation would hide it before the select arrives.
                press(VK_ESCAPE);
                l.wait_hidden("Esc hid the window");
                assert_eq!(l.tray(SELECT), 1);
                // The seam is synchronous: once it returned, the select's action has run. It hid, which was nothing.
                assert!(!l.shown(), "the select acted on the state at the press (shown): it hid, it did not summon");
                assert_eq!(tray_line(&l).mark, "none");
                assert_eq!(l.tray(SELECT), 1);
                l.wait_shown("a select with no mark shows the hidden window", |_| true);
                assert_eq!(tray_line(&l).mark, "none");
                l.quit();
            }

            /// 2.1, 2.4: the four items in order; each runs through the seam; 设置 twice gives one window and logs `Up`
            /// both times; with the summon gate shut the tray's shows still show (REQ-423).
            /// Writes: the launcher at each seam return (`tray_menu`), the settings window on `QUERY`. Reads: the
            /// state lines, the windows' own state, the log.
            #[test]
            fn tray_menu_items_in_order_and_each_runs() {
                let _one = serial();
                let _desk = Desk::new();
                let setup = setup("tray-menu");
                let l = setup.start_test_build();
                let _evidence = Evidence::new("tray_menu_items_in_order_and_each_runs", &setup, &l);
                tray_shown(&l);
                assert_eq!(l.tray(MENU), 1);
                let labels: Vec<String> = MENU_LABELS.iter().map(|s| s.to_string()).collect();
                assert_eq!(l.state().tray_menu, Some(labels), "the menu's items in order");
                assert!(!l.shown(), "the seam's menu shows nothing by itself");
                assert_eq!(l.tray(SHOW_INPUT), 1);
                l.wait_shown("显示输入窗", |s| s.mode == "launcher");
                println!("after 显示输入窗 the window is in front: {}", front_is(l.hwnd));
                hide_by_click(&l, "hidden after 显示输入窗");
                assert_eq!(l.tray(HISTORY), 1);
                l.wait_shown("剪贴板历史", |s| s.mode == "history");
                hide_by_click(&l, "hidden after 剪贴板历史");
                assert_eq!(l.tray(SETTINGS), 1);
                let mut hwnd = HWND::default();
                assert!(
                    wait_until(WAIT, || {
                        hwnd = live(&l).into_iter().find(|h| is_shown(*h)).unwrap_or_default();
                        !hwnd.is_invalid()
                    }),
                    "the settings window shown; {}",
                    desk_line(l.hwnd, l.pid())
                );
                assert!(!l.shown(), "the input surface is hidden under the settings window");
                let m = query(&l, &setup, "the settings window's state", |m| m.contains_key("hwnd"));
                assert_eq!(m["hwnd"], (hwnd.0 as usize).to_string());
                assert_eq!(m["page"], "常规");
                println!("after 设置 from the tray the settings window is in front: {}", front_is(hwnd));
                assert_eq!(l.tray(SETTINGS), 1);
                let m = query(&l, &setup, "the settings window's state again", |m| m.contains_key("hwnd"));
                assert_eq!(m["hwnd"], (hwnd.0 as usize).to_string(), "the same window");
                assert_eq!(live(&l).into_iter().filter(|h| is_shown(*h)).count(), 1, "one settings window");
                assert!(!l.shown());
                wait_log(&l, "settings (tray): Up logged twice", |t| t.matches("settings (tray): Up").count() == 2);
                // The summon gate shut (the do-not-disturb case): the tray asks no gate.
                std::fs::write(&setup.gate, "").unwrap();
                assert_eq!(l.tray(SHOW_INPUT), 1);
                l.wait_shown("显示输入窗 with the gate shut", |s| s.mode == "launcher");
                hide_by_click(&l, "hidden with the gate shut");
                assert_eq!(l.tray(HISTORY), 1);
                l.wait_shown("剪贴板历史 with the gate shut", |s| s.mode == "history");
                hide_by_click(&l, "hidden again with the gate shut");
                let _ = std::fs::remove_file(&setup.gate);
                l.quit();
            }

            /// 3.3, K-432: 退出 from the menu ends the process with 0. Also shown: the chord is free once the process
            /// has ended. Not shown: who freed it; the close path's `UnregisterHotKey` and the end of the process
            /// cannot be told apart from here, so the name claims the exit only.
            /// Writes: the process's exit. Reads: the exit code, the window list by pid, a registration in this
            /// process.
            #[test]
            fn tray_quit_from_the_menu_ends_the_process() {
                let _one = serial();
                let setup = setup("tray-quit");
                let mut l = setup.start_test_build();
                let _evidence = Evidence::new("tray_quit_from_the_menu_ends_the_process", &setup, &l);
                tray_shown(&l);
                let pid = l.pid();
                assert!(!register_chord_now(), "the launcher holds the chord while it runs");
                assert_eq!(l.tray(QUIT), 1);
                assert_eq!(l.wait_exit(WAIT), Some(0), "exit 0");
                no_windows_left(pid);
                assert!(register_chord_now(), "the chord is free after the exit (K-432), whichever freed it");
                assert!(l.log_text().contains("quit: asked"), "{}", l.log_text());
            }

            /// 3.1, 3.2: `quit` picks 退出 first; Enter ends the process with 0, and the quit is not remembered.
            /// Writes: the process's exit, `userdata.json` by the store before the close. Reads: the exit code, the
            /// file, which must be there and decode: a quit that saved nothing fails.
            #[test]
            fn quit_typed_ends_the_process() {
                let _one = serial();
                let _desk = Desk::new();
                let setup = setup("quit-typed");
                let mut l = setup.start_test_build();
                let _evidence = Evidence::new("quit_typed_ends_the_process", &setup, &l);
                l.summon();
                quit_first(&l);
                let pid = l.pid();
                press(VK_RETURN);
                assert_eq!(l.wait_exit(WAIT), Some(0), "exit 0");
                no_windows_left(pid);
                let text = std::fs::read_to_string(setup.data.join(USER_DATA_FILE)).expect("userdata.json is written before the close");
                let u = decode_user_data(&text).expect("userdata.json decodes");
                assert!(!u.recents.iter().any(|k| k.as_str().ends_with("|quit")), "no recent for 退出: {:?}", u.recents);
                assert!(!u.history.by_query.contains_key("quit"), "nothing learned for `quit`");
            }

            /// 3.3: a typed quit with a settings field left: the summon takes the focus from the field, which commits
            /// it, and the quit keeps it.
            /// Writes: the settings window on `QUERY`, the store to `settings.json`. Reads: the lines, the file.
            #[test]
            fn quit_typed_with_settings_open_commits_the_left_field() {
                let _one = serial();
                let _desk = Desk::new();
                let setup = setup("quit-commit");
                let mut l = setup.start_test_build();
                let _evidence = Evidence::new("quit_typed_with_settings_open_commits_the_left_field", &setup, &l);
                open_settings(&l, &setup);
                to_pinned_field(&l, &setup);
                type_text("7");
                query(&l, &setup, "typed", |m| line(m, "pinned_text") == "7");
                l.summon();
                assert!(wait_until(WAIT, || file_settings(&setup).is_some_and(|s| s.pinned_limit == 7)), "the left field is committed when the focus goes");
                quit_first(&l);
                let pid = l.pid();
                press(VK_RETURN);
                assert_eq!(l.wait_exit(WAIT), Some(0), "exit 0");
                no_windows_left(pid);
                assert_eq!(file_settings(&setup).map(|s| s.pinned_limit), Some(7), "settings.json holds 7");
            }

            /// 3.3: 退出 through the seam with a field still focused drops the text with one log line; the real menu's
            /// focus transfer is the owner's hand check.
            /// Writes: the process's exit, the log. Reads: the exit code, `settings.json`, the log.
            #[test]
            fn quit_from_the_tray_with_a_focused_field_drops_it() {
                let _one = serial();
                let _desk = Desk::new();
                let setup = setup("tray-quit-field");
                let mut l = setup.start_test_build();
                let _evidence = Evidence::new("quit_from_the_tray_with_a_focused_field_drops_it", &setup, &l);
                open_settings(&l, &setup);
                to_pinned_field(&l, &setup);
                type_text("7");
                query(&l, &setup, "typed", |m| line(m, "pinned_text") == "7");
                let bytes = file_text(&setup);
                let pid = l.pid();
                assert_eq!(l.tray(QUIT), 1);
                assert_eq!(l.wait_exit(WAIT), Some(0), "exit 0");
                no_windows_left(pid);
                assert_eq!(file_text(&setup), bytes, "settings.json is unchanged");
                assert!(l.log_text().contains("settings: not committed at close: PinnedLimit"), "{}", l.log_text());
            }

            /// 3.4: while 02's clear dialog runs its loop, the seam's 退出, select and menu answer 2 and change nothing;
            /// Esc closes the dialog, then 退出 ends the process.
            /// Writes: the launcher at each seam return. Reads: the `tray` line before and after, the process.
            #[test]
            fn tray_is_inert_while_the_clear_dialog_is_open() {
                let _one = serial();
                let _desk = Desk::new();
                let setup = setup("tray-inert-dialog");
                let mut l = setup.start_test_build();
                let _evidence = Evidence::new("tray_is_inert_while_the_clear_dialog_is_open", &setup, &l);
                tray_shown(&l);
                l.history();
                l.choose_clear("清空全部");
                let before = tray_line(&l);
                for (cmd, what) in [(QUIT, "退出"), (SELECT, "select"), (MENU, "context menu")] {
                    assert_eq!(l.tray(cmd), 2, "{what} refused while the dialog is open");
                }
                let s = l.state();
                assert_eq!(s.tray, Some(before), "the tray line is unchanged");
                assert!(s.tray_menu.is_none(), "no menu was listed");
                assert_eq!(s.dialog.as_deref(), Some("清空全部"), "the dialog is still open");
                assert!(l.alive(), "the process runs");
                assert!(l.shown(), "the history is still shown");
                wait_log(&l, "the seam's 退出 refused in the log", |t| t.contains(QUIT_IGNORED));
                assert!(wait_until(WAIT, || class_of(foreground()) == ft_launcher_win::dialogs::PROMPT_CLASS), "the dialog in front before Esc");
                press(VK_ESCAPE);
                l.wait("the dialog closed", |s| s.dialog.is_none());
                let pid = l.pid();
                assert_eq!(l.tray(QUIT), 1);
                assert_eq!(l.wait_exit(WAIT), Some(0), "exit 0 once the dialog is gone");
                no_windows_left(pid);
            }

            /// 3.4: the settings window's system menu runs the system's loop on the UI thread; if the posted
            /// `SC_KEYMENU` opens it, the seam's 退出 and select answer 2 while it is up, `WM_CANCELMODE` ends it, then
            /// 退出 ends the process. That a posted `SC_KEYMENU` opens the menu with no key held is on no Microsoft
            /// page: when the menu is not seen within the wait, the test prints so, ends the launcher cleanly and
            /// passes, and the claim goes to the owner as unverified. Either way it prints one `PR3-OPEN-CLAIM
            /// sc_keymenu:` line. The name claims only the case where the menu opens.
            /// Writes: the menu's state by the system, read with `GetGUIThreadInfo` before and after. Reads: the
            /// seam's answer, the log, the process.
            #[test]
            fn tray_is_inert_if_the_settings_system_menu_opens() {
                let _one = serial();
                let _desk = Desk::new();
                let setup = setup("tray-inert-sysmenu");
                let mut l = setup.start_test_build();
                let _evidence = Evidence::new("tray_is_inert_if_the_settings_system_menu_opens", &setup, &l);
                tray_shown(&l);
                let hwnd = open_settings(&l, &setup);
                assert!(!in_menu(hwnd));
                // Alt+Space's form: the window menu by a keystroke, the space as the character (D35). Posted, since a
                // sent message would wait inside the menu's loop.
                // SAFETY: posting to a window of the launcher this test started.
                unsafe { PostMessageW(Some(hwnd), WM_SYSCOMMAND, WPARAM(SC_KEYMENU as usize), LPARAM(' ' as isize)) }.expect("the post");
                if !wait_until(WAIT, || in_menu(hwnd)) {
                    println!("PR3-OPEN-CLAIM sc_keymenu: not seen; a posted SC_KEYMENU showed no system menu within {WAIT:?}; unverified");
                    // A menu that opened after the wait is ended; then one more look for a menu that opened later
                    // still, cancelled the same way.
                    l.send_to_own(hwnd, WM_CANCELMODE, 0);
                    if wait_until(Duration::from_millis(500), || in_menu(hwnd)) {
                        println!("sc_keymenu: a system menu opened late; cancelled");
                        l.send_to_own(hwnd, WM_CANCELMODE, 0);
                        assert!(wait_until(WAIT, || !in_menu(hwnd)), "the late menu ended");
                    }
                    assert!(l.alive(), "the process runs");
                    // A normal end, as on the path where the menu is seen: the kit's kill stays failure cleanup only.
                    let pid = l.pid();
                    assert_eq!(l.tray(QUIT), 1, "退出 with no menu open");
                    assert_eq!(l.wait_exit(WAIT), Some(0), "exit 0");
                    no_windows_left(pid);
                    return;
                }
                println!("PR3-OPEN-CLAIM sc_keymenu: seen; the system menu opened from a posted SC_KEYMENU");
                assert_eq!(l.tray(QUIT), 2, "退出 refused under the system menu");
                assert_eq!(l.tray(SELECT), 2, "a select refused under the system menu");
                assert!(l.alive(), "the process runs");
                wait_log(&l, "the seam's 退出 refused in the log", |t| t.contains(QUIT_IGNORED));
                l.send_to_own(hwnd, WM_CANCELMODE, 0);
                assert!(wait_until(WAIT, || !in_menu(hwnd)), "the menu ended");
                let pid = l.pid();
                assert_eq!(l.tray(QUIT), 1);
                assert_eq!(l.wait_exit(WAIT), Some(0), "exit 0 once the menu is gone");
                no_windows_left(pid);
            }

            /// 8.1: 托盘图标 off hides the icon and writes `preferences.json`; on shows it again.
            /// Writes: the launcher after the click (`tray` and settings lines), the store to the file. Reads: the
            /// lines, the file. The key is sent once the focus is seen on the switch.
            #[test]
            fn tray_switch_hides_and_shows_the_icon() {
                let _one = serial();
                let _desk = Desk::new();
                let setup = setup("tray-switch");
                let l = setup.start_test_build();
                let _evidence = Evidence::new("tray_switch_hides_and_shows_the_icon", &setup, &l);
                let t = tray_shown(&l);
                open_on_general(&l, &setup);
                let m = query(&l, &setup, "the 常规 lines", |m| m.contains_key("tray"));
                assert_eq!(line(&m, "tray"), "on");
                assert!(prefs_tray(&setup));
                press(VK_TAB);
                focus_on(&l, &setup, "tray");
                press(VK_SPACE);
                let m = query(&l, &setup, "托盘图标 off", |m| line(m, "tray") == "off");
                assert_eq!(line(&m, "general_line"), "", "no line under the switches");
                let gone = l.wait("the icon gone", |s| s.tray.as_ref().is_some_and(|t| !t.shown)).tray.unwrap();
                // A refused delete counts as a failure (the icon is taken as gone either way): equal counts mean the
                // shell took the delete.
                assert_eq!(gone.fails, t.fails, "the shell took the delete: {gone:?}");
                let log = wait_log(&l, "the removal logged", |t| t.contains("tray: Removed (wanted false)"));
                assert!(!log.contains("NIM_DELETE refused"), "{log}");
                assert!(wait_until(WAIT, || !prefs_tray(&setup)), "preferences.json holds tray false");
                focus_on(&l, &setup, "tray");
                press(VK_SPACE);
                query(&l, &setup, "托盘图标 on", |m| line(m, "tray") == "on");
                let back = l.wait("the icon back", |s| s.tray.as_ref().is_some_and(|t| t.shown)).tray.unwrap();
                assert_eq!(back.adds, gone.adds + 1, "one more add: {back:?}");
                assert!(wait_until(WAIT, || prefs_tray(&setup)), "preferences.json holds tray true");
                l.quit();
            }

            /// SAFE-401: with the icon hidden a second start still summons the window, and the hidden tray's seam
            /// answers 0 to an event and to every menu command alike, 退出 included: nothing is shown and the process
            /// runs on.
            /// Writes: the second process's exit, the first's window. Reads: the exit code, the window's own state.
            #[test]
            fn tray_hidden_second_start_still_summons() {
                let _one = serial();
                let _desk = Desk::new();
                let setup = setup("tray-hidden");
                write_prefs(&setup, false);
                let mut l = setup.start_test_build();
                let _evidence = Evidence::new("tray_hidden_second_start_still_summons", &setup, &l);
                let t = tray_line(&l);
                assert!(!t.shown && t.adds == 0, "no icon was added: {t:?}");
                // Each answer 0 is read through a checked send: a failed send fails the test instead of looking like the
                // gate's 0.
                let tray0 = |cmd: usize, what: &str| send_checked(&l, ft_launcher_win::app::WM_TEST_TRAY, cmd, what).0;
                assert_eq!(tray0(SELECT, "the select"), 0, "the hidden tray's seam answers 0");
                for (cmd, what) in [(SHOW_INPUT, "显示输入窗"), (HISTORY, "剪贴板历史"), (SETTINGS, "设置"), (QUIT, "退出")] {
                    assert_eq!(tray0(cmd, what), 0, "{what}: a hidden tray has no menu");
                }
                assert!(l.alive(), "退出 from a hidden tray ended nothing");
                assert!(!l.shown(), "nothing was shown");
                assert!(live(&l).into_iter().all(|h| !is_shown(h)), "no settings window was shown");
                let mut second = ChildGuard::spawn(std::process::Command::new(env!("CARGO_BIN_EXE_finaltools")).arg("--data-dir").arg(&setup.data).arg("--no-packaged"));
                assert_eq!(second.wait_for(Duration::from_secs(15)), Some(0), "the second start hands over and exits");
                l.wait_shown("summoned by the second start", |_| true);
                assert!(wait_until(WAIT, || front_is(l.hwnd)), "the window has the focus; {}", desk_report());
                l.quit();
            }

            /// 1.3: the shell's `TaskbarCreated` is a resync: counted, and the icon is put back, its outcome logged
            /// after the message's own line. The shell was not restarted here, so it may still hold the icon and the
            /// add become a modify; `adds` is not asserted, and either outcome passes.
            /// Writes: the launcher in the message's arm. Reads: the `tray` line, the log after `tray: TaskbarCreated`.
            #[test]
            fn taskbar_created_is_counted_as_a_resync() {
                let _one = serial();
                let setup = setup("tray-taskbar");
                let l = setup.start_test_build();
                let _evidence = Evidence::new("taskbar_created_is_counted_as_a_resync", &setup, &l);
                let t = tray_shown(&l);
                assert_eq!(t.resyncs, 0);
                // SAFETY: registering a well-known message name.
                let msg = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
                assert_ne!(msg, 0);
                l.command(msg, 0);
                let after = l.wait("one resync", |s| s.tray.as_ref().is_some_and(|t| t.resyncs == 1)).tray.unwrap();
                assert!(after.shown, "the icon is shown again: {after:?}");
                assert_eq!(after.fails, t.fails, "the shell took the icon back: {after:?}");
                wait_log(&l, "the resync's outcome logged after tray: TaskbarCreated", |t| {
                    t.split_once("tray: TaskbarCreated").is_some_and(|(_, after)| after.contains("tray: Added (wanted true)") || after.contains("tray: Modified (wanted true)"))
                });
                l.quit();
            }

            /// 4: `SC_CLOSE` on the input window is Esc: text cleared, then hidden; the program runs on.
            /// Writes: the launcher after the dispatched Esc. Reads: the state, the window's own state.
            #[test]
            fn sc_close_on_the_input_window_acts_as_esc() {
                let _one = serial();
                let _desk = Desk::new();
                let setup = setup("sc-close-input");
                let mut l = setup.start_test_build();
                let _evidence = Evidence::new("sc_close_on_the_input_window_acts_as_esc", &setup, &l);
                l.summon();
                l.search("ab");
                l.command(WM_SYSCOMMAND, SC_CLOSE as usize);
                l.wait_shown("the first Esc clears the text and keeps the window", |s| s.text.is_empty());
                l.command(WM_SYSCOMMAND, SC_CLOSE as usize);
                l.wait_hidden("the second Esc hides the window");
                assert!(l.alive(), "the program runs on");
                wait_log(&l, "SC_CLOSE taken as Esc", |t| t.contains("input window: SC_CLOSE, taken as Esc"));
                l.quit();
            }

            /// 4: `SC_CLOSE` on the shown history is Esc (02's REQ-253): hidden with an empty query.
            #[test]
            fn sc_close_on_the_history_acts_as_esc() {
                let _one = serial();
                let _desk = Desk::new();
                let setup = setup("sc-close-history");
                let mut l = setup.start_test_build();
                let _evidence = Evidence::new("sc_close_on_the_history_acts_as_esc", &setup, &l);
                l.history();
                l.command(WM_SYSCOMMAND, SC_CLOSE as usize);
                l.wait_hidden("Esc hides the history");
                assert!(l.alive(), "the program runs on");
                l.quit();
            }

            /// 4: `SC_CLOSE` during a confirm step is Esc: the step closes, nothing runs, the text is cleared (K-02).
            #[test]
            fn sc_close_cancels_a_confirm_step() {
                let _one = serial();
                let _desk = Desk::new();
                let setup = setup("sc-close-confirm");
                let mut l = setup.start_test_build();
                let _evidence = Evidence::new("sc_close_cancels_a_confirm_step", &setup, &l);
                l.summon();
                l.search("关机");
                press(VK_RETURN);
                let s = l.wait_step("the step");
                assert_eq!(s.confirm, Some(("shut-down".to_string(), "cancel".to_string())));
                l.command(WM_SYSCOMMAND, SC_CLOSE as usize);
                let s = l.wait_shown("the step closed and the text cleared", |s| s.confirm.is_none() && s.text.is_empty());
                assert!(s.ran.is_empty(), "nothing ran");
                assert!(l.alive());
                l.quit();
            }

            /// 4: the real Alt+F4 on the input window in front never ends the program (D10). The one real-key test
            /// of PR 3. That the system turns Alt+F4 into `SC_CLOSE` for this window is on no Microsoft page, so after
            /// the chord the test waits for one of three outcomes: the text cleared with the window shown (Alt+F4
            /// acted as Esc): pass; the process ended: fail; neither within the wait: pass, the claim unverified (the
            /// sent-`SC_CLOSE` tests prove the arm). Each prints one `PR3-OPEN-CLAIM alt_f4:` line. The name claims
            /// what every passing case shows.
            /// The launcher is checked in front after the desk is seen quiet, right before the chord; the kit then checks,
            /// at one instant before the key, that the foreground window is one this test drives (`check_keys`).
            #[test]
            fn alt_f4_by_key_does_not_end_the_program() {
                let _one = serial();
                let _desk = Desk::new();
                let setup = setup("alt-f4");
                let mut l = setup.start_test_build();
                let _evidence = Evidence::new("alt_f4_by_key_does_not_end_the_program", &setup, &l);
                l.summon();
                l.search("ab");
                // The kit's wait for a quiet desk runs inside the chord too, where it returns at once now; doing it
                // here first puts the foreground check as late before the key as the kit allows.
                quiet_desk();
                assert!(front_is(l.hwnd), "the launcher in front before the chord; {}", desk_report());
                chord(VK_MENU, VK_F4);
                let mut outcome = "neither";
                wait_until(WAIT, || {
                    if !l.alive() {
                        outcome = "ended";
                        return true;
                    }
                    if l.shown() && l.try_state().is_some_and(|s| s.text.is_empty()) {
                        outcome = "cleared";
                        return true;
                    }
                    false
                });
                // Before the third case is called, a state requested now: the last file could be an old one. An exit
                // first seen here is an exit like any other.
                if outcome == "neither" {
                    if !l.alive() {
                        outcome = "ended";
                    } else {
                        assert_eq!(send_checked(&l, WM_TEST_SETTINGS, QUERY, "the fresh state").0, 1);
                        if l.shown() && l.try_state().is_some_and(|s| s.text.is_empty()) {
                            outcome = "cleared";
                        }
                    }
                }
                match outcome {
                    "cleared" => println!("PR3-OPEN-CLAIM alt_f4: cleared; Alt+F4 acted as Esc on the input window"),
                    "ended" => println!("PR3-OPEN-CLAIM alt_f4: ended; Alt+F4 ended the program"),
                    _ => println!("PR3-OPEN-CLAIM alt_f4: neither; within {WAIT:?} and after requesting a fresh state, no shown-and-cleared state and no exit were observed; unverified"),
                }
                assert_ne!(outcome, "ended", "Alt+F4 must never end the program (D10)");
                assert!(l.alive(), "the program runs on");
                l.quit();
            }

            /// 3.4: `WM_CLOSE` sent to the notice hides it instead of destroying it, so a later notice shows again.
            /// Writes: the launcher's notice window. Reads: the notice window's own state, the same handle twice.
            #[test]
            fn a_close_sent_to_the_notice_hides_it() {
                let _one = serial();
                let _desk = Desk::new();
                let setup = setup("notice-close");
                let l = setup.start_test_build();
                let _evidence = Evidence::new("a_close_sent_to_the_notice_hides_it", &setup, &l);
                let raise = |what: &str| {
                    l.summon();
                    let s = l.search(MISSING);
                    assert_eq!(s.actions.first().map(|a| a.kind.as_str()), Some("go-to-path"), "{what}: 前往 first");
                    press(VK_RETURN);
                    l.wait_hidden(what);
                    l.wait_notice(what, "无法前往");
                    let mut notice = HWND::default();
                    assert!(
                        wait_until(WAIT, || {
                            notice = windows_of_process(NOTICE_CLASS, l.pid()).into_iter().find(|h| is_shown(*h)).unwrap_or_default();
                            !notice.is_invalid()
                        }),
                        "{what}: the notice window shown"
                    );
                    notice
                };
                let notice = raise("the first notice");
                assert_eq!(l.send_to_own(notice, WM_CLOSE, 0), 0);
                assert!(wait_until(WAIT, || !is_shown(notice)), "the close hid the notice");
                // SAFETY: a plain query.
                assert!(unsafe { IsWindow(Some(notice)) }.as_bool(), "the notice window still exists");
                assert_eq!(raise("the second notice"), notice, "the later notice shows in the same window");
                l.quit();
            }

            /// 5.2, 5.3: the switch writes the fake with this program's command and removes it again.
            /// Writes: the launcher after the click (settings lines), the fake by the seam. Reads: the lines, the
            /// file. The key is sent once the focus is seen on the switch.
            #[test]
            fn autostart_switch_writes_and_removes_the_fake() {
                let _one = serial();
                let _desk = Desk::new();
                let setup = setup("autostart-switch");
                let l = setup.start_test_build();
                let _evidence = Evidence::new("autostart_switch_writes_and_removes_the_fake", &setup, &l);
                assert!(fake(&setup).is_none(), "no entry before the first click");
                open_on_general(&l, &setup);
                let m = query(&l, &setup, "the 常规 lines", |m| m.contains_key("autostart"));
                let a = autostart(&m);
                assert!(!a.on && a.entry == "none", "{}", line(&m, "autostart"));
                focus_on(&l, &setup, "autostart");
                press(VK_SPACE);
                let m = query(&l, &setup, "开机启动 on", |m| autostart(m).on);
                let a = autostart(&m);
                assert_eq!((a.entry.as_str(), a.approval.as_str()), ("this", "absent"), "{}", line(&m, "autostart"));
                assert_eq!(line(&m, "general_line"), "");
                let raw = fake(&setup).expect("the fake written");
                let command = raw.command.expect("a command");
                assert_eq!(command, command_line(Path::new(&a.exe)).unwrap(), "the command names the running program with the flag");
                assert!(command.ends_with(" --autostart"), "{command}");
                assert_eq!(Path::new(&a.exe).file_name().map(|n| n.to_string_lossy().to_lowercase()), Some("finaltools.exe".to_string()), "{}", a.exe);
                assert!(raw.approved.is_none(), "a fresh entry has no approval bytes");
                focus_on(&l, &setup, "autostart");
                press(VK_SPACE);
                let m = query(&l, &setup, "开机启动 off", |m| !autostart(m).on);
                assert_eq!(autostart(&m).entry, "none", "{}", line(&m, "autostart"));
                assert_eq!(fake(&setup).expect("the fake").command, None, "the command is gone");
                l.quit();
            }

            /// 5.3: each staged state shows its switch and line; a click on a switch the system disabled writes nothing;
            /// unknown approval bytes show as enabled with the note and are logged in hex, once for a value read twice.
            /// Writes: the fake by the test, the lines by the launcher after a page switch reads it again. Reads: the
            /// lines, the file, the log (the count in the final log after a normal exit).
            #[test]
            fn autostart_states_show_their_lines() {
                let _one = serial();
                let _desk = Desk::new();
                let setup = setup("autostart-states");
                let other = Path::new(OTHER_EXE);
                let this = this_exe();
                stage(&setup, Some(other), None);
                let mut l = setup.start_test_build();
                let _evidence = Evidence::new("autostart_states_show_their_lines", &setup, &l);
                open_on_general(&l, &setup);
                let m = query(&l, &setup, "the 常规 lines", |m| m.contains_key("autostart"));
                let a = autostart(&m);
                assert!(a.on && a.entry == "other" && a.approval == "absent", "{}", line(&m, "autostart"));
                assert_eq!(line(&m, "general_line"), text::OTHER_PATH);
                // Disabled by the system, this program.
                stage(&setup, Some(&this), Some(approval(DISABLED_TAG)));
                let m = reread_general(&l, &setup);
                let a = autostart(&m);
                assert!(!a.on && a.entry == "this" && a.approval == "disabled", "{}", line(&m, "autostart"));
                assert_eq!(line(&m, "general_line"), text::DISABLED);
                let bytes = fake_text(&setup);
                focus_on(&l, &setup, "autostart");
                press(VK_SPACE);
                assert!(
                    wait_until(WAIT, || l.log_text().contains("settings: 开机启动 is switched off by the system; the click does nothing")),
                    "the refusal is logged\n{}",
                    l.log_text()
                );
                let m = query(&l, &setup, "still off", |m| !autostart(m).on);
                assert_eq!(line(&m, "general_line"), text::DISABLED);
                assert_eq!(fake_text(&setup), bytes, "nothing written");
                // The reverse: enabled outside while the page still shows it disabled, then a click. The click reads
                // the entry again, finds it changed, writes nothing and shows the entry as it is now.
                stage(&setup, Some(&this), Some(approval(ENABLED_TAG)));
                let bytes = fake_text(&setup);
                focus_on(&l, &setup, "autostart");
                press(VK_SPACE);
                let m = query(&l, &setup, "the click on a stale disabled switch", |m| line(m, "general_line") == text::FILE_CHANGED);
                let a = autostart(&m);
                assert!(a.on && a.entry == "this" && a.approval == "enabled", "refreshed from the entry: {}", line(&m, "autostart"));
                assert_eq!(fake_text(&setup), bytes, "nothing written");
                wait_log(&l, "the stale click logged", |t| t.contains("settings: a 常规 click was made on values that had changed; nothing written"));
                // Disabled, another place.
                stage(&setup, Some(other), Some(approval(DISABLED_TAG)));
                let m = reread_general(&l, &setup);
                let a = autostart(&m);
                assert!(!a.on && a.entry == "other" && a.approval == "disabled", "{}", line(&m, "autostart"));
                assert_eq!(line(&m, "general_line"), text::DISABLED_OTHER_PATH);
                // No entry.
                std::fs::remove_file(setup.startup_fake_path()).unwrap();
                let m = reread_general(&l, &setup);
                let a = autostart(&m);
                assert!(!a.on && a.entry == "none", "{}", line(&m, "autostart"));
                assert_eq!(line(&m, "general_line"), "");
                // Approval bytes off the rule: shown as enabled, with the note, the bytes in the log.
                stage(&setup, Some(&this), Some(approval(0x07)));
                let m = reread_general(&l, &setup);
                let a = autostart(&m);
                assert!(a.on && a.entry == "this", "{}", line(&m, "autostart"));
                assert_eq!(a.approval, format!("unknown:07{}", "00".repeat(APPROVAL_LEN - 1)));
                assert_eq!(line(&m, "general_line"), text::UNKNOWN);
                let unknown = format!("startup: approval bytes not recognised: 07{}", "00".repeat(APPROVAL_LEN - 1));
                wait_log(&l, "the unknown bytes logged", |t| t.contains(&unknown));
                // Read again: the same value is not logged a second time. Counted in the final log: at exit the
                // launcher waits up to two seconds for its queued lines to reach the file and does not report a
                // timeout, so a second line is missed only if that wait runs out.
                reread_general(&l, &setup);
                let pid = l.pid();
                l.command(WM_CLOSE, 0);
                assert_eq!(l.wait_exit(WAIT), Some(0), "the launcher ends normally");
                no_windows_left(pid);
                let log = l.log_text();
                assert_eq!(log.matches(&unknown).count(), 1, "one line per distinct value\n{log}");
            }

            /// 5.4: a second start with `--autostart` exits 0 and leaves the first hidden; a plain second start still
            /// summons it. The first start here is a silent one too and shows no window, but so does a plain start
            /// (the launcher never shows its window at start), so that half shows nothing of `--autostart`'s own and
            /// the name does not claim it.
            /// Writes: the second and third processes' exits. Reads: the exit codes, the window's own state after each.
            #[test]
            fn a_second_silent_start_does_not_summon_and_a_plain_one_does() {
                let _one = serial();
                let _desk = Desk::new();
                let mut setup = setup("autostart-silent");
                setup.autostart = true;
                let l = setup.start_test_build();
                let _evidence = Evidence::new("a_second_silent_start_does_not_summon_and_a_plain_one_does", &setup, &l);
                assert!(!l.shown(), "no window at a silent start");
                let t = tray_shown(&l);
                assert!(t.shown, "the tray as the preferences say");
                assert!(!l.notice_shown(), "no notice is due");
                let silent = || {
                    let mut c = std::process::Command::new(env!("CARGO_BIN_EXE_finaltools"));
                    c.arg("--data-dir").arg(&setup.data).arg("--no-packaged").arg(ft_launcher_win::startup::ARG);
                    c
                };
                let mut second = ChildGuard::spawn(&mut silent());
                assert_eq!(second.wait_for(Duration::from_secs(15)), Some(0), "the silent second start hands over and exits");
                assert!(!l.shown(), "the first stays hidden after a silent hand-over");
                let mut third = ChildGuard::spawn(std::process::Command::new(env!("CARGO_BIN_EXE_finaltools")).arg("--data-dir").arg(&setup.data).arg("--no-packaged"));
                assert_eq!(third.wait_for(Duration::from_secs(15)), Some(0), "a plain second start hands over and exits");
                l.wait_shown("summoned by the plain second start", |_| true);
                l.quit();
            }

            /// 8.1 to 8.3: the window opens on 常规 with the focus on 开机启动 and both switches reported; a click made
            /// on values that changed under the page writes nothing, and the page shows the fresh values with the line.
            /// Writes: the fake by the test, the lines by the launcher after the click. Reads: the lines, the file,
            /// the log. The key is sent once the focus is seen on the switch.
            #[test]
            fn general_page_is_first_with_two_switches_and_a_stale_click_acts_on_nothing() {
                let _one = serial();
                let _desk = Desk::new();
                let setup = setup("general-first");
                let l = setup.start_test_build();
                let _evidence = Evidence::new("general_page_is_first_with_two_switches_and_a_stale_click_acts_on_nothing", &setup, &l);
                open_on_general(&l, &setup);
                let m = query(&l, &setup, "the 常规 lines", |m| m.contains_key("autostart") && m.contains_key("tray"));
                let a = autostart(&m);
                assert!(!a.on && a.entry == "none", "{}", line(&m, "autostart"));
                assert_eq!(line(&m, "tray"), "on");
                assert_eq!(line(&m, "general_line"), "");
                assert_eq!(line(&m, "focus"), "autostart", "the first control has the focus");
                // The entry changes under the open page.
                stage(&setup, Some(Path::new(OTHER_EXE)), None);
                let bytes = fake_text(&setup);
                press(VK_SPACE);
                let m = query(&l, &setup, "the stale click", |m| line(m, "general_line") == text::FILE_CHANGED);
                let a = autostart(&m);
                assert!(a.on && a.entry == "other", "refreshed from the file: {}", line(&m, "autostart"));
                assert_eq!(fake_text(&setup), bytes, "nothing written");
                wait_log(&l, "the stale click logged", |t| t.contains("settings: a 常规 click was made on values that had changed; nothing written"));
                l.quit();
            }

            /// The settings window's visible bounds with 常规 shown, saved under the plans folder for the owner's look
            /// review as PR 2's capture is; never committed. The same means: the desk's editor set aside, every point of
            /// a dense grid over the bounds the window's own before and after the copy, or nothing is saved.
            #[test]
            fn settings_general_capture_is_saved() {
                let _one = serial();
                let desk = Desk::new();
                let setup = setup("settings-general-capture");
                let l = setup.start_test_build();
                let _evidence = Evidence::new("settings_general_capture_is_saved", &setup, &l);
                let hwnd = open_on_general(&l, &setup);
                let editor_rect = rect_of(desk.editor);
                let aside = EditorAside::new(desk.editor);
                assert_eq!(foreground(), hwnd, "the settings window stays in front with the editor aside; {}", desk_line(l.hwnd, l.pid()));
                std::thread::sleep(Duration::from_millis(300));
                let r = visible_bounds(hwnd);
                let outer = rect_of(hwnd);
                assert!(
                    r.left >= outer.left && r.top >= outer.top && r.right <= outer.right && r.bottom <= outer.bottom,
                    "the visible bounds {r:?} lie in the window's rectangle {outer:?}"
                );
                let (w, h) = (r.right - r.left, r.bottom - r.top);
                let inner = RECT { left: 12, top: 40, right: (w - 12).max(13), bottom: (h - 12).max(41) };
                let mut pixels = Vec::new();
                let painted_now = wait_until(WAIT, || {
                    assert_all_its_own(hwnd, r, "before the capture");
                    pixels = window_pixels(r.left, r.top, w, h);
                    assert_all_its_own(hwnd, r, "after the capture");
                    painted(&pixels, w, inner)
                });
                assert!(painted_now, "the settings window was painted");
                drop(aside);
                assert!(wait_until(WAIT, || is_shown(desk.editor)), "the desk's editor shown again");
                let back = rect_of(desk.editor);
                assert_eq!(
                    (back.left, back.top, back.right, back.bottom),
                    (editor_rect.left, editor_rect.top, editor_rect.right, editor_rect.bottom),
                    "the desk's editor where it was"
                );
                assert_eq!(foreground(), hwnd, "the settings window still in front; {}", desk_line(l.hwnd, l.pid()));
                let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
                let path = Path::new(CAPTURES).join(format!("settings-general-{secs}-{}.bmp", std::process::id()));
                save_bmp(&path, w, h, &pixels);
                println!("the settings window with 常规, {w} x {h}, is saved as {}", path.display());
                l.quit();
            }
        }

        /// 04-preferences PR 4: theme mode, accent, high contrast and the 外观 page. The system's look is never read
        /// or changed: a desktop-tests build reads a stand-in, which `WM_TEST_LOOK` sets, and the colour dialog is a
        /// stand-in armed by `WM_TEST_PICK`, so no system dialog opens. Every look comes from an accepted versioned
        /// document in `preferences.json`, a hand edit (REQ-406), or from a key on the 外观 page. Expected colours are
        /// computed here with `ft_prefs_core::palette`; a contrast is asserted with `meets_text` and printed with
        /// `contrast_milli`, never a pass condition. Each wait asks the launcher to write its state (`QUERY`) and reads
        /// one complete state file with every key as written (`raw_state`). Before a key the focus or the foreground it
        /// needs has been seen; after typing, the whole text has been seen in the field before anything else is sent.
        /// Where a premise lies outside our code, it is observed in a bounded wait; when it is not seen the test prints
        /// one `PR4-OPEN-CLAIM` line, cleans up and ends without failing.
        mod pr4 {
            use super::*;
            use ft_launcher_win::app::{WM_TEST_LOOK, WM_TEST_PICK};
            use ft_launcher_win::settings::layout::scale;
            use ft_launcher_win::windows::core::{w, PCWSTR};
            use ft_launcher_win::windows::Win32::Graphics::Gdi::ClientToScreen;
            use ft_launcher_win::windows::Win32::UI::Input::KeyboardAndMouse::{VK_APPS, VK_END, VK_SHIFT, VK_SPACE};
            use ft_launcher_win::windows::Win32::UI::WindowsAndMessaging::{FindWindowExW, LB_GETCURSEL, LB_GETITEMHEIGHT, LB_GETTOPINDEX};
            use ft_prefs_core::palette::{self, Palette, Shade, System, SystemColours};
            use ft_prefs_core::prefs::{Accent, Preset, Prefs, ThemeMode};

            /// A colour of the palette's own type, from `#RRGGBB`.
            macro_rules! rgb {
                ($hex:expr) => {
                    palette::parse_colour_text($hex).unwrap_or_else(|e| panic!("{:?} is not a colour: {e:?}", $hex))
                };
            }

            const PAGE_GENERAL: usize = 6;
            const PAGE_APPEARANCE: usize = 6 | (2 << 16);
            /// The tray seam's 退出 (menu item 4).
            const QUIT: usize = 14;
            /// `WM_TEST_PICK`: OK with the colour in the low 24 bits, `0xRRGGBB`.
            const ARMED_OK: usize = 0x0100_0000;
            const GATE_PR4: &str = "C:/dev/ft-plans/04-preferences/gate-pr4";
            const LIGHT: &str = r#"{"v":1,"data":{"theme":"light"}}"#;
            const DARK_GREEN: &str = r#"{"v":1,"data":{"theme":"dark","accent":{"preset":"green"}}}"#;
            const WHITE_ON_LIGHT: &str = r##"{"v":1,"data":{"theme":"light","accent":{"custom":"#FFFFFF"}}}"##;
            const BLACK_ON_DARK: &str = r##"{"v":1,"data":{"theme":"dark","accent":{"custom":"#000000"}}}"##;
            const HIGH_CONTRAST_LINE: &str = "系统已开启高对比度，主题模式与主题色暂不生效；关闭高对比度后恢复。";

            /// A file under [`GATE_PR4`] for this run: `<what>-<time>-<pid>.<ext>`.
            fn pr4_file(what: &str, ext: &str) -> PathBuf {
                let _ = std::fs::create_dir_all(GATE_PR4);
                let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
                Path::new(GATE_PR4).join(format!("{what}-{secs}-{}.{ext}", std::process::id()))
            }

            /// PR 3's evidence guard for this module, saving under [`GATE_PR4`]: when the test is failing it saves the
            /// launcher's log, its last state file and the desk, named by the test.
            struct Evidence {
                name: &'static str,
                log: PathBuf,
                state: PathBuf,
                launcher: HWND,
                pid: u32,
            }

            impl Evidence {
                fn new(name: &'static str, setup: &Setup, l: &Launcher) -> Evidence {
                    Evidence { name, log: setup.data.join("launcher.log"), state: setup.state_file(), launcher: l.hwnd, pid: l.pid() }
                }
            }

            impl Drop for Evidence {
                fn drop(&mut self) {
                    if !std::thread::panicking() {
                        return;
                    }
                    // Unwinding: nothing here may panic, and each file is tried on its own.
                    let mut err = std::io::stderr();
                    let desk = desk_line(self.launcher, self.pid);
                    let _ = writeln!(err, "{}: at the failure, {desk}", self.name);
                    for (what, from, ext) in [("launcher-log", &self.log, "log"), ("state", &self.state, "txt")] {
                        let to = pr4_file(&format!("{}-{what}", self.name), ext);
                        let _ = match std::fs::copy(from, &to) {
                            Ok(_) => writeln!(err, "{}: {what} saved as {}", self.name, to.display()),
                            Err(e) => writeln!(err, "{}: {what} not saved ({e})", self.name),
                        };
                    }
                    let to = pr4_file(&format!("{}-desk", self.name), "txt");
                    let _ = match std::fs::write(&to, format!("at the failure, {desk}")) {
                        Ok(()) => writeln!(err, "{}: desk saved as {}", self.name, to.display()),
                        Err(e) => writeln!(err, "{}: desk not saved ({e})", self.name),
                    };
                }
            }

            /// One complete state file (it ends with the `catalog` line), every key as written: `palette` and
            /// `settings_palette` stay apart, and the launcher's own line is `visible`. A repeated key keeps its last
            /// line; none of the keys read here repeats.
            fn raw_state(setup: &Setup) -> Option<BTreeMap<String, String>> {
                let text = std::fs::read_to_string(setup.state_file()).ok()?;
                if !text.lines().any(|l| l.starts_with("catalog\t")) {
                    return None;
                }
                Some(text.lines().filter_map(|l| l.split_once('\t')).map(|(k, v)| (k.to_string(), v.to_string())).collect())
            }

            /// The value of `key`; a missing line fails, so a line expected empty must be there.
            fn need<'a>(m: &'a BTreeMap<String, String>, key: &str) -> &'a str {
                m.get(key).map(String::as_str).unwrap_or_else(|| panic!("no {key} line in the state: {m:?}"))
            }

            fn is(m: &BTreeMap<String, String>, key: &str, value: &str) -> bool {
                m.get(key).is_some_and(|v| v == value)
            }

            /// The first field of a counted line (`appearance_saves`, `menu_drawn`, `menu_selected`, `menu_ended`,
            /// `colour_pick`, `settings_close_seq`).
            fn count_of(m: &BTreeMap<String, String>, key: &str) -> Option<u64> {
                m.get(key)?.split('\t').next()?.parse().ok()
            }

            fn count(m: &BTreeMap<String, String>, key: &str) -> u64 {
                count_of(m, key).unwrap_or_else(|| panic!("no count in the {key} line: {m:?}"))
            }

            /// The two colours after the count of `menu_drawn` or `menu_selected`.
            fn pair(m: &BTreeMap<String, String>, key: &str) -> (String, String) {
                let f: Vec<&str> = need(m, key).split('\t').collect();
                assert_eq!(f.len(), 3, "the {key} line: {f:?}");
                (f[1].to_string(), f[2].to_string())
            }

            /// `colour_pick`: the stand-in's calls and its last answer (`unarmed`, `cancel` or `#RRGGBB`).
            fn colour_pick(m: &BTreeMap<String, String>) -> Option<(u64, String)> {
                let (n, seen) = m.get("colour_pick")?.split_once('\t')?;
                Some((n.parse().ok()?, seen.to_string()))
            }

            /// Asks the launcher to write its state until one complete state passes `pred`; panics with the last seen.
            /// The query answers with or without a settings window.
            fn raw_query(l: &Launcher, setup: &Setup, what: &str, pred: impl Fn(&BTreeMap<String, String>) -> bool) -> BTreeMap<String, String> {
                let mut last = None;
                let ok = wait_until(WAIT, || {
                    assert_eq!(l.command(WM_TEST_SETTINGS, QUERY), 1, "the launcher answered the query");
                    last = raw_state(setup);
                    last.as_ref().is_some_and(&pred)
                });
                assert!(ok, "{what}: not reached; last state {last:?}\n{}\n{}", desk_line(l.hwnd, l.pid()), desk_report());
                last.unwrap()
            }

            /// Waits until the launcher's log, read once per attempt, meets `pred`: its writer thread may put a line in
            /// the file a moment after the seam call that logged it returned.
            fn wait_log(l: &Launcher, what: &str, pred: impl Fn(&str) -> bool) -> String {
                let mut text = String::new();
                let met = wait_until(WAIT, || {
                    text = l.log_text();
                    pred(&text)
                });
                assert!(met, "{what}\n{text}");
                text
            }

            /// The stand-in system with no high contrast, light: what a desktop-tests build reads until `WM_TEST_LOOK`.
            fn light() -> System {
                System { dark: false, high_contrast: None }
            }

            /// `WM_TEST_LOOK`'s high-contrast set, ours and not a system theme: black on white, a blue highlight.
            fn stand_in_set() -> SystemColours {
                SystemColours {
                    window: rgb!("#FFFFFF"),
                    window_text: rgb!("#000000"),
                    gray_text: rgb!("#6D6D6D"),
                    highlight: rgb!("#0078D7"),
                    highlight_text: rgb!("#FFFFFF"),
                }
            }

            /// A palette as the `palette` and `settings_palette` lines write it: background, text, mark, selected
            /// background, selected text.
            fn five(p: &Palette) -> String {
                [p.background, p.text, p.mark, p.selected_background, p.selected_text].map(|c| c.hex()).join("\t")
            }

            fn both_palettes(m: &BTreeMap<String, String>, want: &str) -> bool {
                is(m, "palette", want) && is(m, "settings_palette", want)
            }

            /// The decoded value of a document this module writes.
            fn doc_prefs(doc: &str) -> Prefs {
                match decode(Group::Preferences, doc) {
                    Ok(Value::Preferences(p)) => p,
                    other => panic!("the document {doc} does not decode: {other:?}"),
                }
            }

            fn prefs_path(setup: &Setup) -> PathBuf {
                setup.data.join(Group::Preferences.file())
            }

            /// `preferences.json`'s bytes; `None` while the file is absent, which is a value too.
            fn prefs_bytes(setup: &Setup) -> Option<Vec<u8>> {
                std::fs::read(prefs_path(setup)).ok()
            }

            /// `preferences.json` decoded; `None` while it is absent or does not decode.
            fn stored_prefs(setup: &Setup) -> Option<Prefs> {
                match decode(Group::Preferences, &std::fs::read_to_string(prefs_path(setup)).ok()?) {
                    Ok(Value::Preferences(p)) => Some(p),
                    _ => None,
                }
            }

            /// Waits until `preferences.json` holds `pred`: the store writes it after the save request was accepted.
            fn wait_stored(setup: &Setup, what: &str, pred: impl Fn(&Prefs) -> bool) -> Prefs {
                let mut last = None;
                let ok = wait_until(WAIT, || {
                    last = stored_prefs(setup);
                    last.as_ref().is_some_and(&pred)
                });
                assert!(ok, "{what}: preferences.json holds {last:?}");
                last.unwrap()
            }

            /// The 主题模式 row of a mode: 跟随系统, 浅色, 深色.
            fn theme_row(t: ThemeMode) -> usize {
                match t {
                    ThemeMode::System => 0,
                    ThemeMode::Light => 1,
                    ThemeMode::Dark => 2,
                }
            }

            /// The 主题色 row of an accent: the presets in their order, then 自定义.
            fn accent_row(a: Accent) -> usize {
                match a {
                    Accent::Preset(p) => Preset::ALL.iter().position(|q| *q == p).expect("a preset"),
                    Accent::Custom(_) => Preset::ALL.len(),
                }
            }

            /// Shows 外观 through the page command, before any key, and waits for its first control to have the focus.
            fn to_appearance(l: &Launcher, setup: &Setup) -> BTreeMap<String, String> {
                assert_eq!(l.command(WM_TEST_SETTINGS, PAGE_APPEARANCE), 1);
                raw_query(l, setup, "外观 shown with the focus on 主题模式", |m| is(m, "settings_page", "外观") && is(m, "settings_focus", "theme"))
            }

            /// From 主题模式, Tab twice to 自定义颜色, which selects its text; returns once the focus is seen there.
            fn to_field(l: &Launcher, setup: &Setup) -> BTreeMap<String, String> {
                press(VK_TAB);
                press(VK_TAB);
                raw_query(l, setup, "the focus on 自定义颜色", |m| is(m, "settings_focus", "custom"))
            }

            /// Types into 自定义颜色 and waits until the field holds the whole text with the focus still there (S7): the
            /// kit types a unit every 10 ms, and a seam command could overtake the last keys.
            fn type_colour(l: &Launcher, setup: &Setup, text: &str) -> BTreeMap<String, String> {
                type_text(text);
                raw_query(l, setup, &format!("{text} typed"), |m| is(m, "settings_custom_text", text) && is(m, "settings_focus", "custom"))
            }

            /// Waits until the tray seam can answer: the icon is shown.
            fn tray_shown(l: &Launcher) {
                l.wait("the tray icon shown", |s| s.tray.as_ref().is_some_and(|t| t.shown));
            }

            /// K-404 on the state: the mark is `drawn`, it and the selected pair meet 4.5:1 on their backgrounds, and
            /// the note names `drawn`. Each contrast is printed.
            fn k404_holds(m: &BTreeMap<String, String>, drawn: &str) {
                let f: Vec<&str> = need(m, "palette").split('\t').collect();
                assert_eq!(f.len(), 5, "the palette line: {f:?}");
                let (back, mark, sel_back, sel_text) = (rgb!(f[0]), rgb!(f[2]), rgb!(f[3]), rgb!(f[4]));
                println!("contrast: mark {} on {} is {}/1000; {} on {} is {}/1000", f[2], f[0], palette::contrast_milli(mark, back), f[4], f[3], palette::contrast_milli(sel_text, sel_back));
                assert_eq!(f[2], drawn, "the mark drawn");
                assert!(palette::meets_text(mark, back), "the mark meets 4.5:1 on the background");
                assert!(palette::meets_text(sel_text, sel_back), "the selected pair meets 4.5:1");
                assert_eq!(need(m, "settings_appearance_note"), format!("为保证文字清晰，实际使用 {drawn}。"));
            }

            /// The most frequent colour of `inner` in a capture `width` pixels wide, 32 bits a pixel (blue, green, red,
            /// unused), as `#RRGGBB`.
            fn main_colour(pixels: &[u8], width: i32, inner: RECT) -> String {
                let mut counts: BTreeMap<[u8; 3], usize> = BTreeMap::new();
                for y in inner.top..inner.bottom {
                    for x in inner.left..inner.right {
                        let i = ((y * width + x) * 4) as usize;
                        *counts.entry([pixels[i + 2], pixels[i + 1], pixels[i]]).or_default() += 1;
                    }
                }
                counts.into_iter().max_by_key(|(_, n)| *n).map(|(c, _)| format!("#{:02X}{:02X}{:02X}", c[0], c[1], c[2])).unwrap_or_default()
            }

            /// With no window: the main colour is the most frequent one, not the first or the frame's.
            #[test]
            fn the_main_colour_is_the_most_frequent_one() {
                let (w, h) = (20, 10);
                let mut pixels = Vec::new();
                for y in 0..h {
                    for x in 0..w {
                        let frame = x == 0 || y == 0 || x == w - 1 || y == h - 1;
                        let text = (5..8).contains(&x) && (3..6).contains(&y);
                        pixels.extend_from_slice(if frame { &[0, 0, 0, 0] } else if text { &[0xF2, 0xF2, 0xF2, 0] } else { &[0x20, 0x30, 0x40, 0] });
                    }
                }
                assert_eq!(main_colour(&pixels, w, RECT { left: 1, top: 1, right: w - 1, bottom: h - 1 }), "#403020");
                assert_eq!(main_colour(&pixels, w, RECT { left: 5, top: 3, right: 8, bottom: 6 }), "#F2F2F2");
            }

            /// The colour at screen point `p` of a capture of `r`, `width` pixels wide, as `#RRGGBB`.
            fn pixel_at(pixels: &[u8], width: i32, r: RECT, p: POINT) -> Option<String> {
                let (x, y) = (p.x - r.left, p.y - r.top);
                if x < 0 || y < 0 || x >= width || y >= r.bottom - r.top {
                    return None;
                }
                let i = ((y * width + x) * 4) as usize;
                Some(format!("#{:02X}{:02X}{:02X}", pixels[i + 2], pixels[i + 1], pixels[i]))
            }

            /// `window`'s client area in the coordinates of a capture of `r`, two pixels in from each side.
            fn client_in(window: HWND, r: RECT) -> RECT {
                let mut c = RECT::default();
                // SAFETY: a plain query on a window of this test's launcher.
                unsafe { GetClientRect(window, &mut c) }.expect("the client area");
                let mut p = POINT { x: 0, y: 0 };
                // SAFETY: a plain conversion.
                unsafe {
                    let _ = ClientToScreen(window, &mut p);
                }
                let (w, h) = (r.right - r.left, r.bottom - r.top);
                let (left, top) = ((p.x - r.left).max(0), (p.y - r.top).max(0));
                let inner = RECT { left: left + 2, top: top + 2, right: (left + c.right - 2).min(w), bottom: (top + c.bottom - 2).min(h) };
                assert!(inner.right > inner.left && inner.bottom > inner.top, "an empty client area: {inner:?} in {r:?}");
                inner
            }

            /// T4: the page list (the settings window's first list, a child of the window itself) has row `row`
            /// selected, and at least half that row's pixels in the capture are `selected`, the accent fill (Q1 a).
            fn page_row_drawn(l: &Launcher, window: HWND, row: isize, selected: &str, pixels: &[u8], width: i32, r: RECT) -> Result<(), String> {
                // SAFETY: a plain query of the window's children.
                let list = unsafe { FindWindowExW(Some(window), None, w!("LISTBOX"), PCWSTR::null()) }.map_err(|e| format!("the page list: {e}"))?;
                let cur = l.send_to_own(list, LB_GETCURSEL, 0);
                if cur != row {
                    return Err(format!("the page list has row {cur} selected, not {row}"));
                }
                let top = l.send_to_own(list, LB_GETTOPINDEX, 0);
                let h = l.send_to_own(list, LB_GETITEMHEIGHT, 0) as i32;
                let mut c = RECT::default();
                let mut p = POINT { x: 0, y: (row - top) as i32 * h };
                // SAFETY: plain queries on a window of this test's launcher.
                unsafe {
                    GetClientRect(list, &mut c).map_err(|e| format!("the page list's client area: {e}"))?;
                    let _ = ClientToScreen(list, &mut p);
                }
                let (mut all, mut fill) = (0usize, 0usize);
                for y in p.y + 2..p.y + h - 2 {
                    for x in p.x + 2..p.x + c.right - 2 {
                        all += 1;
                        if pixel_at(pixels, width, r, POINT { x, y }).as_deref() == Some(selected) {
                            fill += 1;
                        }
                    }
                }
                if all == 0 || fill * 2 < all {
                    return Err(format!("the selected page row holds {fill} of {all} pixels in {selected}"));
                }
                Ok(())
            }

            /// T4 for 常规: each switch's track edge, track fill and knob where `draw_switch` puts them at the switch's
            /// DPI (settings/controls.rs:206-230): 托盘图标 on (the knob at the right in `background` on a `mark` track),
            /// 开机启动 off (the knob at the left in `secondary`, edged in `secondary`, on a `background` track).
            fn switches_drawn(window: HWND, p: &Palette, pixels: &[u8], width: i32, r: RECT) -> Result<(), String> {
                // SAFETY: plain queries of the window's children.
                let host = unsafe { FindWindowExW(Some(window), None, w!("FinalTools.SettingsPage"), PCWSTR::null()) }.map_err(|e| format!("the page host: {e}"))?;
                for (label, on) in [("开机启动", false), ("托盘图标", true)] {
                    // SAFETY: as above.
                    let switch = unsafe { FindWindowExW(Some(host), None, w!("BUTTON"), &HSTRING::from(label)) }.map_err(|e| format!("the switch {label}: {e}"))?;
                    // SAFETY: plain queries on a window of this test's launcher.
                    let dpi = unsafe { GetDpiForWindow(switch) };
                    let mut c = RECT::default();
                    // SAFETY: as above.
                    unsafe { GetClientRect(switch, &mut c) }.map_err(|e| format!("the switch {label}'s client area: {e}"))?;
                    let s = |v: i32| scale(v, dpi);
                    let (tw, th) = (s(36), s(18));
                    let top = (c.bottom - th) / 2;
                    let left = s(2);
                    let pad = s(4);
                    let k = th - 2 * pad;
                    let (knob_x, other_x) = if on { (left + tw - pad - k, left + pad) } else { (left + pad, left + tw - pad - k) };
                    let cy = top + pad + k / 2;
                    let (knob, track, edge) = if on { (p.background, p.mark, p.mark) } else { (p.secondary, p.background, p.secondary) };
                    for (part, x, y, want) in [("knob", knob_x + k / 2, cy, knob), ("track", other_x + k / 2, cy, track), ("edge", left + tw / 2, top, edge)] {
                        let mut at = POINT { x, y };
                        // SAFETY: a plain conversion.
                        unsafe {
                            let _ = ClientToScreen(switch, &mut at);
                        }
                        let seen = pixel_at(pixels, width, r, at);
                        if seen.as_deref() != Some(want.hex().as_str()) {
                            return Err(format!("{label}'s {part} at {at:?} is {seen:?}, not {}", want.hex()));
                        }
                    }
                }
                Ok(())
            }

            /// Copies `r`, the window's own rectangle, until every point of the grid over it is `window`'s before and
            /// after the copy, the client area is painted, its most frequent colour is `background` and `feature` holds
            /// in the same pixels; then saves it under [`CAPTURES`] and returns the path. Fails, saving nothing, when
            /// they do not hold within the wait.
            fn capture(window: HWND, r: RECT, name: &str, background: &str, feature: impl Fn(&[u8], i32) -> Result<(), String>) -> PathBuf {
                let (w, h) = (r.right - r.left, r.bottom - r.top);
                let inner = client_in(window, r);
                let mut pixels = Vec::new();
                let mut why = String::new();
                let ok = wait_until(WAIT, || {
                    assert_all_its_own(window, r, &format!("{name}: before the capture"));
                    pixels = window_pixels(r.left, r.top, w, h);
                    assert_all_its_own(window, r, &format!("{name}: after the capture"));
                    let main = main_colour(&pixels, w, inner);
                    why = if !painted(&pixels, w, inner) {
                        "the client area is not painted".to_string()
                    } else if main != background {
                        format!("the client area's main colour is {main}, not {background}")
                    } else {
                        feature(&pixels, w).err().unwrap_or_default()
                    };
                    why.is_empty()
                });
                assert!(ok, "{name}: {why}; nothing is saved");
                let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
                let path = Path::new(CAPTURES).join(format!("appearance-{name}-{secs}-{}.bmp", std::process::id()));
                save_bmp(&path, w, h, &pixels);
                println!("{name}, {w} x {h}, is saved as {}", path.display());
                path
            }

            /// 8.1, 10.2: 外观 shows the settings in effect: 跟随系统, the first preset, its colour in the field, no note
            /// and no high-contrast line, the focus on 主题模式.
            /// Writes: the settings window's lines and the launcher's `palette` line, by the launcher at each `QUERY`.
            /// Reads: those lines. No key is sent.
            #[test]
            fn appearance_page_shows_the_settings_in_effect() {
                let _one = serial();
                let _desk = Desk::new();
                let setup = setup("appearance-shows");
                let l = setup.start_test_build();
                let _evidence = Evidence::new("appearance_page_shows_the_settings_in_effect", &setup, &l);
                open_settings(&l, &setup);
                let m = to_appearance(&l, &setup);
                println!("premise: stand-in system light, no high contrast (palette {})", need(&m, "palette"));
                let want = Palette::resolve(ThemeMode::System, Accent::Preset(Preset::Blue), light());
                assert_eq!(need(&m, "palette"), five(&want));
                assert_eq!(need(&m, "settings_palette"), five(&want));
                assert_eq!(need(&m, "settings_page"), "外观");
                assert_eq!(need(&m, "settings_theme"), "0");
                assert_eq!(need(&m, "settings_accent"), "0");
                assert_eq!(need(&m, "settings_custom_text"), "#005FB8");
                assert_eq!(need(&m, "settings_appearance_note"), "");
                assert_eq!(need(&m, "settings_high_contrast_line"), "");
                assert_eq!(need(&m, "settings_appearance_reason"), "");
                assert_eq!(need(&m, "settings_focus"), "theme");
                l.quit();
            }

            /// K-402: End on 主题模式 picks 深色; one save request, `preferences.json` holds it, the open settings window
            /// and the launcher are both in the dark palette, and the input window summoned next is shown in it.
            /// Writes: the store (the file), the launcher (`palette`, `appearance_saves`, `visible`), the window (its
            /// lines), at each `QUERY`. Reads: those lines, read apart, and the decoded file. End is sent once the focus
            /// is seen on 主题模式.
            #[test]
            fn k402_dark_reaches_the_open_settings_window_and_the_summoned_input_window() {
                let _one = serial();
                let _desk = Desk::new();
                let setup = setup("k402");
                let l = setup.start_test_build();
                let _evidence = Evidence::new("k402_dark_reaches_the_open_settings_window_and_the_summoned_input_window", &setup, &l);
                open_settings(&l, &setup);
                let m = to_appearance(&l, &setup);
                let saves = count(&m, "appearance_saves");
                println!("premise: one edit, one save request (appearance_saves {saves} before)");
                press(VK_END);
                let want = five(&Palette::resolve(ThemeMode::Dark, Accent::Preset(Preset::Blue), light()));
                let m = raw_query(&l, &setup, "深色 applied", |m| is(m, "settings_theme", "2") && both_palettes(m, &want));
                assert_eq!(count(&m, "appearance_saves"), saves + 1, "one save request");
                wait_stored(&setup, "the file holds 深色", |p| p.theme == ThemeMode::Dark);
                l.summon();
                let m = raw_query(&l, &setup, "the summoned input window", |m| is(m, "visible", "1"));
                assert_eq!(need(&m, "palette"), want, "the input window's palette");
                assert_eq!(need(&m, "settings_palette"), want, "the settings window's palette");
                assert_eq!(count(&m, "appearance_saves"), saves + 1, "nothing saved by the summon");
                assert!(l.shown(), "the input window is shown");
                l.quit();
            }

            /// K-404: #FFFFFF on 浅色 and #000000 on 深色 are stored as typed and drawn as #767676 and #878787, which
            /// meet 4.5:1, with the note naming the colour drawn.
            /// Writes: the store, the launcher's `palette`, the window's lines. Reads: those, and the decoded file. Every
            /// key goes once its focus is seen; Enter goes once the whole text is seen in the field.
            #[test]
            fn k404_white_on_light_and_black_on_dark_are_adjusted() {
                let _one = serial();
                let _desk = Desk::new();
                let setup = setup("k404");
                let l = setup.start_test_build();
                let _evidence = Evidence::new("k404_white_on_light_and_black_on_dark_are_adjusted", &setup, &l);
                open_settings(&l, &setup);
                to_appearance(&l, &setup);
                println!("premise: K-404 colours as stored, adjusted only when drawn");
                let (white, black) = (rgb!("#FFFFFF"), rgb!("#000000"));
                assert_eq!(palette::adjust(white, palette::background(Shade::Light)).hex(), "#767676", "K-404's light value");
                assert_eq!(palette::adjust(black, palette::background(Shade::Dark)).hex(), "#878787", "K-404's dark value");
                press(VK_DOWN);
                raw_query(&l, &setup, "浅色 applied", |m| is(m, "settings_theme", "1"));
                to_field(&l, &setup);
                type_colour(&l, &setup, "#FFFFFF");
                press(VK_RETURN);
                let want = five(&Palette::resolve(ThemeMode::Light, Accent::Custom(white), light()));
                let m = raw_query(&l, &setup, "#FFFFFF committed on 浅色", |m| is(m, "settings_accent", "8") && both_palettes(m, &want));
                k404_holds(&m, "#767676");
                wait_stored(&setup, "#FFFFFF stored as typed", |p| p.accent == Accent::Custom(white) && p.theme == ThemeMode::Light);
                chord(VK_SHIFT, VK_TAB);
                chord(VK_SHIFT, VK_TAB);
                raw_query(&l, &setup, "the focus back on 主题模式", |m| is(m, "settings_focus", "theme"));
                press(VK_END);
                raw_query(&l, &setup, "深色 applied", |m| is(m, "settings_theme", "2"));
                to_field(&l, &setup);
                type_colour(&l, &setup, "#000000");
                press(VK_RETURN);
                let want = five(&Palette::resolve(ThemeMode::Dark, Accent::Custom(black), light()));
                let m = raw_query(&l, &setup, "#000000 committed on 深色", |m| is(m, "settings_custom_text", "#000000") && both_palettes(m, &want));
                k404_holds(&m, "#878787");
                wait_stored(&setup, "#000000 stored as typed", |p| p.accent == Accent::Custom(black) && p.theme == ThemeMode::Dark);
                l.quit();
            }

            /// REQ-405, R11: `abc` in 自定义颜色 is refused at the close: nothing is written, the field shows the value
            /// in effect, the line says why, and the window stays; a second close closes it.
            /// Writes: the window's lines (`settings_close_seq` once each close returns), the launcher's
            /// `appearance_saves`. Reads: those, the file's bytes (absent kept as a value; once more after the launcher
            /// quit, which catches a write flushed on a normal exit), the window. The close goes once `abc` is seen in
            /// the field.
            #[test]
            fn a_refused_colour_keeps_the_value_and_holds_the_close() {
                let _one = serial();
                let _desk = Desk::new();
                let setup = setup("appearance-refused");
                let l = setup.start_test_build();
                let _evidence = Evidence::new("a_refused_colour_keeps_the_value_and_holds_the_close", &setup, &l);
                let hwnd = open_settings(&l, &setup);
                to_appearance(&l, &setup);
                let m = to_field(&l, &setup);
                let saves = count(&m, "appearance_saves");
                let bytes = prefs_bytes(&setup);
                println!(
                    "premise: the close commits and refuses; a second close closes (preferences.json {} before, appearance_saves {saves})",
                    if bytes.is_some() { "present" } else { "absent" }
                );
                let m = type_colour(&l, &setup, "abc");
                assert_eq!(count(&m, "appearance_saves"), saves, "no save while typing");
                let seq = count(&m, "settings_close_seq");
                assert_eq!(l.command(WM_TEST_SETTINGS, CLOSE), 1);
                let m = raw_query(&l, &setup, "the first close returned", |m| count_of(m, "settings_close_seq") == Some(seq + 1));
                assert_eq!(need(&m, "settings_appearance_reason"), "「abc」不是颜色，请填 #RRGGBB 形式的颜色");
                assert_eq!(need(&m, "settings_custom_text"), "#005FB8", "the field shows the value in effect");
                assert_eq!(need(&m, "settings_hwnd"), (hwnd.0 as usize).to_string(), "the same window");
                assert_eq!(count(&m, "appearance_saves"), saves, "no save request for the refused text");
                assert!(is_shown(hwnd), "the window stays open");
                assert_eq!(prefs_bytes(&setup), bytes, "preferences.json is unchanged");
                assert_eq!(l.command(WM_TEST_SETTINGS, CLOSE), 1);
                assert!(wait_until(WAIT, || live(&l).is_empty()), "a second close closes");
                l.quit();
                assert_eq!(prefs_bytes(&setup), bytes, "preferences.json is unchanged after the launcher quit");
            }

            /// REQ-405, R11: `abc` in 自定义颜色 is refused at a page switch: the window stays on 外观, nothing is
            /// written, the field shows the value in effect and the line says why; the same page command again switches.
            /// Writes: the window's lines and the launcher's `appearance_saves`, by the launcher at each `QUERY`. Reads:
            /// those and the file's bytes (absent kept as a value; once more after the launcher quit, which catches a
            /// write flushed on a normal exit). Each page command goes once `abc` is seen in the field with the focus
            /// there, or once the refusal is seen.
            #[test]
            fn a_refused_colour_holds_a_page_switch() {
                let _one = serial();
                let _desk = Desk::new();
                let setup = setup("appearance-refused-switch");
                let l = setup.start_test_build();
                let _evidence = Evidence::new("a_refused_colour_holds_a_page_switch", &setup, &l);
                open_settings(&l, &setup);
                to_appearance(&l, &setup);
                let m = to_field(&l, &setup);
                let saves = count(&m, "appearance_saves");
                let bytes = prefs_bytes(&setup);
                println!(
                    "premise: the page switch commits and refuses; the next one switches (preferences.json {} before, appearance_saves {saves})",
                    if bytes.is_some() { "present" } else { "absent" }
                );
                let m = type_colour(&l, &setup, "abc");
                assert_eq!(count(&m, "appearance_saves"), saves, "no save while typing");
                assert_eq!(l.command(WM_TEST_SETTINGS, PAGE_LAUNCHER), 1);
                let m = raw_query(&l, &setup, "the refusal shown", |m| m.get("settings_appearance_reason").is_some_and(|r| !r.is_empty()));
                assert_eq!(need(&m, "settings_page"), "外观", "the switch is held");
                assert_eq!(need(&m, "settings_appearance_reason"), "「abc」不是颜色，请填 #RRGGBB 形式的颜色");
                assert_eq!(need(&m, "settings_custom_text"), "#005FB8", "the field shows the value in effect");
                assert_eq!(count(&m, "appearance_saves"), saves, "no save request for the refused text");
                assert_eq!(prefs_bytes(&setup), bytes, "preferences.json is unchanged");
                assert_eq!(l.command(WM_TEST_SETTINGS, PAGE_LAUNCHER), 1);
                let m = raw_query(&l, &setup, "输入窗 shown by the second page command", |m| is(m, "settings_page", "输入窗"));
                assert_eq!(count(&m, "appearance_saves"), saves, "no save request at the second page command");
                assert_eq!(prefs_bytes(&setup), bytes, "preferences.json is still unchanged");
                l.quit();
                assert_eq!(prefs_bytes(&setup), bytes, "preferences.json is unchanged after the launcher quit");
            }

            /// 4: 选择颜色… with the stand-in armed OK commits its colour as the custom accent with one save; armed
            /// cancel, it changes nothing. No system dialog opens.
            /// Writes: the stand-in (`colour_pick`), the store, the launcher's `appearance_saves`, the window's lines.
            /// Reads: those and the decoded file. Space goes once the focus is seen on the button.
            #[test]
            fn the_picker_answer_commits_and_a_cancel_changes_nothing() {
                let _one = serial();
                let _desk = Desk::new();
                let setup = setup("appearance-picker");
                let l = setup.start_test_build();
                let _evidence = Evidence::new("the_picker_answer_commits_and_a_cancel_changes_nothing", &setup, &l);
                open_settings(&l, &setup);
                to_appearance(&l, &setup);
                for _ in 0..3 {
                    press(VK_TAB);
                }
                let m = raw_query(&l, &setup, "the focus on 选择颜色…", |m| is(m, "settings_focus", "pick"));
                let (picks, seen) = colour_pick(&m).expect("the colour_pick line");
                let saves = count(&m, "appearance_saves");
                println!("premise: stand-in picker, no dialog opened (colour_pick {picks} {seen})");
                assert_eq!(l.command(WM_TEST_PICK, ARMED_OK | 0x3A_7B_D5), 1, "the stand-in armed with #3A7BD5");
                press(VK_SPACE);
                let m = raw_query(&l, &setup, "the armed answer taken", |m| {
                    colour_pick(m) == Some((picks + 1, "#3A7BD5".to_string())) && is(m, "settings_accent", "8") && count_of(m, "appearance_saves") == Some(saves + 1)
                });
                assert_eq!(need(&m, "settings_custom_text"), "#3A7BD5");
                let blue = rgb!("#3A7BD5");
                wait_stored(&setup, "the picked colour stored", |p| p.accent == Accent::Custom(blue));
                let bytes = prefs_bytes(&setup);
                assert_eq!(l.command(WM_TEST_PICK, 0), 1, "the stand-in armed with a cancel");
                raw_query(&l, &setup, "the focus still on 选择颜色…", |m| is(m, "settings_focus", "pick"));
                press(VK_SPACE);
                let m = raw_query(&l, &setup, "the cancel taken", |m| colour_pick(m) == Some((picks + 2, "cancel".to_string())));
                assert_eq!(count(&m, "appearance_saves"), saves + 1, "no save for the cancel");
                assert_eq!(need(&m, "settings_accent"), "8");
                assert_eq!(need(&m, "settings_custom_text"), "#3A7BD5");
                assert_eq!(prefs_bytes(&setup), bytes, "preferences.json is unchanged by the cancel");
                l.quit();
            }

            /// S4, path to a shown window: with 跟随系统 and the settings window open, the stand-in system turning dark
            /// and back reaches the window shown in `mode` through the path the system's messages run, with no save.
            /// Writes: the launcher at the seam's return (`palette`, `visible`, `mode`), the window's lines. Reads:
            /// those. The seam goes once the window is seen shown.
            fn look_changes_reach(name: &'static str, mode: &str, summon: impl Fn(&Launcher)) {
                let _one = serial();
                let _desk = Desk::new();
                let setup = setup(name);
                let l = setup.start_test_build();
                let _evidence = Evidence::new(name, &setup, &l);
                open_settings(&l, &setup);
                summon(&l);
                let m = raw_query(&l, &setup, "shown", |m| is(m, "visible", "1") && is(m, "mode", mode));
                let saves = count(&m, "appearance_saves");
                println!("premise: the seam runs the path the system's messages run; path to a shown window (hand check 1 is signal to path)");
                let blue = Accent::Preset(Preset::Blue);
                let dark = five(&Palette::resolve(ThemeMode::System, blue, System { dark: true, high_contrast: None }));
                let light_now = five(&Palette::resolve(ThemeMode::System, blue, light()));
                assert_eq!(need(&m, "palette"), light_now, "light before");
                assert_eq!(l.command(WM_TEST_LOOK, 1), 1);
                raw_query(&l, &setup, "dark reaches the shown window", |m| is(m, "visible", "1") && is(m, "mode", mode) && both_palettes(m, &dark));
                assert!(l.shown(), "still shown in dark");
                assert_eq!(l.command(WM_TEST_LOOK, 0), 1);
                let m = raw_query(&l, &setup, "light reaches the shown window", |m| is(m, "visible", "1") && is(m, "mode", mode) && both_palettes(m, &light_now));
                assert!(l.shown(), "still shown in light");
                assert_eq!(count(&m, "appearance_saves"), saves, "nothing saved");
                l.quit();
            }

            #[test]
            fn system_look_changes_reach_the_shown_input_window() {
                look_changes_reach("system_look_changes_reach_the_shown_input_window", "launcher", |l| {
                    l.summon();
                });
            }

            #[test]
            fn system_look_changes_reach_the_shown_history() {
                look_changes_reach("system_look_changes_reach_the_shown_history", "history", |l| {
                    l.history();
                });
            }

            /// 6, Q14 (a): under the stand-in's high contrast the palette is its single pair whatever the settings say,
            /// the 外观 line shows, the rows and the file stay; off again, the chosen look returns.
            /// Writes: the test (the document), the launcher at each seam's return and `QUERY`. Reads: the lines and the
            /// file's bytes. No key is sent.
            #[test]
            fn high_contrast_takes_the_system_pair_and_keeps_the_settings() {
                let _one = serial();
                let _desk = Desk::new();
                let setup = setup("appearance-high-contrast");
                let l = setup.start_test_build();
                let _evidence = Evidence::new("high_contrast_takes_the_system_pair_and_keeps_the_settings", &setup, &l);
                open_settings(&l, &setup);
                to_appearance(&l, &setup);
                write(&setup, "preferences.json", DARK_GREEN);
                let green = Accent::Preset(Preset::Green);
                let chosen = five(&Palette::resolve(ThemeMode::Dark, green, light()));
                let green_row = accent_row(green).to_string();
                raw_query(&l, &setup, "the document applied", |m| is(m, "settings_theme", "2") && is(m, "settings_accent", &green_row) && both_palettes(m, &chosen));
                let bytes = prefs_bytes(&setup);
                let set = stand_in_set();
                println!("premise: stand-in set black on white, blue highlight");
                let hc = Palette::resolve(ThemeMode::Dark, green, System { dark: false, high_contrast: Some(set) });
                assert_eq!(
                    five(&hc),
                    [set.window, set.window_text, set.window_text, set.highlight, set.highlight_text].map(|c| c.hex()).join("\t"),
                    "Q14 (a): the single pair, the mark in its text colour too, and the highlight pair"
                );
                assert_eq!(l.command(WM_TEST_LOOK, 2), 1);
                let m = raw_query(&l, &setup, "high contrast applied", |m| both_palettes(m, &five(&hc)) && is(m, "settings_high_contrast_line", HIGH_CONTRAST_LINE));
                assert_eq!(need(&m, "settings_theme"), "2", "the mode row stays");
                assert_eq!(need(&m, "settings_accent"), green_row, "the accent row stays");
                assert_eq!(need(&m, "settings_appearance_note"), "", "no note under high contrast");
                assert_eq!(prefs_bytes(&setup), bytes, "preferences.json is unchanged");
                assert_eq!(l.command(WM_TEST_LOOK, 0), 1);
                let m = raw_query(&l, &setup, "the chosen look back", |m| both_palettes(m, &chosen) && is(m, "settings_high_contrast_line", ""));
                assert_eq!(need(&m, "settings_theme"), "2");
                assert_eq!(prefs_bytes(&setup), bytes, "preferences.json is still unchanged");
                l.quit();
            }

            /// 7.1, S7: in the dark palette the item menu is owner-drawn in it, its selection in the selected pair, and
            /// the keyboard chooses: 固定 pins the named action.
            /// Writes: the test (the document), the launcher (`palette`, `menu_drawn`, `menu_selected`, the `menu` line
            /// while the menu is tracked, the view). Reads: those, after the menu is gone and the launcher is in front;
            /// the pin once the view is empty and nothing is attached (T2). The Apps key goes once the results are seen.
            #[test]
            fn menus_draw_in_the_dark_and_choose_by_keyboard() {
                let _one = serial();
                let _desk = Desk::new();
                let setup = setup("menus-dark");
                let l = setup.start_test_build();
                let _evidence = Evidence::new("menus_draw_in_the_dark_and_choose_by_keyboard", &setup, &l);
                write(&setup, "preferences.json", DARK);
                let p = Palette::resolve(ThemeMode::Dark, Accent::Preset(Preset::Blue), light());
                raw_query(&l, &setup, "the dark palette", |m| is(m, "palette", &five(&p)));
                l.summon();
                let s = l.search("suoping");
                assert_eq!(s.actions.first().map(|a| a.kind.as_str()), Some("lock"), "锁屏 first: {:?}", s.actions);
                let m = raw_query(&l, &setup, "no menu yet", |m| !m.contains_key("menu") && m.contains_key("menu_drawn"));
                let (drawn, selected) = (count(&m, "menu_drawn"), count(&m, "menu_selected"));
                println!("premise: owner-drawn menus, keyboard only (menu_drawn {drawn}, menu_selected {selected} before)");
                assert_eq!(l.choose("固定"), ["固定"], "a named row's menu");
                let m = raw_query(&l, &setup, "the menu gone after a selected draw", |m| {
                    !m.contains_key("menu") && count_of(m, "menu_selected").is_some_and(|n| n > selected)
                });
                assert_eq!(pair(&m, "menu_selected"), (p.selected_background.hex(), p.selected_text.hex()), "the selection in the selected pair");
                assert!(count(&m, "menu_drawn") > drawn, "the menu was drawn");
                let last = pair(&m, "menu_drawn");
                assert!(
                    last == (p.background.hex(), p.text.hex()) || last == (p.selected_background.hex(), p.selected_text.hex()),
                    "the last draw in one of the two dark pairs: {last:?}"
                );
                assert!(wait_until(WAIT, || foreground() == l.hwnd), "the launcher in front after the menu; {}", desk_line(l.hwnd, l.pid()));
                // T2: the pin is read from the empty, unattached view.
                l.clear();
                l.wait_shown("the empty unattached view", |s| s.text.is_empty() && s.attached.is_none());
                let s = l.wait_shown("锁屏 pinned", |s| pinned_ids(s) == ["lock"]);
                assert!(s.ran.is_empty(), "nothing ran: {:?}", s.ran);
                l.quit();
            }

            /// R6, T1: a change of the look while the item menu is tracked ends it through `EndMenu`, once, with
            /// nothing chosen; the launcher stays shown in the new palette. After a bounded wait for that, one more
            /// complete state decides, as the comment above the decision says. That the store's message reaches the
            /// window while the menu's loop runs is on no Microsoft page read: with the menu still listed in the light
            /// palette at the deadline the test ends the menu with Esc and prints `PR4-OPEN-CLAIM menu_end:` with what
            /// it sampled. Esc goes only when that state lists the expected menu (固定), and never while a listed menu in
            /// the dark palette may still be ending.
            /// Writes: the test (the document), the launcher (the `menu` line while tracked, `menu_drawn`, `menu_ended`,
            /// `palette`, the view). Reads: those, each from one complete state; the pin and `ran` once the view is
            /// empty and nothing is attached (T2). The Apps key goes once the results are seen; the document is written
            /// once the one-item menu (固定) is seen drawn.
            #[test]
            fn a_look_change_ends_an_open_menu() {
                let _one = serial();
                let _desk = Desk::new();
                let setup = setup("menu-ended");
                let l = setup.start_test_build();
                let _evidence = Evidence::new("a_look_change_ends_an_open_menu", &setup, &l);
                l.summon();
                let s = l.search("suoping");
                assert_eq!(s.actions.first().map(|a| a.kind.as_str()), Some("lock"), "锁屏 first: {:?}", s.actions);
                let m = raw_query(&l, &setup, "no menu yet", |m| !m.contains_key("menu") && m.contains_key("menu_drawn") && m.contains_key("menu_ended"));
                let (drawn, ended) = (count(&m, "menu_drawn"), count(&m, "menu_ended"));
                println!(
                    "premise: EndMenu on a palette change (R6); the store's message reaches the window while the menu is tracked [I], shown here (menu_drawn {drawn}, menu_ended {ended}, palette {})",
                    need(&m, "palette")
                );
                press(VK_APPS);
                l.wait("item menu shown", |s| s.menu.is_some());
                // T1: a fresh draw, so the menu is on the screen and not only listed; the one-item menu of 锁屏.
                let m = raw_query(&l, &setup, "the menu 固定 drawn", |m| is(m, "menu", "固定") && count_of(m, "menu_drawn").is_some_and(|n| n > drawn));
                let light_now = need(&m, "palette").to_string();
                write(&setup, "preferences.json", DARK);
                let want = five(&Palette::resolve(ThemeMode::Dark, Accent::Preset(Preset::Blue), light()));
                // The bounded wait for the normal end; what each complete state sampled showed is kept for the claim.
                let (mut sampled, mut light_listed) = (0u32, 0u32);
                let _ = wait_until(WAIT, || {
                    assert_eq!(l.command(WM_TEST_SETTINGS, QUERY), 1, "the launcher answered the query");
                    let Some(m) = raw_state(&setup) else { return false };
                    sampled += 1;
                    if is(&m, "menu", "固定") && is(&m, "palette", &light_now) {
                        light_listed += 1;
                    }
                    !m.contains_key("menu") && is(&m, "palette", &want)
                });
                // One more complete state decides alone; an unreadable one is read again inside the bounded query.
                let m = raw_query(&l, &setup, "one complete state at the deadline", |_| true);
                let (listed, has_menu) = (is(&m, "menu", "固定"), m.contains_key("menu"));
                let (dark, light_still) = (is(&m, "palette", &want), is(&m, "palette", &light_now));
                // The deadline state decides (a `menu` line other than 固定 fails first, with no Esc):
                // - 固定 and dark: the store's handler wrote dark (and the +1) while tracking had not returned yet. No
                //   Esc: wait one more WAIT for no menu and dark, then the normal path; if it never comes, Esc and fail.
                // - 固定 and light: Esc, the menu gone, a bounded wait for dark, then the final count: unchanged is the
                //   claim, +1 is a late end by the palette path after the sample (passes, the log required), else fail.
                // - no menu and dark: the normal path.
                // - no menu and light: fail; the menu went for a reason the test did not cause.
                if has_menu && !listed {
                    l.quit();
                    panic!("the menu line at the deadline is not the expected menu (固定): {m:?}");
                }
                let m = if listed && dark {
                    let mut last = None;
                    let ended_now = wait_until(WAIT, || {
                        assert_eq!(l.command(WM_TEST_SETTINGS, QUERY), 1, "the launcher answered the query");
                        last = raw_state(&setup);
                        last.as_ref().is_some_and(|m| !m.contains_key("menu") && is(m, "palette", &want))
                    });
                    if !ended_now {
                        press(VK_ESCAPE);
                        raw_query(&l, &setup, "the menu gone after Esc", |m| !m.contains_key("menu"));
                        l.quit();
                        panic!("the menu stayed listed in the dark palette: the change arrived during tracking and the menu did not end; deadline state {m:?}, last state {last:?}");
                    }
                    println!("PR4-OPEN-CLAIM menu_end: seen; the deadline state listed 固定 in the dark palette, and the menu ended within one more wait; the EndMenu count is checked next");
                    last.unwrap()
                } else if listed {
                    press(VK_ESCAPE);
                    raw_query(&l, &setup, "the menu gone after Esc", |m| !m.contains_key("menu"));
                    if !light_still {
                        l.quit();
                        panic!("the menu was listed with the palette {:?}, neither the light one nor the dark one; state {m:?}", m.get("palette"));
                    }
                    let mut last = None;
                    let arrived = wait_until(WAIT, || {
                        assert_eq!(l.command(WM_TEST_SETTINGS, QUERY), 1, "the launcher answered the query");
                        last = raw_state(&setup);
                        last.as_ref().is_some_and(|m| is(m, "palette", &want))
                    });
                    if !arrived {
                        l.quit();
                        panic!("the dark palette never came, after the menu ended either; last state {last:?}");
                    }
                    let after = count(last.as_ref().unwrap(), "menu_ended");
                    if after == ended + 1 {
                        // EndMenu wrote the log line before the count; the writer thread may put it in the file later.
                        wait_log(&l, "the late end logged", |t| t.contains("menu: ended by a change of the look (done)"));
                        l.quit();
                        println!(
                            "PR4-OPEN-CLAIM menu_end: late; the deadline state listed 固定 in the light palette, then the palette path ended the menu before Esc took effect (menu_ended {ended} before, {after} after, the done line logged); the launcher's visibility and the view were not asserted because Esc had been sent"
                        );
                        return;
                    }
                    l.quit();
                    assert_eq!(after, ended, "menu_ended moved by other than one: {last:?}");
                    println!(
                        "PR4-OPEN-CLAIM menu_end: not seen; sampled: the light palette with 固定 listed in {light_listed} of {sampled} complete states during the {} ms wait and in the state at the deadline; the dark palette after Esc ended the menu; menu_ended unchanged ({ended})",
                        WAIT.as_millis()
                    );
                    return;
                } else if dark {
                    println!("PR4-OPEN-CLAIM menu_end: seen; the state at the deadline shows no menu and the dark palette; the EndMenu count is checked next");
                    m
                } else {
                    l.quit();
                    panic!("the menu went with the palette still {:?}, for a reason the test did not cause; state {m:?}", m.get("palette"));
                };
                assert_eq!(count(&m, "menu_ended"), ended + 1, "one EndMenu by the palette path");
                assert!(!m.contains_key("menu"), "no menu line");
                assert_eq!(need(&m, "palette"), want, "the dark palette");
                assert_eq!(need(&m, "visible"), "1", "the launcher stays shown");
                wait_log(&l, "the end logged", |t| t.contains("menu: ended by a change of the look (done)"));
                assert!(wait_until(WAIT, || foreground() == l.hwnd), "the launcher in front after the menu; {}", desk_line(l.hwnd, l.pid()));
                // T2: nothing chosen, read from the empty, unattached view.
                l.clear();
                let s = l.wait_shown("the empty unattached view", |s| s.text.is_empty() && s.attached.is_none());
                assert!(pinned_ids(&s).is_empty(), "nothing pinned: {:?}", pinned_ids(&s));
                assert!(s.ran.is_empty(), "nothing ran: {:?}", s.ran);
                l.quit();
            }

            /// REQ-406: a hand edit of the theme repaints the open window and the launcher with no restart and no click,
            /// and saves nothing. Before it, `refresh_palette` has taken its changed branch no time since the start
            /// (`palette_changes` 0), and a document that changes only 托盘图标 does not make it (still 0, both palettes as
            /// they were); the dark document does (1).
            /// Writes: the test (the documents), the launcher (`palette_changes`, `palette`, the `tray` line, written on
            /// the store's path through `apply_prefs`) and the window at each `QUERY`. Reads: those. No key; each document
            /// goes once the state before it is seen, the tray one once the icon is seen shown.
            #[test]
            fn a_hand_edit_of_the_theme_repaints_without_a_restart() {
                let _one = serial();
                let _desk = Desk::new();
                let setup = setup("appearance-hand-edit");
                let l = setup.start_test_build();
                let _evidence = Evidence::new("a_hand_edit_of_the_theme_repaints_without_a_restart", &setup, &l);
                open_settings(&l, &setup);
                let m = to_appearance(&l, &setup);
                let saves = count(&m, "appearance_saves");
                println!("premise: REQ-406 path, no settings click (appearance_saves {saves}, palette_changes {})", need(&m, "palette_changes"));
                assert_eq!(count(&m, "palette_changes"), 0, "no changed palette since the start");
                // The first refresh since the start, with the look unchanged: a document that changes only 托盘图标.
                tray_shown(&l);
                let m = raw_query(&l, &setup, "the tray icon shown in the state", |m| m.get("tray").is_some_and(|t| t.starts_with("1\t")));
                let before = (need(&m, "palette").to_string(), need(&m, "settings_palette").to_string());
                write(&setup, "preferences.json", r#"{"v":1,"data":{"tray":false}}"#);
                let m = raw_query(&l, &setup, "the tray document applied", |m| m.get("tray").is_some_and(|t| t.starts_with("0\t")));
                assert_eq!(count(&m, "palette_changes"), 0, "an unchanged look takes no changed branch");
                assert_eq!((need(&m, "palette").to_string(), need(&m, "settings_palette").to_string()), before, "both palettes as they were");
                let blue = Accent::Preset(Preset::Blue);
                write(&setup, "preferences.json", DARK);
                let dark = five(&Palette::resolve(ThemeMode::Dark, blue, light()));
                let m = raw_query(&l, &setup, "the dark document shown", |m| is(m, "settings_theme", "2") && both_palettes(m, &dark));
                assert_eq!(count(&m, "palette_changes"), 1, "one changed branch for the dark document");
                write(&setup, "preferences.json", LIGHT);
                let light_now = five(&Palette::resolve(ThemeMode::Light, blue, light()));
                let m = raw_query(&l, &setup, "the light document shown", |m| is(m, "settings_theme", "1") && both_palettes(m, &light_now));
                assert_eq!(count(&m, "appearance_saves"), saves, "nothing saved");
                l.quit();
            }

            /// R5: typed text left in 自定义颜色 at 退出 is dropped: nothing is written, and the log names the field and
            /// never the text.
            /// Writes: the process's exit, the log. Reads: the exit code, the file's bytes (absent kept as a value), the
            /// log after the exit. 退出 goes once the text is seen in the field and the tray is shown.
            #[test]
            fn a_typed_colour_left_at_exit_is_named_in_the_log() {
                let _one = serial();
                let _desk = Desk::new();
                let setup = setup("appearance-exit");
                let mut l = setup.start_test_build();
                let _evidence = Evidence::new("a_typed_colour_left_at_exit_is_named_in_the_log", &setup, &l);
                open_settings(&l, &setup);
                to_appearance(&l, &setup);
                to_field(&l, &setup);
                type_colour(&l, &setup, "#3A7BD5");
                let bytes = prefs_bytes(&setup);
                println!("premise: the exit drops typed text (R5)");
                tray_shown(&l);
                assert_eq!(l.tray(QUIT), 1);
                assert_eq!(l.wait_exit(WAIT), Some(0), "exit 0");
                assert_eq!(prefs_bytes(&setup), bytes, "preferences.json is unchanged");
                let log = l.log_text();
                assert!(log.contains("settings: not committed at close: CustomColour"), "{log}");
                assert!(!log.to_uppercase().contains("3A7BD5"), "the typed text is not logged: {log}");
            }

            /// 8.1, R17, T3, T4: each look of the capture table, from an accepted document written as a hand edit, saved
            /// under [`CAPTURES`] for the owner's look review; never committed. Before each capture the decoded file, both
            /// palettes, the page and its controls are awaited; in the pixels, the client area's main colour is the
            /// palette's background and the page shows its own feature: the page list's selected row in the accent and,
            /// on 常规, both switches drawn as `draw_switch` draws them. The prompts and the item menu are opened once
            /// the dark palette is seen. Whether the grid check accepts the item menu's window is on no page read: when
            /// it does not, `PR4-OPEN-CLAIM item_menu_capture:` is printed and the menu is left to hand check 6.
            /// Writes: the test (the documents), the launcher and the window at each `QUERY`. Reads: those, the decoded
            /// file and the screen's pixels over each window's own rectangle.
            #[test]
            fn appearance_captures_are_saved() {
                let _one = serial();
                let desk = Desk::new();
                let setup = setup("appearance-captures");
                let exe = setup.root.0.join("Apps").join("Tool").join("tool.exe");
                probe_copy(&exe);
                make_lnk(&setup.start_menu.join("Tool.lnk"), &exe, "", None);
                let l = setup.start_test_build();
                let _evidence = Evidence::new("appearance_captures_are_saved", &setup, &l);
                let hwnd = open_settings(&l, &setup);
                let editor_rect = rect_of(desk.editor);
                let aside = EditorAside::new(desk.editor);
                assert_eq!(foreground(), hwnd, "the settings window stays in front with the editor aside; {}", desk_line(l.hwnd, l.pid()));
                let shots: [(&str, &str, usize, &str, isize); 6] = [
                    ("appearance-light", LIGHT, PAGE_APPEARANCE, "外观", 2),
                    ("appearance-dark", DARK, PAGE_APPEARANCE, "外观", 2),
                    ("general-dark", DARK, PAGE_GENERAL, "常规", 0),
                    ("launcher-dark", DARK, PAGE_LAUNCHER, "输入窗", 1),
                    ("k404-light", WHITE_ON_LIGHT, PAGE_APPEARANCE, "外观", 2),
                    ("k404-dark", BLACK_ON_DARK, PAGE_APPEARANCE, "外观", 2),
                ];
                for (name, doc, page, title, row) in shots {
                    write(&setup, "preferences.json", doc);
                    let prefs = doc_prefs(doc);
                    let p = Palette::resolve(prefs.theme, prefs.accent, light());
                    let shade = palette::shade(prefs.theme, false);
                    let accent = palette::accent_use(prefs.accent, shade);
                    let note = if accent.adjusted() { palette::adjusted_note(accent.drawn) } else { String::new() };
                    assert_eq!(l.command(WM_TEST_SETTINGS, page), 1);
                    raw_query(&l, &setup, &format!("{name}: the document, the palettes, the page and its controls"), |m| {
                        let controls = match title {
                            "外观" => {
                                is(m, "settings_theme", &theme_row(prefs.theme).to_string())
                                    && is(m, "settings_accent", &accent_row(prefs.accent).to_string())
                                    && is(m, "settings_custom_text", &accent.chosen.hex())
                                    && is(m, "settings_appearance_note", &note)
                            }
                            // T3: 托盘图标 on and 开机启动's first field off, as PR 3's tests parse the line.
                            "常规" => is(m, "settings_tray", "on") && m.get("settings_autostart").and_then(|a| a.split('\t').next()) == Some("off"),
                            _ => true,
                        };
                        stored_prefs(&setup).as_ref() == Some(&prefs) && both_palettes(m, &five(&p)) && is(m, "settings_page", title) && controls
                    });
                    let r = visible_bounds(hwnd);
                    let selected = p.selected_background.hex();
                    capture(hwnd, r, name, &p.background.hex(), |pixels, width| {
                        page_row_drawn(&l, hwnd, row, &selected, pixels, width, r)?;
                        if title == "常规" {
                            switches_drawn(hwnd, &p, pixels, width, r)?;
                        }
                        Ok(())
                    });
                }
                // The prompts and the item menu, in the dark palette, seen before each opens.
                write(&setup, "preferences.json", DARK);
                let p = Palette::resolve(ThemeMode::Dark, Accent::Preset(Preset::Blue), light());
                raw_query(&l, &setup, "the dark palette for the prompts", |m| is(m, "palette", &five(&p)));
                l.history();
                l.choose_clear("清空全部");
                let prompt = own_prompt(&l).expect("the clear dialog, a prompt of this launcher");
                capture(prompt, visible_bounds(prompt), "clear-dialog-dark", &p.background.hex(), |_, _| Ok(()));
                assert!(wait_until(WAIT, || foreground() == prompt), "the clear dialog in front before Esc");
                press(VK_ESCAPE);
                l.wait("the clear dialog closed", |s| s.dialog.is_none());
                l.wait_shown("the history back", |s| s.mode == "history");
                press(VK_ESCAPE);
                l.wait_hidden("the history hid");
                l.summon();
                let s = l.search("tool");
                let selected = match &s.pick {
                    Some((list, i)) if list == "row" => s.rows.get(*i).map(|r| r.name.as_str()),
                    _ => None,
                };
                assert_eq!(selected, Some("Tool"), "the Tool row selected: {:?}", s.pick);
                l.choose("添加别名…");
                let mut prompt = HWND::default();
                assert!(
                    wait_until(WAIT, || {
                        prompt = own_prompt(&l).unwrap_or_default();
                        !prompt.is_invalid() && foreground() == prompt
                    }),
                    "this launcher's alias prompt in front"
                );
                capture(prompt, visible_bounds(prompt), "alias-prompt-dark", &p.background.hex(), |_, _| Ok(()));
                press(VK_ESCAPE);
                assert!(wait_until(WAIT, || own_prompt(&l).is_none()), "the alias prompt closed");
                l.wait_shown("the input window back", |s| s.menu.is_none());
                let m = raw_query(&l, &setup, "no menu yet", |m| !m.contains_key("menu") && m.contains_key("menu_drawn"));
                let drawn = count(&m, "menu_drawn");
                press(VK_APPS);
                l.wait("item menu shown", |s| s.menu.is_some());
                raw_query(&l, &setup, "the item menu drawn", |m| m.contains_key("menu") && count_of(m, "menu_drawn").is_some_and(|n| n > drawn));
                let mut menu = HWND::default();
                let mut covered = Vec::new();
                let accepted = wait_until(WAIT, || {
                    menu = windows_of_process("#32768", l.pid()).into_iter().find(|h| is_shown(*h)).unwrap_or_default();
                    covered = if menu.is_invalid() { vec![(0, 0)] } else { covered_points(menu, rect_of(menu)) };
                    covered.is_empty()
                });
                if accepted {
                    println!("PR4-OPEN-CLAIM item_menu_capture: seen; the grid check accepts the menu's window");
                    capture(menu, rect_of(menu), "item-menu-dark", &p.background.hex(), |_, _| Ok(()));
                } else {
                    println!(
                        "PR4-OPEN-CLAIM item_menu_capture: the grid check did not accept the menu's window ({}, {} points another window's); no capture, so the item menu's colours are then checked only by hand check 6",
                        if menu.is_invalid() { "no shown #32768 window of the launcher".to_string() } else { describe_window(menu) },
                        covered.len()
                    );
                }
                press(VK_ESCAPE);
                l.wait("the item menu closed", |s| s.menu.is_none());
                drop(aside);
                assert!(wait_until(WAIT, || is_shown(desk.editor)), "the desk's editor shown again");
                let back = rect_of(desk.editor);
                assert_eq!(
                    (back.left, back.top, back.right, back.bottom),
                    (editor_rect.left, editor_rect.top, editor_rect.right, editor_rect.bottom),
                    "the desk's editor where it was"
                );
                l.quit();
            }
        }

        /// 04's PR 7: the 指令 page (REQ-424 to REQ-427). The tests drive the page through its own script seam (a
        /// `commands-script.txt` in the test's data folder, run by `WM_TEST_SETTINGS` 7, as the plan asks for adding
        /// without a real pick or drag) and read its `commands_` lines; the search is read from the launcher itself.
        mod pr7 {
            use super::*;

            /// `TestCommand::Page(PageId::Commands)`: its row in `pages_shown()`.
            const PAGE_COMMANDS: usize = 6 | (7 << 16);
            /// `TestCommand` 7: runs the data folder's `commands-script.txt`.
            const SCRIPT: usize = 7;

            /// One complete state file: every key once (the last line of it), the page's listed rows (`line 1`,
            /// `line 2`) and alias rows in order, and each wrapped label's height with the height its text needs.
            struct Page {
                one: BTreeMap<String, String>,
                rows: Vec<(String, String)>,
                aliases: Vec<String>,
                fits: BTreeMap<String, (i32, i32)>,
                /// Each wrapped label's own text as the control holds it, escaped as the state writes it.
                shown: BTreeMap<String, String>,
            }

            impl Page {
                fn get(&self, key: &str) -> &str {
                    self.one.get(key).map(String::as_str).unwrap_or_else(|| panic!("no {key} line in the state: {:?}", self.one))
                }

                /// The listed row whose line 1 starts with `name`.
                fn row(&self, name: &str) -> &(String, String) {
                    self.rows.iter().find(|r| r.0.split('　').next() == Some(name)).unwrap_or_else(|| panic!("no row {name}: {:?}", self.rows))
                }

                fn names(&self) -> Vec<&str> {
                    self.rows.iter().filter_map(|r| r.0.split('　').next()).collect()
                }
            }

            fn read(setup: &Setup) -> Option<Page> {
                let text = std::fs::read_to_string(setup.state_file()).ok()?;
                if !text.lines().any(|l| l.starts_with("catalog\t")) {
                    return None;
                }
                let mut p = Page { one: BTreeMap::new(), rows: Vec::new(), aliases: Vec::new(), fits: BTreeMap::new(), shown: BTreeMap::new() };
                for line in text.lines() {
                    let Some((k, v)) = line.split_once('\t') else { continue };
                    let rest = v.split_once('\t').map_or("", |(_, r)| r);
                    match k {
                        "commands_row" => {
                            let (a, b) = rest.split_once('\t').unwrap_or((rest, ""));
                            p.rows.push((a.to_string(), b.to_string()));
                        }
                        "commands_alias" => p.aliases.push(rest.to_string()),
                        "commands_fits" => {
                            let label = v.split('\t').next().unwrap_or("").to_string();
                            let (h, need) = rest.split_once('\t').unwrap_or(("0", "0"));
                            p.fits.insert(label, (h.parse().unwrap_or(0), need.parse().unwrap_or(-1)));
                        }
                        "commands_shown" => {
                            let label = v.split('\t').next().unwrap_or("").to_string();
                            p.shown.insert(label, rest.to_string());
                        }
                        _ => {
                            p.one.insert(k.to_string(), v.to_string());
                        }
                    }
                }
                Some(p)
            }

            /// Asks for the state until the 指令 page's lines pass `pred`; panics with the last seen.
            fn page(l: &Launcher, setup: &Setup, what: &str, pred: impl Fn(&Page) -> bool) -> Page {
                let mut last = None;
                let ok = wait_until(WAIT, || {
                    assert_eq!(l.command(WM_TEST_SETTINGS, QUERY), 1, "the launcher answered the query");
                    last = read(setup).filter(|p| p.one.contains_key("commands_count"));
                    last.as_ref().is_some_and(&pred)
                });
                match last {
                    Some(p) if ok => p,
                    last => {
                        let seen = last.map(|p| format!("{:?}\nrows {:?}\naliases {:?}", p.one, p.rows, p.aliases));
                        panic!("{what}: not reached; last state {seen:?}\n{}\n{}", desk_line(l.hwnd, l.pid()), desk_report())
                    }
                }
            }

            /// Waits until `g`'s file decodes to a value that passes `pred`: the store's writer may replace the file a
            /// moment after the page showed the change. Returns that value.
            fn file_until(setup: &Setup, g: Group, what: &str, pred: impl Fn(&Value) -> bool) -> Value {
                let mut last = None;
                let ok = wait_until(WAIT, || {
                    last = std::fs::read_to_string(setup.data.join(g.file())).ok().and_then(|t| decode(g, &t).ok());
                    last.as_ref().is_some_and(&pred)
                });
                assert!(ok, "{what}: the file never held it; last decoded {last:?}");
                last.unwrap()
            }

            /// Whether `label` is as high as its wrapped text needs, and that is more than nothing.
            fn whole(p: &Page, label: &str) -> bool {
                p.fits.get(label).is_some_and(|(h, need)| *need > 0 && h >= need)
            }

            /// A state value back to its text: `\n`, `\r`, `\t` and `\\` as the state escapes them.
            fn unescape(s: &str) -> String {
                let mut out = String::new();
                let mut it = s.chars();
                while let Some(c) = it.next() {
                    if c != '\\' {
                        out.push(c);
                        continue;
                    }
                    match it.next() {
                        Some('n') => out.push('\n'),
                        Some('r') => out.push('\r'),
                        Some('t') => out.push('\t'),
                        Some(other) => out.push(other),
                        None => out.push('\\'),
                    }
                }
                out
            }

            /// The label `label` holds `logical` (escaped, as the state writes it) broken into lines by the page: the
            /// same characters once whitespace is set aside, nothing replaced by U+FFFD, and the page's own CR-LF
            /// breaks in it, more lines than the logical text has.
            fn assert_shown(p: &Page, label: &str, logical: &str) {
                let shown = unescape(p.shown.get(label).unwrap_or_else(|| panic!("no commands_shown {label}: {:?}", p.shown)));
                let logical = unescape(logical);
                let bare = |s: &str| s.chars().filter(|c| !c.is_whitespace()).collect::<String>();
                assert!(!shown.contains('\u{FFFD}'), "{label}: a character was lost: {shown:?}");
                assert_eq!(bare(&shown), bare(&logical), "{label}: the control holds the whole text");
                assert!(shown.contains("\r\n"), "{label}: the page broke it into lines: {shown:?}");
                assert!(shown.split("\r\n").count() > logical.split('\n').count(), "{label}: wrapped, not only its own lines: {shown:?}");
            }

            /// Runs the page's script steps, each `(step, argument)`; every step must name something on the page.
            fn run(l: &Launcher, setup: &Setup, steps: &[(&str, &str)]) {
                let text = steps.iter().fold(String::new(), |mut t, (s, a)| {
                    t.push_str(s);
                    t.push('\t');
                    t.push_str(a);
                    t.push('\n');
                    t
                });
                std::fs::write(setup.data.join("commands-script.txt"), text).unwrap();
                assert_eq!(l.command(WM_TEST_SETTINGS, SCRIPT), 1, "the script ran: {steps:?}");
            }

            /// Shows 指令 in the open settings window.
            fn to_commands(l: &Launcher, setup: &Setup) -> Page {
                assert_eq!(l.command(WM_TEST_SETTINGS, PAGE_COMMANDS), 1);
                page(l, setup, "the 指令 page", |p| p.one.get("settings_page").is_some_and(|v| v == "指令"))
            }

            /// Clears and hides the input window.
            fn hide(l: &Launcher) {
                l.clear();
                press(VK_ESCAPE);
                l.wait_hidden("the input window hidden");
            }

            /// The names the launcher finds for `q`, from an empty input.
            fn found(l: &Launcher, q: &str) -> kit::State {
                l.clear();
                l.search(q)
            }

            /// K-419: two apps pinned on 指令, the second with an alias, then the second disabled there: neither its name
            /// nor its alias finds it and it is not in the pinned area; enabled again, it is back after the first pin
            /// and its alias finds it.
            #[test]
            fn k419_a_disabled_app_is_hidden_and_comes_back_in_its_place() {
                let _one = serial();
                let _desk = Desk::new();
                let setup = setup("pr7-k419");
                for (name, exe) in [("Alpha Tool", "alpha.exe"), ("Bravo Tool", "bravo.exe")] {
                    let exe = setup.root.0.join("Apps").join(exe);
                    probe_copy(&exe);
                    make_lnk(&setup.start_menu.join(format!("{name}.lnk")), &exe, "", None);
                }
                let l = setup.start_test_build();
                let _evidence = Evidence::new("k419_a_disabled_app_is_hidden_and_comes_back_in_its_place", &setup, &l);
                open_settings(&l, &setup);
                to_commands(&l, &setup);
                run(&l, &setup, &[("query", "Alpha Tool")]);
                page(&l, &setup, "the catalog listed", |p| p.names().contains(&"Alpha Tool"));
                run(
                    &l,
                    &setup,
                    &[
                        ("query", "Bravo Tool"),
                        ("select", "Bravo Tool"),
                        ("click", "固定"),
                        ("query", "Alpha Tool"),
                        ("select", "Alpha Tool"),
                        ("click", "固定"),
                        ("alias_text", "zqalpha"),
                        ("click", "新增别名"),
                        ("click", "停用"),
                    ],
                );
                let p = page(&l, &setup, "Alpha Tool disabled", |p| p.get("commands_disable") == "启用");
                let (line1, line2) = p.row("Alpha Tool");
                assert!(line1.contains("已固定") && line1.contains("已停用"), "{line1}");
                assert!(line2.contains("别名：zqalpha"), "{line2}");
                assert_eq!(p.get("commands_pin"), "取消固定");
                assert!(p.aliases.iter().any(|a| a.starts_with("zqalpha　→　Alpha Tool")), "{:?}", p.aliases);
                // REQ-424: the selected row whole, under the overview, as high as its wrapped text needs.
                let details = p.get("commands_details");
                assert!(details.starts_with("名称：Alpha Tool\\n类别：系统条目　·　已固定、已停用"), "{details}");
                assert!(details.contains("别名：zqalpha"), "{details}");
                assert!(whole(&p, "details"), "the details are not cut: {:?}", p.fits);
                file_until(&setup, Group::Preferences, "the disabled set saved", |v| {
                    matches!(v, Value::Preferences(p) if p.disabled_entries.iter().any(|k| k.as_str().to_lowercase().contains("alpha")))
                });

                let s = l.summon();
                assert_eq!(s.section("Pinned"), ["Bravo Tool"], "K-419: not in the pinned area");
                assert!(!found(&l, "alpha").names().contains(&"Alpha Tool"), "K-419: its name finds nothing");
                assert!(!found(&l, "zqalpha").names().contains(&"Alpha Tool"), "K-419: its alias finds nothing");
                hide(&l);

                run(&l, &setup, &[("query", "Alpha Tool"), ("select", "Alpha Tool"), ("click", "启用")]);
                page(&l, &setup, "Alpha Tool enabled", |p| p.get("commands_disable") == "停用");
                let s = l.summon();
                assert_eq!(s.section("Pinned"), ["Bravo Tool", "Alpha Tool"], "K-419: back in its place");
                assert_eq!(found(&l, "zqalpha").names().first(), Some(&"Alpha Tool"), "K-419: the alias finds it again");
                hide(&l);
                l.quit();
            }

            /// K-420: 关机 disabled on 指令 is no longer found and 03's `actions.json` holds it; 设置 refuses 停用 and is
            /// still found.
            #[test]
            fn k420_a_disabled_action_is_not_found_and_settings_refuses() {
                let _one = serial();
                let _desk = Desk::new();
                let setup = setup("pr7-k420");
                let l = setup.start_test_build();
                let _evidence = Evidence::new("k420_a_disabled_action_is_not_found_and_settings_refuses", &setup, &l);
                l.summon();
                let before = found(&l, "shutdown");
                assert!(before.actions.iter().any(|a| a.kind == "shut-down"), "premise: shutdown finds 关机: {:?}", before.actions);
                hide(&l);
                open_settings(&l, &setup);
                to_commands(&l, &setup);
                run(&l, &setup, &[("query", "关机"), ("select", "关机"), ("click", "停用")]);
                let p = page(&l, &setup, "关机 disabled", |p| p.get("commands_disable") == "启用");
                assert!(p.row("关机").0.contains("已停用"), "{:?}", p.row("关机"));
                // 03's own switch holds it (`Builtin` is 03's type, not a dependency of these tests: read by its name).
                file_until(&setup, Group::Actions, "03's switch saved", |v| {
                    matches!(v, Value::Actions(a) if a.disabled.iter().any(|b| format!("{b:?}").contains("ShutDown")))
                });

                run(&l, &setup, &[("query", "设置"), ("select", "设置"), ("click", "停用")]);
                let p = page(&l, &setup, "设置 refused", |p| p.get("commands_status") == "「设置」不能停用。");
                assert!(!p.row("设置").0.contains("已停用"), "{:?}", p.row("设置"));

                l.summon();
                let after = found(&l, "shutdown");
                assert!(!after.actions.iter().any(|a| a.kind == "shut-down"), "K-420: 关机 is not found: {:?}", after.actions);
                let settings = found(&l, "shezhi");
                assert!(settings.actions.iter().any(|a| a.kind == "settings"), "K-420: 设置 stays: {:?}", settings.actions);
                hide(&l);
                l.quit();
            }

            /// The 指令 page's first paint draws rows that have no second line (every named action) and the launcher
            /// lives on: from the page's showing it answers a query every 100 ms for 2 s. Before the fix the row
            /// drawing handed DrawTextW an empty buffer inside WM_DRAWITEM, and the launcher ended about 140 ms after
            /// the page showed (exit code 0xC000041D, an exception in a window callback).
            #[test]
            fn the_page_draws_rows_without_a_second_line_and_the_launcher_lives_on() {
                let _one = serial();
                let _desk = Desk::new();
                let setup = setup("pr7-paint");
                let l = setup.start_test_build();
                let _evidence = Evidence::new("the_page_draws_rows_without_a_second_line_and_the_launcher_lives_on", &setup, &l);
                open_settings(&l, &setup);
                let p = to_commands(&l, &setup);
                assert!(p.rows.iter().any(|(_, line2)| line2.is_empty()), "premise: a listed row has no second line: {:?}", p.rows);
                for i in 0..20 {
                    std::thread::sleep(Duration::from_millis(100));
                    assert_eq!(l.command(WM_TEST_SETTINGS, QUERY), 1, "the launcher answered query {i} after the page showed");
                }
                l.quit();
            }

            /// K-421: a file added twice is one user item and the second add says so; a drop of a new file with one
            /// already there adds the new one and counts the other.
            #[test]
            fn k421_the_same_file_added_twice_is_one_user_item() {
                let _one = serial();
                let _desk = Desk::new();
                let setup = setup("pr7-k421");
                let notes = setup.root.dir("资料").join("notes.txt");
                let plan = setup.root.dir("资料").join("plan.txt");
                std::fs::write(&notes, b"K-421").unwrap();
                std::fs::write(&plan, b"K-421").unwrap();
                let (notes_s, plan_s) = (notes.display().to_string(), plan.display().to_string());
                let l = setup.start_test_build();
                let _evidence = Evidence::new("k421_the_same_file_added_twice_is_one_user_item", &setup, &l);
                open_settings(&l, &setup);
                to_commands(&l, &setup);
                run(&l, &setup, &[("drop", &notes_s)]);
                page(&l, &setup, "the first add", |p| p.get("commands_status") == "已添加 1 个条目。");
                run(&l, &setup, &[("drop", &notes_s)]);
                page(&l, &setup, "the second add", |p| p.get("commands_status") == "「notes.txt」已经在自添条目里。");
                run(&l, &setup, &[("drop", &notes_s), ("drop", &plan_s)]);
                page(&l, &setup, "a drop of two", |p| p.get("commands_status") == "已添加 1 个条目，1 个已经存在。");
                run(&l, &setup, &[("filter", "2")]);
                let p = page(&l, &setup, "自添条目", |p| p.get("commands_filter") == "自添条目");
                assert_eq!(p.names(), ["notes.txt", "plan.txt"], "K-421: one item each");

                l.summon();
                let s = found(&l, "notes");
                assert_eq!(s.names().iter().filter(|n| **n == "notes.txt").count(), 1, "K-421: found once: {:?}", s.names());
                hide(&l);
                l.quit();
            }

            /// SAFE-404: 移除 opens the confirm row with the focus on 取消, so Enter keeps the item; only the row's own
            /// 移除 removes it.
            #[test]
            fn removing_a_user_item_asks_first_and_enter_keeps_it() {
                let _one = serial();
                let _desk = Desk::new();
                let setup = setup("pr7-confirm");
                let old = setup.root.dir("资料").join("old.txt");
                std::fs::write(&old, b"SAFE-404").unwrap();
                setup.write_user_data(&user_with(&[(&old, false)]));
                let l = setup.start_test_build();
                let _evidence = Evidence::new("removing_a_user_item_asks_first_and_enter_keeps_it", &setup, &l);
                let hwnd = open_settings(&l, &setup);
                to_commands(&l, &setup);
                run(&l, &setup, &[("filter", "2"), ("select", "old.txt"), ("click", "移除")]);
                let p = page(&l, &setup, "the confirm row", |p| p.get("commands_confirm").starts_with("1\t"));
                assert_eq!(p.get("commands_confirm"), "1\t移除自添条目「old.txt」？它的别名、固定与使用历史会一并删除。");
                assert_eq!(p.get("commands_focus"), "confirm_cancel", "SAFE-404: 取消 is the default");
                assert!(wait_until(WAIT, || foreground() == hwnd), "the settings window in front\n{}", desk_report());
                press(VK_RETURN);
                let p = page(&l, &setup, "the row closed by Enter", |p| p.get("commands_confirm").starts_with("0\t"));
                assert_eq!(p.names(), ["old.txt"], "Enter on 取消 keeps the item");

                run(&l, &setup, &[("select", "old.txt"), ("click", "移除"), ("confirm", "")]);
                let p = page(&l, &setup, "the item removed", |p| p.get("commands_status") == "已移除 1 个自添条目。");
                assert!(p.names().is_empty(), "{:?}", p.rows);
                l.quit();
            }

            /// Asks for the state until one complete state, with or without a settings window, passes `pred`.
            fn any_state(l: &Launcher, setup: &Setup, what: &str, pred: impl Fn(&Page) -> bool) -> Page {
                let mut last = None;
                let ok = wait_until(WAIT, || {
                    assert_eq!(l.command(WM_TEST_SETTINGS, QUERY), 1, "the launcher answered the query");
                    last = read(setup);
                    last.as_ref().is_some_and(&pred)
                });
                match last {
                    Some(p) if ok => p,
                    last => panic!("{what}: not reached; last state {:?}\n{}", last.map(|p| p.one), desk_report()),
                }
            }

            /// Review finding 1, the owner's regression test: 移除全部失效项 opened for two missing files, one of which
            /// comes back while the row is open. 全部移除 then checks them again and removes nothing: the row asks
            /// again for the one still missing, and only that one goes; the one that came back keeps its entry.
            #[test]
            fn bulk_removal_checks_again_and_keeps_an_item_that_came_back() {
                let _one = serial();
                let _desk = Desk::new();
                let setup = setup("pr7-bulk");
                let back = setup.root.dir("资料").join("back.txt");
                let gone = setup.root.dir("资料").join("gone.txt");
                setup.write_user_data(&user_with(&[(&back, false), (&gone, false)]));
                let l = setup.start_test_build();
                let _evidence = Evidence::new("bulk_removal_checks_again_and_keeps_an_item_that_came_back", &setup, &l);
                open_settings(&l, &setup);
                to_commands(&l, &setup);
                run(&l, &setup, &[("filter", "2")]);
                page(&l, &setup, "both items failed", |p| p.rows.len() == 2 && p.rows.iter().all(|r| r.0.contains("已失效")));
                run(&l, &setup, &[("click", "移除全部失效项")]);
                page(&l, &setup, "the confirm row for two", |p| p.get("commands_confirm").starts_with("1\t移除全部 2 个"));
                std::fs::write(&back, b"back").unwrap();
                run(&l, &setup, &[("confirm", "")]);
                let p = page(&l, &setup, "asked again for one", |p| p.get("commands_confirm").starts_with("1\t移除全部 1 个"));
                assert_eq!(p.get("commands_status"), "已失效的条目有变化，请重新确认。");
                assert_eq!(p.names(), ["back.txt", "gone.txt"], "nothing removed on the first 全部移除");
                assert!(!p.row("back.txt").0.contains("已失效"), "01's session took the check: {:?}", p.row("back.txt"));
                assert_eq!(p.get("commands_kept").split('\t').nth(5), Some("0"), "no check waits: {}", p.get("commands_kept"));
                run(&l, &setup, &[("confirm", "")]);
                let p = page(&l, &setup, "the missing one removed", |p| p.get("commands_status") == "已移除 1 个自添条目。");
                assert_eq!(p.names(), ["back.txt"], "the item that came back stays");
                l.quit();
            }

            /// Review finding 2: the window closed on 指令, with a confirm row open, keeps nothing of the page; a
            /// catalog change after the close finds no page to refresh; the window opened again holds no 指令 state
            /// until 指令 is shown, and then shows it fresh.
            #[test]
            fn closing_on_commands_lets_go_of_the_page() {
                let _one = serial();
                let _desk = Desk::new();
                let setup = setup("pr7-close");
                let keep = setup.root.dir("资料").join("keep.txt");
                std::fs::write(&keep, b"keep").unwrap();
                setup.write_user_data(&user_with(&[(&keep, false)]));
                let l = setup.start_test_build();
                let _evidence = Evidence::new("closing_on_commands_lets_go_of_the_page", &setup, &l);
                open_settings(&l, &setup);
                to_commands(&l, &setup);
                run(&l, &setup, &[("filter", "2"), ("select", "keep.txt"), ("click", "移除")]);
                let p = page(&l, &setup, "the confirm row open", |p| p.get("commands_confirm").starts_with("1\t"));
                assert!(p.get("commands_kept").starts_with("1\t"), "{}", p.get("commands_kept"));
                assert_eq!(l.command(WM_TEST_SETTINGS, CLOSE), 1);
                assert!(wait_until(WAIT, || live(&l).is_empty()), "closed");
                let nothing = "0\t0\t0\t0\t0\t0";
                any_state(&l, &setup, "let go at the close", |p| p.one.get("commands_kept").is_some_and(|v| v == nothing));
                let before = l.state().entries;
                let exe = setup.root.0.join("Apps").join("late.exe");
                probe_copy(&exe);
                make_lnk(&setup.start_menu.join("Late Tool.lnk"), &exe, "", None);
                l.wait("the catalog changed after the close", |s| s.entries > before);
                let p = any_state(&l, &setup, "still nothing after the catalog change", |p| p.one.contains_key("commands_kept"));
                assert_eq!(p.get("commands_kept"), nothing, "a refresh after the close built nothing");
                open_settings(&l, &setup);
                let p = any_state(&l, &setup, "opened on 输入窗", |p| p.one.get("settings_page").is_some_and(|v| v == "输入窗"));
                assert_eq!(p.get("commands_kept"), nothing, "another page holds no 指令 state");
                let p = to_commands(&l, &setup);
                assert_eq!(p.get("commands_confirm"), "0\t", "no confirm row carried over");
                assert_eq!(p.get("commands_query"), "");
                l.quit();
            }

            /// Review finding 4: a user item with a long name; its confirm question is measured and wrapped, so the
            /// warning after the name is not cut; the details under the overview show its whole path. The name has a
            /// long segment with no break in it and a supplementary character (U+20000): the labels themselves hold
            /// the whole text, broken into lines, with no character halved.
            #[test]
            fn a_long_name_keeps_the_whole_warning_and_details() {
                let _one = serial();
                let _desk = Desk::new();
                let setup = setup("pr7-long");
                let name = format!("{}{}\u{20000}{}.txt", "很长的自添条目名称".repeat(4), "LongUnbrokenSegment".repeat(6), "名称");
                let item = setup.root.dir("资料").join(&name);
                std::fs::write(&item, b"long").unwrap();
                setup.write_user_data(&user_with(&[(&item, false)]));
                let l = setup.start_test_build();
                let _evidence = Evidence::new("a_long_name_keeps_the_whole_warning_and_details", &setup, &l);
                open_settings(&l, &setup);
                to_commands(&l, &setup);
                run(&l, &setup, &[("filter", "2"), ("select", &name)]);
                let p = page(&l, &setup, "the details", |p| p.get("commands_details").starts_with(&format!("名称：{name}")));
                assert!(p.get("commands_details").contains(&format!("位置：{}", item.display()).replace('\\', "\\\\")), "{}", p.get("commands_details"));
                assert!(whole(&p, "details"), "the details are not cut: {:?}", p.fits);
                assert_shown(&p, "details", p.get("commands_details"));
                run(&l, &setup, &[("click", "移除")]);
                let p = page(&l, &setup, "the confirm row", |p| p.get("commands_confirm").starts_with("1\t"));
                assert!(p.get("commands_confirm").ends_with("它的别名、固定与使用历史会一并删除。"), "{}", p.get("commands_confirm"));
                assert!(whole(&p, "confirm"), "the warning is not cut: {:?}", p.fits);
                assert!(p.fits["confirm"].1 > p.fits["status"].0, "premise: the question takes more than one line: {:?}", p.fits);
                assert_shown(&p, "confirm", &p.get("commands_confirm")["1\t".len()..]);
                l.quit();
            }

            /// The `commands_kept` field that says a check is pending.
            fn checking(p: &Page) -> &str {
                p.get("commands_kept").split('\t').nth(5).unwrap_or("")
            }

            /// The test-only fault signals: whether the check's thread is held with its answer, whether a wake was skipped.
            fn faults(p: &Page) -> (bool, bool) {
                let mut f = p.get("commands_faults").split('\t').map(|v| v == "1");
                (f.next().unwrap_or(false), f.next().unwrap_or(false))
            }

            /// Re-check B1 to B3, the review's schedule: a.txt and b.txt missing, 全部移除 accepted, its check held
            /// after it has found both absent. While it is held, a second 移除全部失效项 is refused; a.txt comes back,
            /// is removed on its own and added again, pinned and given an alias. Released, the old answer is stale:
            /// nothing is removed, the replacement keeps its pin and alias, and the row asks again for b.txt alone.
            #[test]
            fn a_held_answer_after_a_change_removes_nothing() {
                let _one = serial();
                let _desk = Desk::new();
                let setup = setup("pr7-hold");
                let a = setup.root.dir("资料").join("a.txt");
                let b = setup.root.dir("资料").join("b.txt");
                let a_s = a.display().to_string();
                setup.write_user_data(&user_with(&[(&a, false), (&b, false)]));
                let l = setup.start_test_build();
                let _evidence = Evidence::new("a_held_answer_after_a_change_removes_nothing", &setup, &l);
                open_settings(&l, &setup);
                to_commands(&l, &setup);
                run(&l, &setup, &[("filter", "2")]);
                page(&l, &setup, "both items failed", |p| p.rows.len() == 2 && p.rows.iter().all(|r| r.0.contains("已失效")));
                run(&l, &setup, &[("hold_check", ""), ("click", "移除全部失效项")]);
                page(&l, &setup, "the confirm row for two", |p| p.get("commands_confirm").starts_with("1\t移除全部 2 个"));
                run(&l, &setup, &[("confirm", "")]);
                // The thread has its answer (both absent) and is held with it, before anything changes.
                let p = page(&l, &setup, "the answer held", |p| faults(p).0);
                assert_eq!(p.get("commands_status"), "正在确认这些条目是否仍然失效…");
                assert_eq!(checking(&p), "1", "B2: one check pending: {}", p.get("commands_kept"));
                run(&l, &setup, &[("click", "移除全部失效项")]);
                let p = page(&l, &setup, "a second 移除全部失效项 refused", |p| p.get("commands_status") == "上一次的确认还没有结束，不能再次确认。切换到其他页面再回来，或重新打开设置，即可重新开始。");
                assert!(p.get("commands_confirm").starts_with("0\t"), "B2: no second row while one check is pending");

                std::fs::write(&a, b"back").unwrap();
                run(&l, &setup, &[("select", "a.txt"), ("click", "移除"), ("confirm", "")]);
                page(&l, &setup, "a.txt removed on its own", |p| p.names() == ["b.txt"]);
                run(&l, &setup, &[("drop", &a_s)]);
                page(&l, &setup, "a.txt added again", |p| p.get("commands_status") == "已添加 1 个条目。" && p.names().contains(&"a.txt"));
                run(&l, &setup, &[("select", "a.txt"), ("click", "固定"), ("alias_text", "zqa"), ("click", "新增别名")]);
                let p = page(&l, &setup, "the replacement pinned with an alias", |p| {
                    p.rows.iter().any(|r| r.0.starts_with("a.txt") && r.0.contains("已固定")) && p.aliases.iter().any(|a| a.starts_with("zqa　→　a.txt"))
                });
                assert_eq!(checking(&p), "1", "still pending: {}", p.get("commands_kept"));
                assert!(faults(&p).0, "still held with its answer");

                run(&l, &setup, &[("release_check", "")]);
                let p = page(&l, &setup, "the stale answer dropped", |p| p.get("commands_confirm").starts_with("1\t移除全部 1 个"));
                assert_eq!(p.get("commands_status"), "已失效的条目有变化，请重新确认。");
                assert_eq!(p.names(), ["a.txt", "b.txt"], "B1: nothing removed by the stale answer");
                let (line1, line2) = p.row("a.txt");
                assert!(line1.contains("已固定") && !line1.contains("已失效"), "the replacement and its pin survive: {line1}");
                assert!(line2.contains("别名：zqa"), "and its alias: {line2}");
                assert_eq!(checking(&p), "0", "B3: the pending check ended: {}", p.get("commands_kept"));
                run(&l, &setup, &[("confirm", "")]);
                let p = page(&l, &setup, "b.txt removed", |p| p.get("commands_status") == "已移除 1 个自添条目。");
                assert_eq!(p.names(), ["a.txt"], "only the item still missing goes");
                l.quit();
            }

            /// Re-check B3, a failed post: the check's wake is lost once. The answer waits in its channel; the page's
            /// next step takes it, removes the two surely missing items and ends the pending check.
            #[test]
            fn a_lost_wake_is_made_up_at_the_next_step() {
                let _one = serial();
                let _desk = Desk::new();
                let setup = setup("pr7-wake");
                let c = setup.root.dir("资料").join("c.txt");
                let d = setup.root.dir("资料").join("d.txt");
                setup.write_user_data(&user_with(&[(&c, false), (&d, false)]));
                let l = setup.start_test_build();
                let _evidence = Evidence::new("a_lost_wake_is_made_up_at_the_next_step", &setup, &l);
                open_settings(&l, &setup);
                to_commands(&l, &setup);
                run(&l, &setup, &[("filter", "2")]);
                page(&l, &setup, "both items failed", |p| p.rows.len() == 2 && p.rows.iter().all(|r| r.0.contains("已失效")));
                run(&l, &setup, &[("lose_wake", ""), ("hold_taking", ""), ("click", "移除全部失效项")]);
                page(&l, &setup, "the confirm row for two", |p| p.get("commands_confirm").starts_with("1\t移除全部 2 个"));
                run(&l, &setup, &[("confirm", "")]);
                // The thread sent its answer and skipped the wake; the page takes no answer until the test lets it, so
                // what is seen here is the state with the answer waiting and no wake.
                let p = page(&l, &setup, "the wake skipped", |p| faults(p).1);
                assert_eq!(p.get("commands_status"), "正在确认这些条目是否仍然失效…", "nothing took the answer without a wake");
                assert_eq!(checking(&p), "1", "{}", p.get("commands_kept"));
                assert_eq!(p.names(), ["c.txt", "d.txt"]);
                // Let go, then the next step of the page takes the answer.
                run(&l, &setup, &[("release_taking", ""), ("query", "")]);
                let p = page(&l, &setup, "the next step took the answer", |p| p.get("commands_status") == "已移除 2 个自添条目。");
                assert!(p.names().is_empty(), "{:?}", p.rows);
                assert_eq!(checking(&p), "0", "B3: the pending check ended: {}", p.get("commands_kept"));
                l.quit();
            }

            /// Review 4, SAFE-404: 移除 opened for a.txt, then a drop adds c.txt, which moves the revision. The click on
            /// the row's 移除 removes nothing: the row is shown again with the focus on 取消, its default. Accepted
            /// again, a.txt goes.
            #[test]
            fn a_stale_remove_click_asks_again_with_the_focus_on_cancel() {
                let _one = serial();
                let _desk = Desk::new();
                let setup = setup("pr7-stale");
                let a = setup.root.dir("资料").join("a.txt");
                let b = setup.root.dir("资料").join("b.txt");
                let c = setup.root.dir("资料").join("c.txt");
                for f in [&a, &b, &c] {
                    std::fs::write(f, b"stale").unwrap();
                }
                let c_s = c.display().to_string();
                setup.write_user_data(&user_with(&[(&a, false), (&b, false)]));
                let l = setup.start_test_build();
                let _evidence = Evidence::new("a_stale_remove_click_asks_again_with_the_focus_on_cancel", &setup, &l);
                open_settings(&l, &setup);
                to_commands(&l, &setup);
                run(&l, &setup, &[("filter", "2"), ("select", "a.txt"), ("click", "移除")]);
                page(&l, &setup, "the confirm row for a.txt", |p| p.get("commands_confirm").starts_with("1\t移除自添条目「a.txt」"));
                run(&l, &setup, &[("drop", &c_s)]);
                let p = page(&l, &setup, "c.txt added, the row still open", |p| p.names().contains(&"c.txt"));
                assert!(p.get("commands_confirm").starts_with("1\t移除自添条目「a.txt」"), "{}", p.get("commands_confirm"));
                run(&l, &setup, &[("confirm", "")]);
                let p = page(&l, &setup, "the row shown again", |p| p.get("commands_status") == "这个条目有变化，请重新确认。");
                assert!(p.get("commands_confirm").starts_with("1\t移除自添条目「a.txt」"), "{}", p.get("commands_confirm"));
                assert_eq!(p.get("commands_focus"), "confirm_cancel", "SAFE-404: 取消 keeps the focus");
                assert_eq!(p.names(), ["a.txt", "b.txt", "c.txt"], "nothing removed by the stale click");
                run(&l, &setup, &[("confirm", "")]);
                let p = page(&l, &setup, "a.txt removed", |p| p.get("commands_status") == "已移除 1 个自添条目。");
                assert_eq!(p.names(), ["b.txt", "c.txt"]);
                assert_eq!(p.get("commands_focus"), "list", "with no row open, the list has the focus");
                l.quit();
            }

            /// Review 4: 全部移除 for missing a.txt, its check held with its answer; the person opens 移除 for a.txt.
            /// Released, the answer removes a.txt, and the 移除 row closes with it: no row asks for an item that is gone.
            #[test]
            fn a_remove_row_closes_when_the_check_removes_its_item() {
                let _one = serial();
                let _desk = Desk::new();
                let setup = setup("pr7-dead");
                let a = setup.root.dir("资料").join("a.txt");
                setup.write_user_data(&user_with(&[(&a, false)]));
                let l = setup.start_test_build();
                let _evidence = Evidence::new("a_remove_row_closes_when_the_check_removes_its_item", &setup, &l);
                open_settings(&l, &setup);
                to_commands(&l, &setup);
                run(&l, &setup, &[("filter", "2")]);
                page(&l, &setup, "a.txt failed", |p| p.rows.len() == 1 && p.rows[0].0.contains("已失效"));
                run(&l, &setup, &[("hold_check", ""), ("click", "移除全部失效项")]);
                page(&l, &setup, "the confirm row for one", |p| p.get("commands_confirm").starts_with("1\t移除全部 1 个"));
                run(&l, &setup, &[("confirm", "")]);
                page(&l, &setup, "the answer held", |p| faults(p).0);
                run(&l, &setup, &[("select", "a.txt"), ("click", "移除")]);
                page(&l, &setup, "the 移除 row for a.txt", |p| p.get("commands_confirm").starts_with("1\t移除自添条目「a.txt」"));
                run(&l, &setup, &[("release_check", "")]);
                let p = page(&l, &setup, "a.txt removed by the check", |p| p.get("commands_status") == "已移除 1 个自添条目。");
                assert!(p.names().is_empty(), "{:?}", p.rows);
                assert_eq!(p.get("commands_confirm"), "0\t", "the 移除 row closed with its item");
                assert_eq!(p.get("commands_kept").split('\t').nth(3), Some("0"), "{}", p.get("commands_kept"));
                l.quit();
            }

            /// Re-check B1, an answer that cannot say: one item's path is a name the system refuses (`try_exists` gives
            /// an error, ERROR_INVALID_NAME), the other surely missing. Nothing is removed, not even the missing one,
            /// and the notice counts the item that could not be checked.
            #[test]
            fn an_item_that_cannot_be_checked_removes_nothing() {
                let _one = serial();
                let _desk = Desk::new();
                let setup = setup("pr7-unknown");
                let gone = setup.root.dir("资料").join("gone.txt");
                let refused = setup.root.dir("资料").join("bad<name>.txt");
                setup.write_user_data(&user_with(&[(&gone, false), (&refused, false)]));
                let l = setup.start_test_build();
                let _evidence = Evidence::new("an_item_that_cannot_be_checked_removes_nothing", &setup, &l);
                open_settings(&l, &setup);
                to_commands(&l, &setup);
                run(&l, &setup, &[("filter", "2")]);
                page(&l, &setup, "both items failed", |p| p.rows.len() == 2 && p.rows.iter().all(|r| r.0.contains("已失效")));
                run(&l, &setup, &[("click", "移除全部失效项")]);
                page(&l, &setup, "the confirm row for two", |p| p.get("commands_confirm").starts_with("1\t移除全部 2 个"));
                run(&l, &setup, &[("confirm", "")]);
                let p = page(&l, &setup, "the notice", |p| p.get("commands_status") == "有 1 个条目无法确认是否仍然失效，未移除任何条目。");
                assert_eq!(p.rows.len(), 2, "B1: nothing removed: {:?}", p.rows);
                assert!(p.get("commands_confirm").starts_with("0\t"), "no row asks: {}", p.get("commands_confirm"));
                assert_eq!(checking(&p), "0", "B3: the pending check ended: {}", p.get("commands_kept"));
                l.quit();
            }
        }
    }
}

/// 04-preferences' PR 10: export, import and restore defaults through the test command `WM_TEST_BACKUP` (the plan's
/// section 9: the backup's path comes from a file in the data folder, and the confirm step answers at once).
mod backup {
    use super::*;
    use ft_launcher_core::persist::{decode_user_data, encode_user_data, USER_DATA_FILE};
    use ft_launcher_core::settings::Settings;
    use ft_launcher_win::app::WM_TEST_BACKUP;
    use ft_prefs_core::groups::{decode, Group, Value};
    use ft_prefs_core::startup::{decode_fake, encode_fake, RawEntry};

    const F16: Hotkey = Hotkey { ctrl: true, alt: true, shift: true, win: false, virtual_key: 0x7F };
    const F17: Hotkey = Hotkey { ctrl: true, alt: true, shift: true, win: false, virtual_key: 0x80 };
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

    fn file(setup: &Setup, g: Group) -> Value {
        decode(g, &std::fs::read_to_string(setup.data.join(g.file())).unwrap()).unwrap()
    }

    /// Runs `WM_TEST_BACKUP` with `wp`; the answer and the result line (`ok`, `refused` or `cancelled`, then the
    /// notice). The question the confirm step was asked is left out; [`asked`] gives it.
    fn backup(l: &Launcher, setup: &Setup, wp: usize) -> (isize, String) {
        let _ = std::fs::remove_file(setup.data.join("backup-result.txt"));
        let code = l.command(WM_TEST_BACKUP, wp);
        let line = std::fs::read_to_string(setup.data.join("backup-result.txt")).unwrap_or_default();
        let mut parts = line.splitn(3, '\t');
        (code, format!("{}\t{}", parts.next().unwrap_or_default(), parts.next().unwrap_or_default()))
    }

    /// The question the last `WM_TEST_BACKUP` asked its confirm step; empty when none was asked.
    fn asked(setup: &Setup) -> String {
        let line = std::fs::read_to_string(setup.data.join("backup-result.txt")).unwrap_or_default();
        line.splitn(3, '\t').nth(2).unwrap_or_default().to_string()
    }

    /// The test command's bit that answers the confirm step with 取消.
    const CANCEL: usize = 0x100;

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

    /// REQ-435, D2, D11: every setting back to its default and the startup entry removed; kept: the disabled set, the
    /// command hotkeys, the engines, the do-not-summon list and the command data. A kept command hotkey equal to the
    /// restored summon hotkey stays and is named in the notice.
    #[test]
    fn restore_defaults_keeps_what_d11_keeps() {
        let _one = serial();
        let (setup, l) = started("restore");
        hotkey_rows(&l, &setup, "before: the command row holds F16", |c, _| c.len() == 1 && c[0].len() == 5 && c[0][1] == F16_NAME && c[0][3].starts_with("registered "));
        let user_before = std::fs::read(setup.data.join(USER_DATA_FILE)).unwrap();
        let actions_before = file(&setup, Group::Actions);
        let (code, result) = backup(&l, &setup, 3);
        assert_eq!(code, 1, "{result}");
        assert!(result.starts_with("ok\t已恢复默认设置。"), "{result}");
        assert!(result.contains("第 1 个指令快捷键 Ctrl+Alt+Shift+F16（锁屏）与恢复默认后的呼出快捷键相同"), "D11: {result}");
        let s = l.wait("the restored values", |s| runs(s, Group::Launcher) == Value::Launcher(Settings { hotkey: F16, ..Settings::default() }));
        let clip = match runs(&s, Group::Clipboard) {
            Value::Clipboard(c) => c,
            v => panic!("{v:?}"),
        };
        assert_eq!(clip.hotkey, F17);
        let Value::Preferences(p) = runs(&s, Group::Preferences) else { panic!() };
        assert_eq!(p.theme, ft_prefs_core::prefs::ThemeMode::System);
        assert!(p.no_summon.contains("game.exe"), "the do-not-summon list is kept");
        assert_eq!(p.command_hotkeys.iter().count(), 1, "the clashing command hotkey is kept");
        let (Value::Actions(now), Value::Actions(before)) = (runs(&s, Group::Actions), actions_before) else { panic!() };
        assert_eq!(now.engines, before.engines, "engines kept");
        assert_eq!(now.disabled, before.disabled, "switched-off actions kept");
        assert_eq!(now.bring_in.seconds(), 3, "the bring-in time is a setting: back to its default");
        for g in Group::ALL {
            assert_eq!(file(&setup, g), runs(&s, g), "{g:?}: the file and the program agree");
        }
        let fake = decode_fake(&std::fs::read_to_string(setup.data.join(FAKE)).unwrap()).unwrap();
        assert_eq!(fake.command, None, "D2: the startup entry is removed");
        assert_eq!(std::fs::read(setup.data.join(USER_DATA_FILE)).unwrap(), user_before, "the command data is not a setting");
        assert!(!setup.data.join("import.pending").exists());
        // Review 13: the restored summon took F16 from the command row before the list was adopted again; the row is
        // kept, unregistered and unavailable, and a restart reads the files into the same table.
        let taken = |c: &[Vec<String>], s: &[String]| {
            c.len() == 1 && c[0].len() == 5 && c[0][1] == F16_NAME && c[0][2] == "action|lock" && c[0][3] == "same" && s.len() == 2 && s[0] == F16_NAME && s[1].starts_with("registered ")
        };
        hotkey_rows(&l, &setup, "after the restore", taken);
        l.quit();
        let l = setup.start_as_written();
        hotkey_rows(&l, &setup, "after a restart", taken);
        l.quit();
    }

    /// Review 13: the summon at its default, held by another holder at start, is unavailable. A restore leaves the same
    /// value, which the table answers with Same and does not register; the retry after the replacement registers it
    /// once the other holder has let it go.
    #[test]
    fn restore_defaults_tries_an_unavailable_default_again() {
        use ft_launcher_win::windows::Win32::UI::Input::KeyboardAndMouse::HOT_KEY_MODIFIERS;
        let _one = serial();
        let held = hold_chord(HOT_KEY_MODIFIERS(MOD_CONTROL.0 | MOD_ALT.0 | MOD_SHIFT.0), u32::from(F16.virtual_key));
        assert!(held.granted, "this test holds F16");
        let mut setup = Setup::new("restore-retry");
        setup.settings.hotkey = F16;
        setup.write_settings();
        let l = setup.start_as_written();
        hotkey_rows(&l, &setup, "the summon taken at start", |_, s| s.len() == 2 && s[0] == F16_NAME && s[1] == "taken");
        drop(held);
        let (code, result) = backup(&l, &setup, 3);
        assert_eq!(code, 1, "{result}");
        hotkey_rows(&l, &setup, "the summon held after the restore", |_, s| s.len() == 2 && s[0] == F16_NAME && s[1].starts_with("registered "));
        l.quit();
    }

    /// PR 10's fix rounds 3 and 4, L5 (G2 C): a start that finds an interrupted run (its record finished, the
    /// clipboard file still in its temporary place, holding the defaults) and a pending reduction (five items older
    /// than the default retention). The start report carries the fixed sentence of `Report::LimitsNotApplied`; PR 9's
    /// reminder arrives while it is on screen: the published notice holds both, the report first. No hotkey is held
    /// by the test (G2 B): the desktop launcher already refuses the default history hotkey.
    #[test]
    fn the_start_report_stays_with_the_hold_reminder() {
        let _one = serial();
        let setup = Setup::new("start-report-reminder");
        setup.write_settings();
        std::fs::write(setup.data.join("clipboard.json.import-tmp"), Value::default_for(Group::Clipboard).encode()).unwrap();
        std::fs::write(setup.data.join("import.pending"), r#"{"v":1,"files":[{"name":"clipboard.json","keep":null}],"autostart":null}"#).unwrap();
        std::fs::write(setup.data.join("test-clip-seed.txt"), "5,400").unwrap();
        let fixed = ft_prefs_core::notice::LIMITS_NOT_APPLIED;
        let l = setup.start_as_written();
        let s = l.wait("the start report with the reminder", |s| s.notice.as_deref().is_some_and(|n| n.contains(fixed) && n.contains("暂未生效")));
        let n = s.notice.unwrap_or_default();
        assert!(n.find(fixed) < n.find("暂未生效"), "the report first: {n}");
        assert!(!setup.data.join("import.pending").exists(), "the interrupted run's record is gone once the start told");
        l.quit();
    }

    /// The name the program gives [`F16`] in its state lines and notices.
    const F16_NAME: &str = "Ctrl+Alt+Shift+F16";

    /// Review 13: waits until the state file's `command` lines (binding, hotkey, target key, status, target state) and
    /// the summon's `hotkey` line (hotkey, status) satisfy `want`; fails with the last ones seen.
    fn hotkey_rows(l: &Launcher, setup: &Setup, what: &str, want: impl Fn(&[Vec<String>], &[String]) -> bool) {
        let split = |rest: &str| rest.split('\t').map(str::to_string).collect::<Vec<_>>();
        let mut last = None;
        let ok = wait_until(WAIT, || {
            let _ = l.state();
            let Ok(text) = std::fs::read_to_string(setup.state_file()) else { return false };
            if !text.lines().any(|x| x.starts_with("catalog\t")) {
                return false;
            }
            let commands: Vec<Vec<String>> = text.lines().filter_map(|x| x.strip_prefix("command\t")).map(split).collect();
            let summon = text.lines().find_map(|x| x.strip_prefix("hotkey\tsummon\t")).map(split).unwrap_or_default();
            let done = want(&commands, &summon);
            last = Some((commands, summon));
            done
        });
        assert!(ok, "{what}: not reached; last {last:?}");
    }

    /// Finding 12's half this head has: the confirm step's 取消 changes nothing, for an import and for restore defaults,
    /// and each is asked the question in full.
    #[test]
    fn the_confirm_steps_cancel_changes_nothing() {
        let _one = serial();
        let (setup, l) = started("cancel");
        let out = setup.root.0.join("backup.json");
        use_path(&setup, &out);
        assert_eq!(backup(&l, &setup, 1).0, 1, "export");
        let before = snapshot(&setup);
        let state_before: Vec<Value> = Group::ALL.iter().map(|g| runs(&l.state(), *g)).collect();
        assert_eq!(backup(&l, &setup, CANCEL | 2), (3, "cancelled\t".to_string()));
        assert_eq!(asked(&setup), ft_prefs_core::backup::text::IMPORT_ASK);
        assert_eq!(backup(&l, &setup, CANCEL | 3), (3, "cancelled\t".to_string()));
        assert_eq!(asked(&setup), ft_prefs_core::backup::text::RESTORE_ASK);
        assert_eq!(snapshot(&setup), before, "no file changed");
        let state_after: Vec<Value> = Group::ALL.iter().map(|g| runs(&l.state(), *g)).collect();
        assert_eq!(state_after, state_before, "nothing in effect changed");
        l.quit();
    }

    /// Finding 6: a relative `--data-dir`, then an import whose Open dialog leaves the current directory at the
    /// backup's folder (the test command changes it as the dialog may): every later write still goes to the data
    /// folder the program started on.
    #[test]
    fn a_relative_data_dir_stays_where_it_started() {
        let _one = serial();
        let (setup, l) = started("relative");
        l.quit();
        let elsewhere = setup.root.dir("elsewhere");
        let out = elsewhere.join("backup.json");
        use_path(&setup, &out);
        let l = setup.start_relative();
        assert_eq!(backup(&l, &setup, 1).0, 1, "export");
        let (code, result) = backup(&l, &setup, 2);
        assert_eq!((code, result.as_str()), (1, "ok\t已导入备份。"), "import");
        let (code, result) = backup(&l, &setup, 3);
        assert_eq!(code, 1, "restore defaults: {result}");
        l.wait("defaults in effect", |s| runs(s, Group::Launcher) == Value::Launcher(Settings { hotkey: F16, ..Settings::default() }));
        assert_eq!(file(&setup, Group::Launcher), Value::Launcher(Settings { hotkey: F16, ..Settings::default() }), "written into the data folder it started on");
        assert!(!elsewhere.join("data").exists() && !elsewhere.join("settings.json").exists(), "nothing written beside the backup");
        l.quit();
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

    /// Review 3, G1 2: a start that finishes an import with a file to keep and a startup choice shows both in its
    /// start notice, and the notice still holds both after the first message, whose drain of the mailboxes would
    /// have placed a kept-file notice over it.
    #[test]
    fn a_keep_at_start_stays_with_the_startup_warning() {
        let _one = serial();
        let setup = Setup::new("keep-at-start");
        setup.write_settings();
        let keep = "clipboard.json.unreadable-7";
        std::fs::write(setup.data.join("clipboard.json"), "{ unusable").unwrap();
        std::fs::write(setup.data.join("clipboard.json.import-tmp"), Value::default_for(Group::Clipboard).encode()).unwrap();
        std::fs::write(setup.data.join("import.pending"), format!(r#"{{"v":1,"files":[{{"name":"clipboard.json","keep":"{keep}"}}],"autostart":{{"on":true}}}}"#)).unwrap();
        let l = setup.start_as_written();
        let s = l.wait_notice("the start notice", "可能没有应用");
        assert!(s.notice.as_deref().is_some_and(|n| n.contains(keep)), "{:?}", s.notice);
        let s = l.state();
        let n = s.notice.unwrap_or_default();
        assert!(n.contains("可能没有应用") && n.contains(keep), "after the first drain: {n}");
        assert!(!setup.data.join("import.pending").exists(), "closed once told");
        l.quit();
    }

    /// Findings 8 and 9 through the app: each item the import refuses (a repeated member, 「设置」 switched off, an
    /// alias on a named action, an alias on a content action, a blank alias) refuses with its reason, and no file
    /// and nothing in effect changes.
    #[test]
    fn each_refused_item_changes_nothing() {
        let _one = serial();
        let (setup, l) = started("refused-items");
        let out = setup.root.0.join("whole.json");
        use_path(&setup, &out);
        assert_eq!(backup(&l, &setup, 1).0, 1, "export");
        let whole = std::fs::read_to_string(&out).unwrap();
        let before = snapshot(&setup);
        let state_before: Vec<Value> = Group::ALL.iter().map(|g| runs(&l.state(), *g)).collect();
        let key = format!("\"{}\": [", EntryKey::for_user_item(r"C:\FT-Test\Tool.exe").as_str().replace('\\', "\\\\"));
        let disabled = if whole.contains("\"disabled\": []") { whole.replace("\"disabled\": []", "\"disabled\": [\"settings\"]") } else { whole.replacen("\"disabled\": [", "\"disabled\": [\"settings\",", 1) };
        let cases = [
            ("member", whole.replacen("\"v\": 1,", "\"v\": 2,\n  \"v\": 1,", 1), "「v」重复"),
            ("settings", disabled, "「设置」不能停用"),
            ("named", whole.replacen(&key, "\"action|lock\": [", 1), "只有条目可以有别名"),
            ("content", whole.replacen(&key, "\"action|web-search\": [", 1), "只有条目可以有别名"),
            ("blank", whole.replacen("\"zb\"", "\" \"", 1), "为空"),
        ];
        for (name, text, why) in cases {
            assert_ne!(text, whole, "{name}: the edit applies");
            let path = setup.root.0.join(format!("{name}.json"));
            std::fs::write(&path, text).unwrap();
            use_path(&setup, &path);
            let (code, result) = backup(&l, &setup, 2);
            assert_eq!(code, 2, "{name}: {result}");
            assert!(result.starts_with("refused	无法导入：") && result.contains(why) && result.ends_with("什么都没有改变。"), "{name}: {result}");
            assert_eq!(snapshot(&setup), before, "{name}: no file changed");
        }
        let state_after: Vec<Value> = Group::ALL.iter().map(|g| runs(&l.state(), *g)).collect();
        assert_eq!(state_after, state_before, "nothing in effect changed");
        l.quit();
    }

    /// REQ-433, REQ-434 (the parts of K-425 this PR's base has): the backup holds no usage history; after restore
    /// defaults, the import brings every setting back without a restart, replaces the command data and keeps the
    /// usage history (D3), and sets the startup entry again (D2).
    #[test]
    fn an_import_brings_everything_back() {
        let _one = serial();
        let (setup, l) = started("import");
        let out = setup.root.0.join("backup.json");
        use_path(&setup, &out);
        let (code, result) = backup(&l, &setup, 1);
        assert_eq!((code, result.as_str()), (1, "ok\t已导出备份：backup.json"));
        let text = std::fs::read_to_string(&out).unwrap();
        assert!(!text.contains("secret-示例"), "REQ-433: no usage history in the backup");
        assert!(text.contains("\"format\": \"finaltools-backup\""));
        let before: Vec<Value> = Group::ALL.iter().map(|g| runs(&l.state(), *g)).collect();
        assert_eq!(backup(&l, &setup, 3).0, 1, "restore defaults");
        l.wait("defaults in effect", |s| runs(s, Group::Launcher) == Value::Launcher(Settings { hotkey: F16, ..Settings::default() }));
        let (code, result) = backup(&l, &setup, 2);
        assert_eq!((code, result.as_str()), (1, "ok\t已导入备份。"));
        let s = l.wait("the imported values", |s| runs(s, Group::Launcher) == before[0]);
        let after: Vec<Value> = Group::ALL.iter().map(|g| runs(&s, *g)).collect();
        assert_eq!(after, before, "every group as exported, without a restart");
        let u = decode_user_data(&std::fs::read_to_string(setup.data.join(USER_DATA_FILE)).unwrap()).unwrap();
        let want = user_data();
        assert_eq!((u.user_items, u.aliases, u.pinned), (want.user_items, want.aliases, want.pinned));
        assert_eq!(u.history, want.history, "D3: usage history kept");
        let fake = decode_fake(&std::fs::read_to_string(setup.data.join(FAKE)).unwrap()).unwrap();
        assert!(fake.command.is_some(), "D2: the startup entry is set again");
        l.quit();
        // Restarted, the same values load: the files hold what was in effect.
        let l = setup.start_as_written();
        let again: Vec<Value> = Group::ALL.iter().map(|g| runs(&l.state(), *g)).collect();
        assert_eq!(again, before);
        l.quit();
    }
}
