//! SC-REQ-115..122,127. Requires the acceptance ft-screenshot.exe beside
//! this desktop-tests launcher. Run only under the desktop gate, serially.
use crate::kit::*;
use ft_launcher_win::{
    app::{TEST_PIN_BUTTON, WM_TEST_SHOT},
    windows::Win32::{
        Foundation::{CloseHandle, HWND, LPARAM, WAIT_OBJECT_0, WPARAM},
        System::Threading::{
            OpenProcess, TerminateProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE,
        },
        UI::{
            Input::KeyboardAndMouse::{VK_ESCAPE, VK_RETURN, VK_TAB},
            WindowsAndMessaging::{
                GetSystemMetrics, GetWindow, PostMessageW, DC_HASDEFID, DM_GETDEFID, GW_HWNDPREV, IDCANCEL,
                SM_CXSCREEN, SM_CYSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, WM_ENDSESSION, WM_QUERYENDSESSION,
            },
        },
    },
};
use std::time::{Duration, Instant};

const TWO: Duration = Duration::from_secs(2);
const OVERLAY: usize = 1;
const CRASH: usize = 2;
const HANG_UI: usize = 3;
const FREEZE: usize = 4;
const FAIL_ALLOCATION: usize = 5;
const END: usize = 6;
const CRASH_ON_START: usize = 7;
const DISABLE: usize = 8;
const ENABLE: usize = 9;
const PID: usize = 10;
const WINDOW: usize = 11;
const PINS: usize = 12;
const HIDDEN: usize = 13;
const EXITS: usize = 14;

fn isolated(name: &str) -> Setup {
    let mut setup = Setup::new(name);
    setup.recording_off = true;
    std::fs::write(setup.data.join("screenshot-enabled"), b"1").unwrap();
    setup
}

fn shot(app: &Launcher, command: usize) -> isize {
    app.command(WM_TEST_SHOT, command)
}

fn invoke(app: &Launcher, command: usize) {
    assert_eq!(shot(app, command), 1, "accepted command {command}");
}

fn screen(app: &Launcher, action: usize) -> HWND {
    invoke(app, action);
    let mut hwnd = HWND::default();
    assert!(
        wait_until(WAIT, || {
            hwnd = HWND(shot(app, WINDOW) as *mut _);
            !hwnd.is_invalid() && is_shown(hwnd)
        }),
        "test overlay"
    );
    let pid = pid_of(hwnd);
    assert_ne!(pid, 0);
    assert_eq!(pid, shot(app, PID) as u32);
    let binary = image_of(app.pid()).unwrap().with_file_name("ft-screenshot.exe");
    assert_eq!(image_of(pid).unwrap(), binary);
    allow_process(pid);
    hwnd
}

fn export(app: &Launcher, hwnd: HWND) {
    // Both the test and the helper use physical coordinates. Convert the
    // shared primary-centred rectangle into the virtual desktop client area.
    let (left, top, right, bottom) = TEST_PIN_BUTTON;
    // SAFETY: system metric queries only.
    let (x, y) = unsafe {
        (
            GetSystemMetrics(SM_CXSCREEN) / 2 - GetSystemMetrics(SM_XVIRTUALSCREEN) + (left + right) / 2,
            GetSystemMetrics(SM_CYSCREEN) / 2 - GetSystemMetrics(SM_YVIRTUALSCREEN) + (top + bottom) / 2,
        )
    };
    // A test command does not confer foreground rights. Verify the exact
    // target of the real click even if the editor still has the keyboard.
    // SAFETY: query the virtual desktop origin used by the helper.
    let at = unsafe {
        window_at(
            x + GetSystemMetrics(SM_XVIRTUALSCREEN),
            y + GetSystemMetrics(SM_YVIRTUALSCREEN),
        )
    };
    assert_eq!(at, hwnd);
    assert_eq!(pid_of(hwnd), shot(app, PID) as u32);
    click_client(hwnd, x, y, false);
}

fn ended(app: &Launcher, hwnd: HWND, start: Instant, within: Duration, notice: &str) {
    assert!(
        wait_until(within.saturating_sub(start.elapsed()), || {
            !is_shown(hwnd) && shot(app, PID) == 0
        }),
        "helper exited within {within:?}"
    );
    let gone = start.elapsed();
    assert!(gone <= within, "{gone:?}");
    app.wait_for(
        within.saturating_add(Duration::from_secs(1)).saturating_sub(gone),
        notice,
        |s| s.notice.as_deref() == Some(notice),
    );
    eprintln!("{notice} gone={gone:?} notice={:?}", start.elapsed());
}

