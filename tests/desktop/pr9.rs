//! 04-preferences PR 9: the 剪贴板历史, 动作, 数据 and 关于 pages, through the real settings window. Each test runs
//! its own data folder. Controls are acted on through `WM_TEST_FORM`, posted, since a confirm may open; the confirms
//! themselves get real keys. Clipboard history is seeded into the store before the engine starts
//! (`test-clip-seed.txt`), so no test here writes the clipboard; 打开数据目录 and 复制诊断信息 only write
//! `desk-handed.txt` in a test build. Pages are found by title in `settings_pages`, never by row.

use std::collections::BTreeMap;

use ft_launcher_core::catalog::EntryKey;
use ft_launcher_core::user::{UserData, UserItem};
use ft_launcher_win::app::{WM_TEST_FORM, WM_TEST_SETTINGS};
use ft_launcher_win::settings::more::ids;
use ft_launcher_win::windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use ft_launcher_win::windows::Win32::UI::Input::KeyboardAndMouse::{VK_ESCAPE, VK_RETURN, VK_TAB};
use ft_launcher_win::windows::Win32::UI::WindowsAndMessaging::PostMessageW;
use ft_prefs_core::clipfields::ClipField;
use ft_prefs_core::groups::{decode, Group, Value};

use super::kit::*;

const QUERY: usize = 5;
const CLOSE: usize = 3;
const CLASS: &str = ft_launcher_win::settings::CLASS;
const SECRET: &str = "secret-示例";
/// `WM_TEST_FORM`'s actions.
const CLICK: usize = 0;
const TYPE_AND_COMMIT: usize = 1;
const TYPE: usize = 3;

/// The settings lines of one complete state file: `settings_<key>\t<value>` as `key` → `value`.
fn lines_of(setup: &Setup) -> Option<BTreeMap<String, String>> {
    let text = std::fs::read_to_string(setup.state_file()).ok()?;
    if !text.lines().any(|l| l.starts_with("catalog\t")) {
        return None;
    }
    Some(text.lines().filter_map(|l| l.strip_prefix("settings_")).filter_map(|l| l.split_once('\t')).map(|(k, v)| (k.to_string(), v.to_string())).collect())
}

/// Asks the launcher to write the settings window's controls until they pass `pred`; panics with the last seen.
fn query(l: &Launcher, setup: &Setup, what: &str, pred: impl Fn(&BTreeMap<String, String>) -> bool) -> BTreeMap<String, String> {
    let mut last = None;
    let ok = wait_until(WAIT, || {
        assert_eq!(l.command(WM_TEST_SETTINGS, QUERY), 1, "the launcher answered the query");
        last = lines_of(setup);
        last.as_ref().is_some_and(&pred)
    });
    assert!(ok, "{what}: not reached; last settings lines {last:?}\n{}", desk_report());
    last.unwrap()
}

fn line<'a>(m: &'a BTreeMap<String, String>, key: &str) -> &'a str {
    m.get(key).map_or("", String::as_str)
}

/// A form control's line.
fn form(m: &BTreeMap<String, String>, id: u16) -> &str {
    line(m, &format!("form_{id}"))
}

/// Runs 设置 from a summon, then shows the page titled `title`.
fn open_page(l: &Launcher, setup: &Setup, title: &str) -> HWND {
    l.summon();
    l.search("shezhi");
    press(VK_RETURN);
    let mut hwnd = HWND::default();
    assert!(
        wait_until(WAIT, || {
            hwnd = windows_of_process(CLASS, l.pid()).into_iter().find(|h| is_shown(*h)).unwrap_or_default();
            !hwnd.is_invalid() && foreground() == hwnd && !l.shown()
        }),
        "the settings window in front\n{}",
        desk_report()
    );
    show_page(l, setup, title);
    hwnd
}

fn show_page(l: &Launcher, setup: &Setup, title: &str) -> BTreeMap<String, String> {
    let m = query(l, setup, "the page list", |m| m.contains_key("pages"));
    let row = line(&m, "pages").split(',').position(|t| t == title).unwrap_or_else(|| panic!("{title} is not listed: {}", line(&m, "pages")));
    assert_eq!(l.command(WM_TEST_SETTINGS, 6 | (row << 16)), 1);
    query(l, setup, title, |m| line(m, "page") == title)
}

