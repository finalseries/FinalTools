//! Desktop tests of the Win32 windows that remain (the tray, the small tools), driven with injected input, and four
//! that need no window shown (a second start that cannot hand over, the hotkey registered before the window can be
//! found, a taken hotkey, the segment heap). The tests of the old input window, of the old settings window and of the
//! old clipboard history window went with them: all three are drawn by `ft-ui` now, and this kit still takes the old
//! window for the launcher, so the tests that summon are not run until their windows are replaced too. The suite ran
//! with `cargo test --features desktop-tests --test desktop -- --test-threads=1`. Each test uses a temporary data
//! folder, injected source folders, the hotkey Ctrl+Alt+Shift+F9 and an editor probe, and puts the foreground
//! window and the pointer back. Input goes only to windows of processes the test started; see the kit.

// The kit still holds helpers of the tests that drove the old input window (removed with it); what stays unused
// goes with the rest of the old desktop tests.
#[path = "desktop/kit.rs"]
#[allow(dead_code)]
mod kit;
/// The brand icon in `desktop/brand.rs` and the update in `desktop/update.rs` (an inline module of the crate root,
/// so no path attribute).
mod desktop {
    pub mod brand;
    pub mod update;
}

use std::time::{Duration, Instant};

use ft_launcher_core::catalog::EntryKey;
use ft_launcher_core::settings::{Hotkey, InputRetention};
use ft_launcher_core::user::UserData;
use ft_launcher_win::windows::core::HSTRING;
use ft_launcher_win::windows::Win32::Foundation::CloseHandle;
use ft_launcher_win::windows::Win32::System::Threading::CreateMutexW;
use ft_launcher_win::windows::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, UnregisterHotKey, MOD_ALT, MOD_CONTROL, MOD_SHIFT, VK_CONTROL, VK_ESCAPE, VK_RETURN,
};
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