#[test]
#[ignore = "needs the adjacent acceptance helper and desktop lock"]
fn allocation_failure_keeps_overlay_and_existing_pin() {
    let _one = serial();
    let _desk = Desk::new();
    let setup = isolated("shot-127");
    let app = setup.start_test_build();
    let first = screen(&app, OVERLAY);
    export(&app, first);
    assert!(wait_until(TWO, || shot(&app, PINS) == 1 && shot(&app, WINDOW) == 0));
    let pid = shot(&app, PID) as u32;
    let pins = windows_of_process("FinalTools.Screenshot.Pin", pid);
    assert_eq!(pins.len(), 1);
    let overlay = screen(&app, FAIL_ALLOCATION);
    export(&app, overlay);
    app.wait_notice("allocation failure", "内存不足，无法完成截图或创建贴图");
    assert_eq!(shot(&app, PINS), 1);
    assert_eq!(shot(&app, WINDOW), overlay.0 as isize);
    assert!(is_shown(overlay));
    assert_eq!(windows_of_process("FinalTools.Screenshot.Pin", pid), pins);
    assert!(is_shown(pins[0]));
    invoke(&app, END);
    assert!(wait_until(TWO, || shot(&app, PID) == 0));
    app.quit_clean();
}

#[test]
#[ignore = "needs the adjacent acceptance helper and desktop lock"]
fn process_loss_notifies_and_next_invocation_restarts() {
    let _one = serial();
    let _desk = Desk::new();
    let setup = isolated("shot-115");
    let mut app = setup.start_test_build();
    let before = std::fs::read(setup.data.join("settings.json")).unwrap();
    let exits = shot(&app, EXITS);
    let start = Instant::now();
    invoke(&app, CRASH);
    assert!(wait_until(TWO, || shot(&app, EXITS) == exits + 1));
    assert!(start.elapsed() <= TWO);
    app.wait_for(Duration::from_secs(3).saturating_sub(start.elapsed()), "panic", |s| {
        s.notice.as_deref() == Some("截图扩展已停止")
    });
    assert_eq!(shot(&app, PID), 0);
    eprintln!("panic notice={:?}", start.elapsed());
    assert!(app.alive());
    // A different notice prevents the first crash from satisfying the second check.
    invoke(&app, END);
    app.wait_notice("no live child", "截图扩展未在运行");
    let start = Instant::now();
    let frozen = screen(&app, FREEZE);
    ended(&app, frozen, start, TWO, "截图扩展已停止");
    let next = screen(&app, OVERLAY);
    for _ in 0..10 {
        invoke(&app, OVERLAY);
    }
    assert_eq!(shot(&app, WINDOW), next.0 as isize);
    assert_eq!(
        windows_of_process("FinalTools.Screenshot.Overlay", pid_of(next)),
        vec![next]
    );
    assert_eq!(std::fs::read(setup.data.join("settings.json")).unwrap(), before);
    app.quit_clean();
}

#[test]
#[ignore = "needs the adjacent acceptance helper and desktop lock"]
fn manual_end_and_windows_hang_detection() {
    let _one = serial();
    let _desk = Desk::new();
    let setup = isolated("shot-116-117");
    let app = setup.start_test_build();
    let hwnd = screen(&app, HANG_UI);
    let start = Instant::now();
    invoke(&app, END);
    ended(&app, hwnd, start, TWO, "已结束截图扩展");
    let hwnd = screen(&app, HANG_UI);
    ended(
        &app,
        hwnd,
        Instant::now(),
        Duration::from_secs(7),
        "截图扩展没有响应，已自动结束",
    );
    app.quit_clean();
}

#[test]
#[ignore = "needs the adjacent acceptance helper and desktop lock"]
fn empty_overlay_closes_without_a_prompt() {
    let _one = serial();
    let _desk = Desk::new();
    let setup = isolated("shot-119");
    let mut app = setup.start_test_build();
    let hwnd = screen(&app, OVERLAY);
    let start = Instant::now();
    close(app.hwnd);
    assert!(wait_until(TWO, || !app.alive() && !is_shown(hwnd)));
    assert!(start.elapsed() <= TWO);
    assert!(app.state().dialog.is_none());
}