/// Posts one action on control `id` of the page shown; `text` is what is typed, for the typing actions.
fn act(l: &Launcher, setup: &Setup, id: u16, action: usize, text: &str) {
    std::fs::write(setup.data.join("form-input.txt"), text).unwrap();
    assert_eq!(pid_of(l.hwnd), l.pid(), "this test's launcher");
    let wp = usize::from(id) | (action << 16);
    // SAFETY: posting a message with no pointers to this test's own launcher window.
    unsafe { PostMessageW(Some(l.hwnd), WM_TEST_FORM, WPARAM(wp), LPARAM(0)) }.expect("the post");
}

fn wait_dialog(l: &Launcher, title: &str) {
    l.wait(&format!("the confirm 「{title}」 open"), |s| s.dialog.as_deref() == Some(title));
}

fn wait_closed(l: &Launcher, what: &str) {
    l.wait(&format!("{what}: the confirm closed"), |s| s.dialog.is_none());
}

fn wait_log(l: &Launcher, what: &str, pred: impl Fn(&str) -> bool) -> String {
    let mut text = String::new();
    let met = wait_until(WAIT, || {
        text = l.log_text();
        pred(&text)
    });
    assert!(met, "{what}\n{text}");
    text
}

fn clip_file(setup: &Setup) -> Value {
    decode(Group::Clipboard, &std::fs::read_to_string(setup.data.join(Group::Clipboard.file())).unwrap()).unwrap()
}

fn max_items(setup: &Setup) -> u64 {
    match clip_file(setup) {
        Value::Clipboard(c) => ClipField::MaxItems.value(&c),
        other => panic!("not the clipboard group: {other:?}"),
    }
}

fn close_settings(l: &Launcher) {
    assert_eq!(l.command(WM_TEST_SETTINGS, CLOSE), 1);
    assert!(wait_until(WAIT, || windows_of_process(CLASS, l.pid()).into_iter().all(|h| !is_shown(h))), "the settings window closed");
}

/// K-423 (REQ-429, SAFE-404): with ten items, 最大条数 3 first asks; Enter takes the default 取消 and nothing
/// changes; confirmed, the setting is saved and seven items go.
#[test]
fn k423_a_smaller_limit_asks_before_history_goes() {
    let _one = serial();
    let setup = Setup::new("pr9-k423");
    std::fs::write(setup.data.join("test-clip-seed.txt"), "10").unwrap();
    let l = setup.start_test_build();
    let before = max_items(&setup);
    let field = ids::CLIP_FIELD;
    open_page(&l, &setup, "剪贴板历史");
    // A normal start holds nothing: no line, and the field shows the stored value.
    query(&l, &setup, "no hold", |m| form(m, ids::HELD) == "hidden" && form(m, field) == before.to_string());
    show_page(&l, &setup, "数据");
    query(&l, &setup, "ten items", |m| form(m, ids::CLIPBOARD).starts_with("剪贴板历史：共 10 条"));
    show_page(&l, &setup, "剪贴板历史");

    act(&l, &setup, field, TYPE_AND_COMMIT, "3");
    wait_dialog(&l, "移除剪贴板历史");
    wait_log(&l, "the dry run counted seven", |t| t.contains("would remove 7 items"));
    press(VK_RETURN);
    wait_closed(&l, "Enter");
    wait_log(&l, "Enter cancelled", |t| t.contains("confirm 「移除剪贴板历史」 cancelled"));
    let m = query(&l, &setup, "the value in effect back", |m| form(m, field) == before.to_string());
    assert_eq!(form(&m, field + 1), "", "no reason shows after a cancel");
    assert_eq!(max_items(&setup), before, "nothing was saved");

    act(&l, &setup, field, TYPE_AND_COMMIT, "3");
    wait_dialog(&l, "移除剪贴板历史");
    press(VK_TAB);
    press(VK_RETURN);
    wait_closed(&l, "Tab, Enter");
    assert!(wait_until(WAIT, || max_items(&setup) == 3), "最大条数 3 saved");
    query(&l, &setup, "the field shows 3", |m| form(m, field) == "3");
    show_page(&l, &setup, "数据");
    query(&l, &setup, "three items left", |m| form(m, ids::CLIPBOARD).starts_with("剪贴板历史：共 3 条"));
    close_settings(&l);
}