fn prompt_from_foreground(app: &Launcher, disable: bool) -> HWND {
    // A bare test message does not give the background host the foreground
    // rights it gets from a real settings or tray action.
    if app.shown() {
        hotkey();
        assert!(wait_until(TWO, || !app.shown()));
    }
    hotkey();
    assert!(wait_until(TWO, || app
        .input_window()
        .is_some_and(|h| foreground() == h)));
    if disable {
        invoke(app, DISABLE);
    } else {
        close(app.hwnd);
    }
    app.wait("confirmation", |s| s.dialog.is_some());
    assert!(
        wait_until(TWO, || {
            let h = foreground();
            pid_of(h) == app.pid() && class_of(h) == "FinalTools.Prompt" && is_shown(h)
        }),
        "the host confirmation is visible in the foreground"
    );
    let prompt = foreground();
    assert_eq!(pid_of(prompt), app.pid());
    assert_eq!(class_of(prompt), "FinalTools.Prompt");
    assert_eq!(
        send_to(prompt, DM_GETDEFID, 0) as u32,
        (DC_HASDEFID << 16) | IDCANCEL.0 as u32
    );
    prompt
}

fn assert_above(prompt: HWND, mut lower: HWND) {
    assert!(is_shown(lower));
    // SAFETY: walk upwards from the test window, stopping at the prompt.
    // Bound the walk even if the desktop's Z order changes concurrently.
    for _ in 0..4096 {
        let Ok(prev) = (unsafe { GetWindow(lower, GW_HWNDPREV) }) else {
            break;
        };
        if prev == prompt {
            return;
        }
        lower = prev;
    }
    panic!("confirmation is not above the helper window");
}

fn confirm_pin_loss(disable: bool) {
    let _desk = Desk::new();
    let setup = isolated(if disable { "shot-120-disable" } else { "shot-120-exit" });
    let mut app = setup.start_test_build();
    let hwnd = screen(&app, OVERLAY);
    let pid = pid_of(hwnd);
    export(&app, hwnd);
    assert!(wait_until(TWO, || shot(&app, PINS) == 1));
    let pin = windows_of_process("FinalTools.Screenshot.Pin", pid)[0];
    click_client(pin, 50, 50, true);
    assert!(wait_until(TWO, || shot(&app, HIDDEN) == 1));
    let prompt = prompt_from_foreground(&app, disable);
    assert_eq!(foreground(), prompt);
    press(VK_RETURN);
    app.wait("cancelled", |s| s.dialog.is_none());
    assert!(app.alive());
    assert_eq!(shot(&app, PID) as u32, pid);
    assert_eq!(shot(&app, PINS), 1);
    assert_eq!(shot(&app, HIDDEN), 1);
    assert_eq!(pid_of(pin), pid);
    assert!(!is_shown(pin));

    // Keep the hidden pin and add both kinds of visible helper window for
    // the explicit confirmation. Check their Z order before pressing OK.
    let second = screen(&app, OVERLAY);
    export(&app, second);
    assert!(wait_until(TWO, || shot(&app, PINS) == 2 && shot(&app, WINDOW) == 0));
    let visible = windows_of_process("FinalTools.Screenshot.Pin", pid)
        .into_iter()
        .find(|h| is_shown(*h))
        .unwrap();
    let overlay = screen(&app, OVERLAY);
    let prompt = prompt_from_foreground(&app, disable);
    assert_above(prompt, visible);
    assert_above(prompt, overlay);
    press(VK_TAB);
    assert_eq!(foreground(), prompt);
    let start = Instant::now();
    press(VK_RETURN);
    assert!(wait_until(TWO.saturating_sub(start.elapsed()), || {
        let done = if disable { shot(&app, PID) == 0 } else { !app.alive() };
        done && [pin, visible, overlay].iter().all(|h| pid_of(*h) != pid)
    }));
    assert!(start.elapsed() <= TWO);
    eprintln!("confirmed disable={disable} to closed={:?}", start.elapsed());
    if disable {
        assert!(app.alive());
        app.quit_clean();
    }
}

#[test]
#[ignore = "needs the adjacent acceptance helper and desktop lock"]
fn hidden_pin_defaults_to_cancel_on_disable_and_exit() {
    let _one = serial();
    confirm_pin_loss(true);
    confirm_pin_loss(false);
}

#[test]
#[ignore = "needs the adjacent acceptance helper and desktop lock"]
fn session_messages_only_to_test_host_skip_confirmation() {
    let _one = serial();
    let _desk = Desk::new();
    let setup = isolated("shot-121");
    let app = setup.start_test_build();
    let hwnd = screen(&app, OVERLAY);
    export(&app, hwnd);
    assert!(wait_until(TWO, || shot(&app, PINS) == 1));
    assert_eq!(app.command(WM_QUERYENDSESSION, 0), 1);
    app.command(WM_ENDSESSION, 0);
    assert_eq!(shot(&app, PINS), 1);
    app.command(WM_ENDSESSION, 1);
    assert!(wait_until(TWO, || shot(&app, PID) == 0));
    assert!(app.state().dialog.is_none());
    app.quit_clean();
}

#[test]
#[ignore = "needs the adjacent acceptance helper and desktop lock"]
fn killing_test_host_also_removes_helper_and_overlay() {
    let _one = serial();
    let _desk = Desk::new();
    let setup = isolated("shot-122");
    let app = setup.start_test_build();
    let hwnd = screen(&app, OVERLAY);
    // SAFETY: the launcher guard still owns this test process. Both PIDs
    // were checked against the two windows of this isolated instance.
    unsafe {
        assert_eq!(pid_of(app.hwnd), app.pid());
        let child = OpenProcess(PROCESS_SYNCHRONIZE, false, pid_of(hwnd)).unwrap();
        let host = OpenProcess(PROCESS_TERMINATE, false, app.pid()).unwrap();
        let start = Instant::now();
        let killed = TerminateProcess(host, 1);
        let result = WaitForSingleObject(child, 2000);
        let _ = CloseHandle(host);
        let _ = CloseHandle(child);
        killed.unwrap();
        assert_eq!(result, WAIT_OBJECT_0);
        assert!(!is_shown(hwnd));
        assert!(start.elapsed() <= TWO);
        eprintln!("host kill to helper exit={:?}", start.elapsed());
    }
}

#[test]
#[ignore = "needs the adjacent acceptance helper and desktop lock"]
fn three_startup_crashes_pause_until_reenabled() {
    let _one = serial();
    let _desk = Desk::new();
    let setup = isolated("shot-edge-103");
    let app = setup.start_test_build();
    // SAFETY: this is our test host. FIFO posting sets the flag before Run.
    unsafe {
        PostMessageW(Some(app.hwnd), WM_TEST_SHOT, WPARAM(CRASH_ON_START), LPARAM(1)).unwrap();
    }
    for i in 1..=3 {
        let count = shot(&app, EXITS);
        // SAFETY: no pointers in this command to the same test host.
        unsafe {
            PostMessageW(Some(app.hwnd), WM_TEST_SHOT, WPARAM(OVERLAY), LPARAM(0)).unwrap();
        }
        assert!(
            wait_until(WAIT, || shot(&app, EXITS) > count && shot(&app, PID) == 0),
            "crash {i}"
        );
    }
    app.wait_notice("three crashes", "截图扩展已暂停");
    invoke(&app, CRASH_ON_START);
    invoke(&app, ENABLE);
    screen(&app, OVERLAY);
    app.quit_clean();
}

fn median_summon(app: &Launcher, hung: bool) -> Duration {
    let mut samples = Vec::new();
    for _ in 0..20 {
        let overlay = hung.then(|| screen(app, HANG_UI));
        let start = Instant::now();
        hotkey();
        assert!(wait_until(TWO, || app
            .input_window()
            .is_some_and(|h| foreground() == h)));
        samples.push(start.elapsed());
        type_text("q");
        app.wait("input above overlay", |s| s.text == "q");
        press(VK_ESCAPE);
        app.wait_shown("first Escape clears the query", |s| s.text.is_empty());
        press(VK_ESCAPE);
        assert!(wait_until(TWO, || !app.shown()));
        if let Some(hwnd) = overlay {
            invoke(app, END);
            assert!(wait_until(TWO, || !is_shown(hwnd) && shot(app, PID) == 0));
        }
    }
    samples.sort_unstable();
    (samples[9] + samples[10]) / 2
}