/// K-424 (REQ-430): a template without {q} is refused with 03's reason and the list does not change.
#[test]
fn k424_a_template_without_q_is_refused() {
    let _one = serial();
    let setup = Setup::new("pr9-k424");
    let l = setup.start_test_build();
    open_page(&l, &setup, "动作");
    let m = query(&l, &setup, "the engine list", |m| !form(m, ids::ENGINES).is_empty());
    let rows = form(&m, ids::ENGINES).to_string();
    act(&l, &setup, ids::ENGINE_NAME, TYPE, "Example");
    act(&l, &setup, ids::ENGINE_TEMPLATE, TYPE, "https://example.com/");
    act(&l, &setup, ids::ADD, CLICK, "");
    let m = query(&l, &setup, "the reason", |m| form(m, ids::ENGINE_REASON) == "地址模板里要有一个 {q}，代表搜索的文字。");
    assert_eq!(form(&m, ids::ENGINES), rows, "the list is unchanged");
    let file = std::fs::read_to_string(setup.data.join(Group::Actions.file())).unwrap_or_default();
    assert!(!file.contains("example.com"), "nothing saved: {file}");
    // The same row with {q} is taken.
    act(&l, &setup, ids::ENGINE_TEMPLATE, TYPE, "https://example.com/?q={q}");
    act(&l, &setup, ids::ADD, CLICK, "");
    query(&l, &setup, "one more row", |m| form(m, ids::ENGINES) != rows && form(m, ids::ENGINE_REASON).is_empty());
    assert!(wait_until(WAIT, || std::fs::read_to_string(setup.data.join(Group::Actions.file())).unwrap_or_default().contains("example.com/?q={q}")));
    close_settings(&l);
}

fn seeded_user(setup: &Setup) -> UserData {
    let lock = EntryKey::new("action|lock");
    let sleep = EntryKey::new("action|sleep");
    let mut user = UserData {
        user_items: vec![UserItem { path: setup.data.display().to_string(), is_dir: true }],
        pinned: vec![lock.clone()],
        recents: vec![sleep.clone()],
        ..UserData::default()
    };
    user.aliases.insert(lock, vec![SECRET.to_string()]);
    user.history.by_query.entry(SECRET.to_string()).or_default().insert(sleep, Default::default());
    user
}

/// K-428 (REQ-431, REQ-432, SAFE-404): the 数据 page's readouts; 清空使用历史 asks first (Enter cancels), then
/// empties 最近区 and 学习记录 only: user items, aliases, pins and the clipboard history stay.
#[test]
fn k428_clearing_usage_history_keeps_everything_else() {
    let _one = serial();
    let setup = Setup::new("pr9-k428");
    setup.write_user_data(&seeded_user(&setup));
    std::fs::write(setup.data.join("test-clip-seed.txt"), "2").unwrap();
    let l = setup.start_test_build();
    open_page(&l, &setup, "数据");
    let m = query(&l, &setup, "the readouts", |m| form(m, ids::USAGE).starts_with("使用历史：最近区 1 项，学习记录 1 条") && form(m, ids::CLIPBOARD).starts_with("剪贴板历史：共 2 条"));
    let settings = form(&m, ids::SETTINGS_DATA).to_string();
    assert!(settings.starts_with("设置与指令数据：自添条目 1 项，别名 1 个，固定 1 项"), "{settings}");
    assert_eq!(form(&m, ids::DIR), setup.data.display().to_string());

    act(&l, &setup, ids::CLEAR_USAGE, CLICK, "");
    wait_dialog(&l, "清空使用历史");
    press(VK_RETURN);
    wait_closed(&l, "Enter");
    let m = query(&l, &setup, "still there", |m| form(m, ids::USAGE).starts_with("使用历史：最近区 1 项"));
    assert_eq!(form(&m, ids::DATA_LINE), "");

    act(&l, &setup, ids::CLEAR_USAGE, CLICK, "");
    wait_dialog(&l, "清空使用历史");
    press(VK_TAB);
    press(VK_RETURN);
    wait_closed(&l, "Tab, Enter");
    let m = query(&l, &setup, "usage history empty", |m| form(m, ids::USAGE).starts_with("使用历史：最近区 0 项，学习记录 0 条"));
    assert_eq!(form(&m, ids::DATA_LINE), "已清空使用历史。");
    assert!(form(&m, ids::SETTINGS_DATA).starts_with("设置与指令数据：自添条目 1 项，别名 1 个，固定 1 项"), "{m:?}");
    assert!(form(&m, ids::CLIPBOARD).starts_with("剪贴板历史：共 2 条"), "the clipboard history stays: {m:?}");
    close_settings(&l);
    let s = l.state();
    assert!(s.actions.iter().any(|a| a.section == "Pinned"), "the pin stays: {:?}", s.actions);
}