#[test]
#[ignore = "needs the adjacent acceptance helper and desktop lock"]
fn summon_above_hung_overlay_within_median_budget() {
    let _one = serial();
    let _desk = Desk::new();
    let setup = isolated("shot-118");
    let app = setup.start_test_build();
    invoke(&app, DISABLE);
    let disabled = median_summon(&app, false);
    eprintln!("20 summons, median disabled={disabled:?}");
    invoke(&app, ENABLE);
    let hung = median_summon(&app, true);
    eprintln!("20 summons, median hung={hung:?}");
    assert!(hung <= disabled + Duration::from_millis(100));
    app.quit_clean();
}

// P4 drives the same form and launcher as the installed-page tests. Use
// immediate input clearing so successive summons cannot inherit a query.
mod launcher {
    use super::*;
    use crate::desktop::update::{click, close_settings, open_page, query};
    use ft_launcher_core::settings::InputRetention;
    use ft_launcher_win::centre::plugins::ids;

    fn setup(name: &str) -> Setup {
        let mut setup = isolated(name);
        setup.settings.input_retention = InputRetention::Immediately;
        setup
    }

    fn search(app: &Launcher, name: &str) -> State {
        app.summon();
        let state = app.search(name);
        assert!(state.actions.iter().any(|a| a.name == name), "{name}: {:?}", state.actions);
        state
    }

    fn dismiss(app: &Launcher) {
        press(VK_ESCAPE);
        app.wait_shown("query cleared", |s| s.text.is_empty());
        press(VK_ESCAPE);
        assert!(wait_until(TWO, || !app.shown()));
    }

    fn execute(app: &Launcher, name: &str) -> Instant {
        let state = search(app, name);
        let (list, i) = state.pick.unwrap();
        assert_eq!(list, "action");
        assert_eq!(state.actions[i].name, name);
        assert!(state.actions[i].kind.starts_with("shot|"));
        assert_eq!(app.input_window(), Some(foreground()));
        let start = Instant::now();
        tap(VK_RETURN);
        start
    }

    fn overlay(app: &Launcher, name: &str) -> HWND {
        execute(app, name);
        let mut hwnd = HWND::default();
        assert!(wait_until(TWO, || {
            hwnd = HWND(shot(app, WINDOW) as *mut _);
            !hwnd.is_invalid() && is_shown(hwnd)
        }));
        assert!(!app.shown(), "launcher visible at overlay presentation");
        assert_eq!(pid_of(hwnd), shot(app, PID) as u32);
        allow_process(pid_of(hwnd));
        assert!(wait_until(TWO, || foreground() == hwnd));
        hwnd
    }

    fn switch(app: &Launcher, setup: &Setup, on: bool) -> Instant {
        let start = Instant::now();
        click(app, ids::SHOT);
        let expected = if on { "1" } else { "0" };
        query(app, setup, "installed switch", |m| {
            m.get(&format!("switch_{}", ids::SHOT)).is_some_and(|v| v == expected)
        });
        assert_eq!(std::fs::read(setup.data.join("screenshot-enabled")).unwrap(), expected.as_bytes());
        close_settings(app);
        start
    }

    fn check_names(app: &Launcher, enabled: bool) {
        app.summon();
        let state = app.search("截图");
        let first = state.actions.first().map(|a| a.name.as_str());
        assert_eq!(first == Some("FinalTools 截图"), enabled, "always the first: {:?}", state.actions);
        let has = |id: &str, name: &str| state.actions.iter().any(|a| a.kind == id && a.name == name);
        assert_eq!(has("shot|capture", "FinalTools 截图"), enabled);
        assert!(has("screenshot", if enabled { "系统截图工具" } else { "截图" }));
        assert_eq!(has("shot|end", "结束截图扩展"), enabled);
    }

    #[test]
    #[ignore = "requires desktop gate and acceptance launcher"]
    fn seven_actions_and_live_switch_after_upgrade() {
        let _one = serial();
        let _desk = Desk::new();
        let setup = setup("shot-101-104");
        std::fs::remove_file(setup.data.join("screenshot-enabled")).unwrap();
        let app = setup.start_test_build();
        check_names(&app, false);
        dismiss(&app);
        for on in [true, false] {
            open_page(&app, &setup, "截图与贴图");
            let start = switch(&app, &setup, on);
            check_names(&app, on);
            let elapsed = start.elapsed();
            assert!(elapsed <= TWO, "{elapsed:?}");
            eprintln!("switch on={on} to search results {elapsed:?}");
            dismiss(&app);
            if on {
                for name in ["文字识别", "从剪贴板贴图", "从文件贴图", "收起或显示所有贴图", "贴图管理", "关闭所有贴图"] {
                    let state = search(&app, name);
                    assert!(state.actions.iter().any(|a| a.name == name && a.kind.starts_with("shot|")));
                    dismiss(&app);
                }
                execute(&app, "结束截图扩展");
                app.wait_notice("not running", "截图扩展未在运行");
            }
        }
        app.quit_clean();
    }