/// K-426's diagnostics half (REQ-436, SAFE-406): 复制诊断信息 hands over numbers only; nothing from user data.
#[test]
fn k426_diagnostics_hold_no_user_data() {
    let _one = serial();
    let setup = Setup::new("pr9-k426");
    setup.write_user_data(&seeded_user(&setup));
    let l = setup.start_test_build();
    open_page(&l, &setup, "关于");
    act(&l, &setup, ids::COPY_DIAGNOSTICS, CLICK, "");
    query(&l, &setup, "copied", |m| form(m, ids::ABOUT_LINE) == "已复制诊断信息。");
    let handed = std::fs::read_to_string(setup.data.join("desk-handed.txt")).unwrap();
    let copy = handed.lines().find_map(|l| l.strip_prefix("copy\t")).expect("a copy handed over").replace("\\n", "\n");
    assert!(copy.starts_with("FinalTools 诊断信息\n"), "{copy}");
    assert!(copy.contains("操作系统：Windows "), "{copy}");
    assert!(copy.contains("别名：1\n") && copy.contains("固定：1\n"), "{copy}");
    assert!(!copy.contains(SECRET), "{copy}");
    assert!(!copy.contains(&setup.data.display().to_string()), "{copy}");
    // 打开日志文件夹 hands the data folder over and opens nothing.
    act(&l, &setup, ids::OPEN_LOG, CLICK, "");
    assert!(wait_until(WAIT, || std::fs::read_to_string(setup.data.join("desk-handed.txt")).unwrap_or_default().contains("open\t")));
    // The notices box is the page's first control.
    let m = query(&l, &setup, "the version", |m| form(m, ids::VERSION).starts_with("版本 "));
    assert_eq!(form(&m, ids::VERSION + 1), "许可证：MIT OR Apache-2.0");
    close_settings(&l);
}

/// REQ-437: with 详细日志 off the trace writes nothing; switched on, the next summon's trace line is written.
#[test]
fn verbose_log_off_writes_no_trace_line() {
    let _one = serial();
    let setup = Setup::new("pr9-verbose");
    // The trace follows the switch, as in a normal build.
    std::fs::write(setup.data.join("test-verbose-rule.txt"), "").unwrap();
    let l = setup.start_test_build();
    l.summon();
    press(VK_ESCAPE);
    assert!(wait_until(WAIT, || !l.shown()), "hidden");
    assert!(!l.log_text().contains("hotkey: "), "no trace line with 详细日志 off:\n{}", l.log_text());
    open_page(&l, &setup, "数据");
    query(&l, &setup, "off", |m| form(m, ids::VERBOSE) == "off");
    act(&l, &setup, ids::VERBOSE, CLICK, "");
    query(&l, &setup, "on", |m| form(m, ids::VERBOSE) == "on");
    let prefs = std::fs::read_to_string(setup.data.join(Group::Preferences.file())).unwrap();
    assert!(prefs.contains("\"verbose_log\": true") || prefs.contains("\"verbose_log\":true"), "{prefs}");
    close_settings(&l);
    l.summon();
    wait_log(&l, "a trace line once on", |t| t.contains("hotkey: "));
    press(VK_ESCAPE);
}

/// SAFE-404 for 恢复默认列表 and 清空日志: Enter takes 取消.
#[test]
fn the_other_confirms_default_to_cancel() {
    let _one = serial();
    let setup = Setup::new("pr9-confirms");
    let l = setup.start_test_build();
    open_page(&l, &setup, "动作");
    act(&l, &setup, ids::ENGINE_NAME, TYPE, "Example");
    act(&l, &setup, ids::ENGINE_TEMPLATE, TYPE, "https://example.com/?q={q}");
    act(&l, &setup, ids::ADD, CLICK, "");
    let m = query(&l, &setup, "four rows", |m| form(m, ids::ENGINES).ends_with("\t4"));
    let rows = form(&m, ids::ENGINES).to_string();
    act(&l, &setup, ids::DEFAULTS, CLICK, "");
    wait_dialog(&l, "恢复默认搜索引擎");
    press(VK_RETURN);
    wait_closed(&l, "Enter on 恢复默认搜索引擎");
    query(&l, &setup, "still four", |m| form(m, ids::ENGINES) == rows);

    show_page(&l, &setup, "数据");
    let log_before = std::fs::metadata(setup.data.join("launcher.log")).map(|m| m.len()).unwrap_or(0);
    act(&l, &setup, ids::CLEAR_LOG, CLICK, "");
    wait_dialog(&l, "清空日志");
    press(VK_RETURN);
    wait_closed(&l, "Enter on 清空日志");
    wait_log(&l, "cancelled", |t| t.contains("confirm 「清空日志」 cancelled"));
    assert!(std::fs::metadata(setup.data.join("launcher.log")).map(|m| m.len()).unwrap_or(0) >= log_before, "the log was kept");
    act(&l, &setup, ids::CLEAR_LOG, CLICK, "");
    wait_dialog(&l, "清空日志");
    press(VK_TAB);
    press(VK_RETURN);
    wait_closed(&l, "Tab, Enter on 清空日志");
    query(&l, &setup, "cleared", |m| form(m, ids::DATA_LINE) == "已清空日志。");
    assert!(!l.log_text().contains("confirm 「清空日志」 cancelled"), "the earlier lines went");
    close_settings(&l);
}

/// The prompt of this launcher in front, once there is one.
fn front_prompt(l: &Launcher) -> HWND {
    let mut h = HWND::default();
    assert!(
        wait_until(WAIT, || {
            h = foreground();
            pid_of(h) == l.pid() && class_of(h) == ft_launcher_win::dialogs::PROMPT_CLASS
        }),
        "a prompt of this launcher in front\n{}",
        desk_report()
    );
    h
}