    #[test]
    #[ignore = "requires desktop gate and acceptance helper"]
    fn hides_before_overlay_restores_origin_and_ends_hung_helper() {
        let _one = serial();
        let desk = Desk::new();
        let setup = setup("shot-110-111-116");
        let app = setup.start_test_build();
        desk.focus_editor();
        let hwnd = overlay(&app, "测试：画面");
        let start = Instant::now();
        tap(VK_ESCAPE);
        let budget = Duration::from_millis(500);
        assert!(wait_until(budget, || foreground() == desk.editor && !is_shown(hwnd)));
        let elapsed = start.elapsed();
        assert!(elapsed <= budget, "{elapsed:?}");
        eprintln!("cancel to editor foreground {elapsed:?}");
        assert!(wait_until(TWO, || shot(&app, WINDOW) == 0));
        let hung = overlay(&app, "测试：卡住");
        let start = execute(&app, "结束截图扩展");
        ended(&app, hung, start, TWO, "已结束截图扩展");
        app.quit_clean();
    }

    #[test]
    #[ignore = "requires desktop gate and acceptance helper"]
    fn disable_clean_and_marked_overlay() {
        let _one = serial();
        let _desk = Desk::new();
        let setup = setup("shot-edge-105");
        let app = setup.start_test_build();
        let hwnd = overlay(&app, "测试：画面");
        let start = Instant::now();
        invoke(&app, DISABLE);
        assert!(wait_until(TWO, || !is_shown(hwnd) && shot(&app, PID) == 0));
        assert!(start.elapsed() <= TWO);
        assert!(app.state().dialog.is_none());
        eprintln!("clean overlay disable {:?}", start.elapsed());
        invoke(&app, ENABLE);
        assert!(wait_until(TWO, || std::fs::read(setup.data.join("screenshot-enabled")).is_ok_and(|b| b == b"1")));
        let hwnd = overlay(&app, "测试：画面");
        click_client(hwnd, 50, 50, true);
        assert!(wait_until(TWO, || shot(&app, 15) == 1));
        let prompt = prompt_from_foreground(&app, true);
        assert_eq!(foreground(), prompt);
        press(VK_RETURN);
        app.wait("kept mark", |s| s.dialog.is_none());
        assert!(is_shown(hwnd));
        assert_eq!(shot(&app, 15), 1);
        let prompt = prompt_from_foreground(&app, true);
        press(VK_TAB);
        assert_eq!(foreground(), prompt);
        let start = Instant::now();
        tap(VK_RETURN);
        assert!(wait_until(TWO, || !is_shown(hwnd) && shot(&app, PID) == 0));
        assert!(start.elapsed() <= TWO);
        eprintln!("marked overlay confirmed disable {:?}", start.elapsed());
        app.quit_clean();
    }
}

/// The test commands enter the launcher's own checked handler. No keyboard
/// input, clipboard writes, or controls in another process are involved.
#[test]
#[ignore = "needs the adjacent acceptance helper and desktop lock"]
fn screenshot_page_registration_and_lifecycle() {
    use ft_launcher_win::{
        app::{WM_TEST_FORM, WM_TEST_SETTINGS},
        windows::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, UnregisterHotKey, MOD_CONTROL, MOD_ALT, MOD_SHIFT},
    };
    use std::fs::{read_to_string, write};
    let _one = serial();
    // A full-screen program left in front would have the capture's key (REQ-420).
    let _desk = Desk::new();
    let mut setup = isolated("shot-settings");
    setup.settings.hotkey.virtual_key = 0x80;
    setup.history_hotkey.virtual_key = 0x81;
    let file = setup.data.join("screenshot.json");
    let folder = setup.root.dir("outputs");
    write(folder.join("existing"), "unchanged").unwrap();
    let initial = format!(r#"{{"v":1,"data":{{"format":"bad", "future":[ 42 ],"folder":"{}"}}}}"#, folder.display().to_string().replace('\\', "/"));
    write(&file, &initial).unwrap();
    let app = setup.start_test_build();
    app.wait_notice("bad format", "以下截图设置无效，已使用默认值：保存格式");
    assert_eq!(read_to_string(&file).unwrap(), initial);
    // The catalogue can finish before GPUI has built the management centre.
    assert!(wait_until(WAIT, || app.log_text().contains("centre: made")), "management centre ready");
    assert_eq!(shot(&app, 500), 1);
    let page = || {
        app.command(WM_TEST_SETTINGS, 5);
        read_to_string(setup.state_file()).unwrap_or_default()
    };
    assert!(wait_until(WAIT, || page().contains("settings_page\t截图与贴图")));
    assert!(page().contains("settings_hotkey_8000"));
    assert_eq!(app.command(WM_TEST_FORM, 8010 | (2 << 16) | (1 << 24)), 1);
    assert_eq!(read_to_string(&file).unwrap(), initial.replace("bad", "jpeg"));
    let begin = Instant::now();
    assert_eq!(shot(&app, 501), 1);
    assert_eq!(shot(&app, 503), 1);
    for _ in 0..10 {
        assert_eq!(shot(&app, 504), 1);
    }
    assert!(wait_until(Duration::from_secs(1).saturating_sub(begin.elapsed()), || shot(&app, 510) == 1));
    let elapsed = begin.elapsed();
    eprintln!("edit through ten deliveries and first Run: {elapsed:?}");
    assert!(elapsed < Duration::from_secs(1));
    let saved = read_to_string(&file).unwrap();
    assert!(saved.contains("Ctrl+Alt+Shift+F9"));
    // SAFETY: hold an isolated test chord on this thread for the failed edit.
    unsafe { RegisterHotKey(None, 0x3F05, MOD_CONTROL | MOD_ALT | MOD_SHIFT, 0x7A) }.unwrap();
    let begin = Instant::now();
    let refused = shot(&app, 502);
    // SAFETY: release this thread's own registration.
    unsafe { UnregisterHotKey(None, 0x3F05) }.unwrap();
    assert_eq!(refused, 0);
    app.wait_for(Duration::from_secs(1).saturating_sub(begin.elapsed()), "occupied", |s| {
        s.notice.as_deref().is_some_and(|t| t.contains("Ctrl+Alt+Shift+F11"))
    });
    eprintln!("occupied registration through notice: {:?}", begin.elapsed());
    assert_eq!(shot(&app, 503), 1);
    assert_eq!(read_to_string(&file).unwrap(), saved);
    assert_eq!(shot(&app, 510), 1);
    invoke(&app, DISABLE);
    assert!(wait_until(TWO, || shot(&app, 503) == 0 && shot(&app, PID) == 0));
    let disabled = page();
    assert!(disabled.contains("启用后才能更改下面的设置。") && disabled.contains("settings_hotkey_8000"));
    // The rows stay and take nothing.
    assert_eq!(app.command(WM_TEST_FORM, 8010 | (2 << 16)), 1);
    assert_eq!(read_to_string(&file).unwrap(), saved);
    invoke(&app, ENABLE);
    assert!(wait_until(TWO, || shot(&app, 503) == 1));
    app.quit_clean();

    front_editor_if_needed();
    let app = setup.start_test_build();
    assert!(!app.state().notice.as_deref().unwrap_or_default().contains("保存格式"));
    assert_eq!(shot(&app, 503), 1);
    // Let the second launch finish creating its windows before the PR 6 probe
    // requests the foreground. Only its own process can make this request.
    assert!(wait_until(WAIT, || app.log_text().contains("centre: made")));
    let title = format!("ft-shot-full {}", std::process::id());
    let log = setup.root.0.join("full.log");
    let probe = ChildGuard::spawn(std::process::Command::new(env!("CARGO_BIN_EXE_ft-probe"))
        .args(["fullscreen", &title]).env("FT_PROBE_LOG", &log));
    assert!(wait_until(WAIT, || read_to_string(&log).is_ok_and(|s| s.contains("probe: full"))));
    let full = find("FtFull", &title).unwrap();
    assert_eq!(pid_of(full), probe.0.id());
    if foreground() != full {
        send_to(full, ft_launcher_win::windows::Win32::UI::WindowsAndMessaging::WM_APP + 1, full.0 as usize);
    }
    assert!(wait_until(WAIT, || foreground() == full), "probe not in front: {:?}", read_to_string(&log));
    assert!(wait_until(WAIT, || shot(&app, 503) == 2 && foreground() == full),
        "registration status {}, probe {:?}", shot(&app, 503), read_to_string(&log));
    // Ask the same fixture to become a framed quarter-screen window.
    assert_eq!(send_to(full, ft_launcher_win::windows::Win32::UI::WindowsAndMessaging::WM_APP + 2, 0), 1);
    assert!(wait_until(WAIT, || shot(&app, 503) == 1));
    drop(probe);
    for action in [CRASH, FREEZE] {
        let before = shot(&app, EXITS);
        invoke(&app, action);
        assert!(wait_until(WAIT, || shot(&app, EXITS) > before));
        assert_eq!(read_to_string(&file).unwrap(), saved);
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1);
        assert_eq!(read_to_string(folder.join("existing")).unwrap(), "unchanged");
    }
    app.quit_clean();
}