fn window_text(h: HWND) -> String {
    use ft_launcher_win::windows::Win32::UI::WindowsAndMessaging::GetWindowTextW;
    let mut buf = [0u16; 256];
    // SAFETY: the buffer outlives the call, which writes at most its length.
    let n = unsafe { GetWindowTextW(h, &mut buf) };
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

/// The children of `dialog` of window class `class`, in z order, each with its text and its rectangle in the
/// dialog's client coordinates.
fn children(dialog: HWND, class: &str) -> Vec<(String, ft_launcher_win::windows::Win32::Foundation::RECT)> {
    use ft_launcher_win::windows::core::HSTRING;
    use ft_launcher_win::windows::Win32::Foundation::{POINT, RECT};
    use ft_launcher_win::windows::Win32::Graphics::Gdi::ScreenToClient;
    use ft_launcher_win::windows::Win32::UI::WindowsAndMessaging::{FindWindowExW, GetWindowRect};
    let mut out = Vec::new();
    let mut after = HWND::default();
    loop {
        // SAFETY: plain queries on a window of this test's launcher.
        let next = unsafe { FindWindowExW(Some(dialog), Some(after), &HSTRING::from(class), None) }.unwrap_or_default();
        if next.is_invalid() {
            return out;
        }
        let mut r = RECT::default();
        // SAFETY: as above.
        unsafe {
            let _ = GetWindowRect(next, &mut r);
            let mut a = POINT { x: r.left, y: r.top };
            let mut b = POINT { x: r.right, y: r.bottom };
            let _ = ScreenToClient(dialog, &mut a);
            let _ = ScreenToClient(dialog, &mut b);
            r = RECT { left: a.x, top: a.y, right: b.x, bottom: b.y };
        }
        out.push((window_text(next), r));
        after = next;
    }
}

/// 02's clear dialog after PR 9 gave it a shared body: the same title, texts, check box, size (400 by 156 DIP) and
/// places as on main; only D1's default changed (Enter on the check box cancels). Its dark style is
/// `appearance_captures_are_saved`'s capture, unchanged.
#[test]
fn the_clear_dialog_keeps_its_layout() {
    use ft_launcher_win::windows::Win32::Foundation::RECT;
    use ft_launcher_win::windows::Win32::UI::HiDpi::GetDpiForWindow;
    use ft_launcher_win::windows::Win32::UI::WindowsAndMessaging::GetWindowRect;
    let _one = serial();
    let setup = Setup::new("pr9-clear-layout");
    std::fs::write(setup.data.join("test-clip-seed.txt"), "2").unwrap();
    let l = setup.start_test_build();
    l.history();
    l.choose_clear("清空全部");
    let prompt = front_prompt(&l);
    // SAFETY: plain queries on a window of this test's launcher.
    let dpi = unsafe { GetDpiForWindow(prompt) } as i32;
    let px = |dip: i32| dip * dpi / 96;
    let mut r = RECT::default();
    // SAFETY: as above.
    unsafe { GetWindowRect(prompt, &mut r) }.expect("the dialog's rectangle");
    assert_eq!((r.right - r.left, r.bottom - r.top), (px(400), px(156)), "the size on main");
    assert_eq!(window_text(prompt), "清空剪贴板历史");
    let labels = children(prompt, "Static");
    assert_eq!(labels.len(), 1, "{labels:?}");
    assert_eq!(labels[0].0, "清空全部历史项？置顶的条目默认保留。");
    let w = px(400) - 2;
    let near = |a: RECT, b: (i32, i32, i32, i32)| (a.left - b.0).abs() <= 1 && (a.top - b.1).abs() <= 1 && (a.right - a.left - b.2).abs() <= 1 && (a.bottom - a.top - b.3).abs() <= 1;
    assert!(near(labels[0].1, (px(12), px(12), px(400) - px(24), px(28))), "the label's place: {:?}", labels[0].1);
    let buttons = children(prompt, "Button");
    let names: Vec<&str> = buttons.iter().map(|(t, _)| t.as_str()).collect();
    assert_eq!(names, ["同时移除置顶项", "清空", "取消"], "the controls in tab order");
    assert!(near(buttons[0].1, (px(12), px(48), px(400) - px(24), px(28))), "the check box's place: {:?}", buttons[0].1);
    let h = px(156) - 2;
    assert!(near(buttons[1].1, (px(400) - px(196), px(156) - px(52), px(88), px(32))), "清空's place: {:?} ({w}, {h})", buttons[1].1);
    assert!(near(buttons[2].1, (px(400) - px(100), px(156) - px(52), px(88), px(32))), "取消's place: {:?}", buttons[2].1);
    // D1: Enter on the focused check box cancels, and the history stays.
    press(VK_RETURN);
    l.wait("the dialog closed", |s| s.dialog.is_none());
    assert!(l.shown(), "the history stays");
    press(VK_ESCAPE);
    l.wait_hidden("the history hid");
    // The 数据 page opens the same dialog; Space ticks 同时移除置顶项, Tab reaches 清空.
    open_page(&l, &setup, "数据");
    query(&l, &setup, "two items", |m| form(m, ids::CLIPBOARD).starts_with("剪贴板历史：共 2 条"));
    act(&l, &setup, ids::CLEAR_CLIPBOARD, CLICK, "");
    wait_dialog(&l, "清空剪贴板历史");
    let prompt = front_prompt(&l);
    let names: Vec<String> = children(prompt, "Button").into_iter().map(|(t, _)| t).collect();
    assert_eq!(names, ["同时移除置顶项", "清空", "取消"]);
    press(ft_launcher_win::windows::Win32::UI::Input::KeyboardAndMouse::VK_SPACE);
    press(VK_TAB);
    press(VK_RETURN);
    wait_closed(&l, "Space, Tab, Enter");
    let m = query(&l, &setup, "cleared", |m| form(m, ids::CLIPBOARD).starts_with("剪贴板历史：共 0 条"));
    assert_eq!(form(&m, ids::DATA_LINE), "已移除 2 条剪贴板历史。");
    close_settings(&l);
}

/// Starts a launcher whose clipboard.json cannot be used, with five items 400 days old (past 02's default of 90
/// days to keep, inside the hold's 3650). The reset brings 02's default history hotkey, Alt+Shift+V, so the test
/// holds it first, as K-429 does, and the launcher registers nothing on the desktop for it.
fn start_reset(setup: &Setup) -> (Launcher, HeldChord) {
    use ft_launcher_win::windows::Win32::UI::Input::KeyboardAndMouse::{HOT_KEY_MODIFIERS, MOD_ALT, MOD_SHIFT};
    let held = hold_chord(HOT_KEY_MODIFIERS(MOD_ALT.0 | MOD_SHIFT.0), 0x56);
    setup.write_settings();
    std::fs::write(setup.data.join("clipboard.json"), "这不是设置 {").unwrap();
    std::fs::write(setup.data.join("test-clip-seed.txt"), "5,400").unwrap();
    let l = setup.start_as_written();
    assert_eq!(l.state().build.as_deref(), Some("desktop-tests"), "not a desktop-tests build: no input is sent");
    (l, held)
}

fn items(l: &Launcher, setup: &Setup, n: u32, what: &str) {
    show_page(l, setup, "数据");
    query(l, setup, what, |m| form(m, ids::CLIPBOARD).starts_with(&format!("剪贴板历史：共 {n} 条")));
    show_page(l, setup, "剪贴板历史");
}

/// The hold after a reset: nothing goes at the start; 按当前设置整理历史 cancelled changes nothing and keeps the hold;
/// a 记录 edit is saved and keeps the hold; the trim confirmed removes what the defaults remove and ends the hold.
#[test]
fn a_reset_holds_history_until_the_trim_is_confirmed() {
    let _one = serial();
    let setup = Setup::new("pr9-hold");
    let (l, _held) = start_reset(&setup);
    l.wait_notice("the reset notice", "设置无法读取");
    open_page(&l, &setup, "数据");
    items(&l, &setup, 5, "five items kept at the start");
    let m = query(&l, &setup, "the hold line", |m| form(m, ids::HELD) != "hidden" && !form(m, ids::HELD).is_empty());
    assert_eq!(form(&m, ids::CLIP_FIELD), "2000", "the page shows the defaults");

    act(&l, &setup, ids::TIDY, CLICK, "");
    wait_dialog(&l, "移除剪贴板历史");
    wait_log(&l, "the dry run counted five", |t| t.contains("would remove 5 items"));
    press(VK_RETURN);
    wait_closed(&l, "Enter");
    items(&l, &setup, 5, "cancelled: five items");
    query(&l, &setup, "cancelled: the hold stays", |m| form(m, ids::HELD) != "hidden");

    act(&l, &setup, ids::RECORD, CLICK, "");
    query(&l, &setup, "记录 off", |m| form(m, ids::RECORD) == "off" && form(m, ids::HELD) != "hidden");
    match clip_file(&setup) {
        Value::Clipboard(c) => assert!(!c.record, "记录 saved"),
        other => panic!("{other:?}"),
    }
    items(&l, &setup, 5, "a 记录 edit keeps the hold: five items");
    act(&l, &setup, ids::RECORD, CLICK, "");
    query(&l, &setup, "记录 on", |m| form(m, ids::RECORD) == "on");

    act(&l, &setup, ids::TIDY, CLICK, "");
    wait_dialog(&l, "移除剪贴板历史");
    press(VK_TAB);
    press(VK_RETURN);
    wait_closed(&l, "Tab, Enter");
    query(&l, &setup, "the hold ended", |m| form(m, ids::HELD) == "hidden");
    items(&l, &setup, 0, "the trim removed the five");
    assert_eq!(max_items(&setup), 2000, "the limits are the defaults");
    close_settings(&l);
}

/// The hold after a reset ends when the person sets one of the held limits: a value that removes nothing is saved
/// with no confirm, and the history stays; a later value that would remove asks, and 取消 leaves it as it was.
#[test]
fn setting_a_held_limit_ends_the_hold() {
    let _one = serial();
    let setup = Setup::new("pr9-hold-edit");
    let (l, _held) = start_reset(&setup);
    l.wait_notice("the reset notice", "设置无法读取");
    open_page(&l, &setup, "数据");
    items(&l, &setup, 5, "five items kept at the start");
    let retention = ids::CLIP_FIELD + 3;
    act(&l, &setup, retention, TYPE_AND_COMMIT, "3650");
    query(&l, &setup, "saved, the hold ended", |m| form(m, retention) == "3650" && form(m, ids::HELD) == "hidden");
    match clip_file(&setup) {
        Value::Clipboard(c) => assert_eq!(ClipField::RetentionDays.value(&c), 3650),
        other => panic!("{other:?}"),
    }
    items(&l, &setup, 5, "nothing removed");
    act(&l, &setup, retention, TYPE_AND_COMMIT, "90");
    wait_dialog(&l, "移除剪贴板历史");
    wait_log(&l, "the dry run counted five", |t| t.contains("would remove 5 items"));
    press(VK_RETURN);
    wait_closed(&l, "Enter");
    query(&l, &setup, "the value in effect back", |m| form(m, retention) == "3650" && form(m, ids::HELD) == "hidden");
    items(&l, &setup, 5, "cancelled: five items");
    close_settings(&l);
}