#[test]
#[ignore = "requires desktop lock and isolated startup seam"]
fn screenshot_backup_is_atomic_and_restore_leaves_it_alone() {
    use ft_launcher_win::app::WM_TEST_BACKUP;
    use std::fs::{read_to_string, write};
    let _one = serial();
    let setup = isolated("shot-backup");
    let path = setup.data.join("screenshot.json");
    let backup = setup.root.0.join("backup.json");
    write(setup.data.join("backup-path.txt"), backup.to_str().unwrap()).unwrap();
    let initial = r#"{"v":1,"data":{"quality":36,"format":"invalid","extension":[ 42 ]}}"#;
    write(&path, initial).unwrap();
    let app = setup.start_test_build();
    assert_eq!(app.command(WM_TEST_BACKUP, 1), 1);
    let data = read_to_string(&backup).unwrap();
    assert!(data.contains("\"screenshot\"") && data.contains("\"quality\": 36") && data.contains("\"format\": \"png\""));
    assert!(!data.contains("extension"));
    assert_eq!(app.command(WM_TEST_BACKUP, 3), 1);
    assert_eq!(read_to_string(&path).unwrap(), initial);
    let changed = data.replace("\"quality\": 36", "\"quality\": 67");
    write(&backup, changed.replace("\"quality\": 67", "\"quality\": 101")).unwrap();
    assert_eq!(app.command(WM_TEST_BACKUP, 2), 2);
    assert_eq!(read_to_string(&path).unwrap(), initial);
    write(&backup, &changed).unwrap();
    assert_eq!(app.command(WM_TEST_BACKUP, 2), 1);
    let merged = read_to_string(&path).unwrap();
    assert!(merged.contains("\"quality\":67") && merged.contains("\"extension\":[ 42 ]"));
    app.quit_clean();
}

#[test]
#[ignore = "requires desktop lock and the release launcher"]
fn screenshot_release_start_preserves_invalid_fields_and_releases_its_registration() {
    use ft_launcher_win::windows::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, UnregisterHotKey, MOD_CONTROL, MOD_ALT, MOD_SHIFT};
    let _one = serial();
    let setup = isolated("shot-release");
    setup.write_settings();
    let path = setup.data.join("screenshot.json");
    let source = r#"{"v":1,"data":{"capture_key":"Ctrl+Alt+Shift+F13","format":"invalid"}}"#;
    std::fs::write(&path, source).unwrap();
    let free = || {
        // SAFETY: this thread's temporary probe registration.
        unsafe {
            if RegisterHotKey(None, 0x3F06, MOD_CONTROL | MOD_ALT | MOD_SHIFT, 0x7C).is_err() {
                return false;
            }
            UnregisterHotKey(None, 0x3F06).unwrap();
        }
        true
    };
    assert!(free());
    let exe = std::path::Path::new(env!("CARGO_BIN_EXE_finaltools")).parent().unwrap().parent().unwrap().join("release/finaltools.exe");
    let mut child = ChildGuard::spawn(std::process::Command::new(exe).arg("--data-dir").arg(&setup.data));
    let title = ft_launcher_win::instance::window_title(&setup.data);
    let launcher = || find(ft_launcher_win::instance::CLASS, &title).filter(|h| pid_of(*h) == child.0.id());
    assert!(wait_until(WAIT, || launcher().is_some() && !free()));
    close(launcher().unwrap());
    assert_eq!(child.wait_for(Duration::from_secs(15)), Some(0));
    assert!(free());
    assert_eq!(std::fs::read_to_string(path).unwrap(), source);
}
