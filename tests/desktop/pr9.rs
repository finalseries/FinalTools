//! 04-preferences PR 9: the 剪贴板历史, 动作, 数据 and 关于 pages, through the real settings window. Each test runs
//! its own data folder and holds the driven desktop (`Desk`). Controls are acted on through `WM_TEST_FORM`, posted,
//! since a confirm may open; the confirms themselves get real keys, each sent only once the intended control of the
//! prompt in front has the focus (`key_on`). Each typed value is seen in the form before the next action is posted. Clipboard history is seeded into the
//! store before the engine starts (`test-clip-seed.txt`), so no test here writes the clipboard; 打开数据目录 and
//! 复制诊断信息 only write `desk-handed.txt` in a test build. Files are read decoded, inside bounded waits. Pages are
//! found by title in `settings_pages`, never by row.

use std::collections::BTreeMap;

use ft_launcher_core::catalog::EntryKey;
use ft_launcher_core::user::{UserData, UserItem};
use ft_launcher_win::app::{WM_TEST_FORM, WM_TEST_SETTINGS};
use ft_launcher_win::settings::more::ids;
use ft_launcher_win::windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use ft_launcher_win::windows::Win32::UI::Input::KeyboardAndMouse::{VIRTUAL_KEY, VK_ESCAPE, VK_RETURN, VK_SPACE, VK_TAB};
use ft_launcher_win::windows::Win32::UI::WindowsAndMessaging::PostMessageW;
use ft_prefs_core::clipfields::ClipField;
use ft_prefs_core::cliphold::{self, Limits};
use ft_prefs_core::groups::{decode, Group, Value};

use crate::kit::*;

const QUERY: usize = 5;
const CLOSE: usize = 3;
const CLASS: &str = ft_launcher_win::settings::CLASS;
const SECRET: &str = "secret-示例";
const HOLD_FILE: &str = cliphold::FILE;
/// `WM_TEST_FORM`'s actions.
const CLICK: usize = 0;
const TYPE_AND_COMMIT: usize = 1;
const TYPE: usize = 3;
const FOCUS: usize = 4;
/// 保留天数's field.
const RETENTION: u16 = ids::CLIP_FIELD + 3;

/// The settings lines of one complete state file: `settings_<key>\t<value>` as `key` → `value`, values decoded.
fn lines_of(setup: &Setup) -> Option<BTreeMap<String, String>> {
    let text = std::fs::read_to_string(setup.state_file()).ok()?;
    if !text.lines().any(|l| l.starts_with("catalog\t")) {
        return None;
    }
    Some(text.lines().filter_map(|l| l.strip_prefix("settings_")).filter_map(|l| l.split_once('\t')).map(|(k, v)| (k.to_string(), unescape(v))).collect())
}

/// The state file's and `desk-handed.txt`'s escapes undone: `\\`, `\t`, `\n`, `\r`.
fn unescape(v: &str) -> String {
    let mut out = String::new();
    let mut chars = v.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some(o) => out.push(o),
            None => out.push('\\'),
        }
    }
    out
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

/// The name of the selected line of the input window: a row's or an action's.
fn picked(s: &State) -> Option<&str> {
    match s.pick.as_ref()? {
        (list, i) if list == "row" => s.rows.get(*i).map(|r| r.name.as_str()),
        (list, i) if list == "action" => s.actions.get(*i).map(|a| a.name.as_str()),
        _ => None,
    }
}

/// Runs 设置 from a summon, then shows the page titled `title`. Enter is sent once 设置 is the selected line and the
/// input window is in front.
fn open_page(l: &Launcher, setup: &Setup, title: &str) -> HWND {
    l.summon();
    l.search("shezhi");
    l.wait("设置 selected", |s| picked(s) == Some("设置"));
    assert!(wait_until(WAIT, || foreground() == l.hwnd), "the input window in front before Enter\n{}", desk_report());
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

fn post(l: &Launcher, id: u16, action: usize) {
    assert_eq!(pid_of(l.hwnd), l.pid(), "this test's launcher");
    let wp = usize::from(id) | (action << 16);
    // SAFETY: posting a message with no pointers to this test's own launcher window.
    unsafe { PostMessageW(Some(l.hwnd), WM_TEST_FORM, WPARAM(wp), LPARAM(0)) }.expect("the post");
}

/// Posts a click on control `id`; the input file is left as it is.
fn click(l: &Launcher, id: u16) {
    post(l, id, CLICK);
}

/// Posts `text` typed into field `id` (committed or not), then waits until its effect is seen: the form shows the
/// text, a confirm opened, or the page changed otherwise (a refusal's reason, the value put back). The input file is
/// read before any of these, so the next action may write it again.
fn typed(l: &Launcher, setup: &Setup, id: u16, action: usize, text: &str) {
    assert_eq!(l.command(WM_TEST_SETTINGS, QUERY), 1);
    let before = lines_of(setup).map(|m| m.into_iter().filter(|(k, _)| k.starts_with("form_")).collect::<BTreeMap<_, _>>());
    std::fs::write(setup.data.join("form-input.txt"), text).unwrap();
    post(l, id, action);
    let mut last = None;
    let ok = wait_until(WAIT, || {
        if l.state().dialog.is_some() {
            return true;
        }
        assert_eq!(l.command(WM_TEST_SETTINGS, QUERY), 1);
        last = lines_of(setup).map(|m| m.into_iter().filter(|(k, _)| k.starts_with("form_")).collect::<BTreeMap<_, _>>());
        last.as_ref().is_some_and(|m| form(m, id) == text || before.as_ref() != Some(m))
    });
    assert!(ok, "{text:?} typed into {id}: no effect seen; last {last:?}");
}

/// A window's text (`WM_GETTEXT`), its answer awaited at most two seconds: a launcher that stopped answering fails
/// the read instead of holding the test. The kit's `text_of` waits without a bound and is left as it is.
fn text_timed(h: HWND) -> String {
    use ft_launcher_win::windows::Win32::UI::WindowsAndMessaging::{SendMessageTimeoutW, SMTO_ABORTIFHUNG, WM_GETTEXT};
    let mut buf = [0u16; 1024];
    let mut n = 0usize;
    // SAFETY: the buffer outlives the call, which returns within its timeout.
    let answered = unsafe { SendMessageTimeoutW(h, WM_GETTEXT, WPARAM(buf.len()), LPARAM(buf.as_mut_ptr() as isize), SMTO_ABORTIFHUNG, 2_000, Some(&mut n)) };
    assert_ne!(answered.0, 0, "the window answered WM_GETTEXT within two seconds\n{}", desk_report());
    String::from_utf16_lossy(&buf[..n.min(buf.len())])
}

/// The text of the control of `prompt` that has the keyboard focus; `None` while the focus is not on one of them.
fn focused_in(prompt: HWND) -> Option<String> {
    use ft_launcher_win::windows::Win32::UI::WindowsAndMessaging::{GetGUIThreadInfo, GetWindowThreadProcessId, IsChild, GUITHREADINFO};
    let mut gui = GUITHREADINFO { cbSize: std::mem::size_of::<GUITHREADINFO>() as u32, ..Default::default() };
    // SAFETY: plain queries on a window of this test's launcher; `gui` outlives the call.
    let on = unsafe {
        let thread = GetWindowThreadProcessId(prompt, None);
        GetGUIThreadInfo(thread, &mut gui).is_ok() && IsChild(prompt, gui.hwndFocus).as_bool()
    };
    on.then(|| text_timed(gui.hwndFocus))
}

/// Sends `key` once `prompt` is in front with the focus on its control named `name`; never on an inferred target.
fn key_on(prompt: HWND, name: &str, key: VIRTUAL_KEY) {
    let mut last = None;
    let ok = wait_until(WAIT, || {
        last = focused_in(prompt);
        foreground() == prompt && last.as_deref() == Some(name)
    });
    assert!(ok, "「{name}」 focused in the prompt in front before the key; the focus was on {last:?}\n{}", desk_report());
    press(key);
}

/// Escape to the input window, once it is shown and in front.
fn escape_launcher(l: &Launcher) {
    assert!(wait_until(WAIT, || l.shown() && foreground() == l.hwnd), "the input window in front before Escape
{}", desk_report());
    press(VK_ESCAPE);
}

/// The confirm in front: Enter on its default, 取消.
fn enter_on_cancel(prompt: HWND) {
    key_on(prompt, "取消", VK_RETURN);
}

/// The confirm in front: Tab from 取消 to `ok`, then Enter on it.
fn confirm_with(prompt: HWND, ok: &str) {
    key_on(prompt, "取消", VK_TAB);
    key_on(prompt, ok, VK_RETURN);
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

/// The confirm titled `title` is open and in front. Each key to it then goes through `key_on`.
fn wait_dialog(l: &Launcher, title: &str) -> HWND {
    l.wait(&format!("the confirm 「{title}」 open"), |s| s.dialog.as_deref() == Some(title));
    let prompt = front_prompt(l);
    assert_eq!(text_timed(prompt), title, "the prompt in front is 「{title}」");
    prompt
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

/// `clipboard.json` decoded once it passes `pred`, inside a bounded wait.
fn clip_file(setup: &Setup, what: &str, pred: impl Fn(&Value) -> bool) -> Value {
    let mut last = None;
    let ok = wait_until(WAIT, || {
        let text = std::fs::read_to_string(setup.data.join(Group::Clipboard.file())).unwrap_or_default();
        last = decode(Group::Clipboard, &text).ok().filter(|v| matches!(v, Value::Clipboard(_)));
        last.as_ref().is_some_and(&pred)
    });
    assert!(ok, "{what}: clipboard.json was {last:?}");
    last.unwrap()
}

fn field(v: &Value, f: ClipField) -> u64 {
    match v {
        Value::Clipboard(c) => f.value(c),
        _ => 0,
    }
}

fn days(v: &Value) -> u64 {
    field(v, ClipField::RetentionDays)
}

fn max_items(v: &Value) -> u64 {
    field(v, ClipField::MaxItems)
}

fn record(v: &Value) -> bool {
    matches!(v, Value::Clipboard(c) if c.record)
}

/// `v` with 保留天数 `d`.
fn with_days(v: &Value, d: u32) -> Value {
    match v {
        Value::Clipboard(c) => Value::Clipboard(Limits { retention_days: d, ..Limits::of(c) }.on(*c)),
        other => other.clone(),
    }
}

/// `v` with 最大条数 `n`.
fn with_items(v: &Value, n: u32) -> Value {
    match v {
        Value::Clipboard(c) => Value::Clipboard(Limits { max_items: n, ..Limits::of(c) }.on(*c)),
        other => other.clone(),
    }
}

/// `clipboard.json` written from outside, whole (a rename over the file), with this value.
fn write_clip(setup: &Setup, v: &Value) {
    let tmp = setup.data.join("clipboard.json.outside");
    std::fs::write(&tmp, v.encode()).unwrap();
    std::fs::rename(&tmp, setup.data.join(Group::Clipboard.file())).unwrap();
}

/// The record in `clipboard-hold.json`, decoded; `None` while it is missing or not valid.
fn record_of(setup: &Setup) -> Option<cliphold::Record> {
    cliphold::decode(std::fs::read_to_string(setup.data.join(HOLD_FILE)).ok().as_deref())
}

/// Waits until the record says held (`told` is set) or not.
fn record_held(setup: &Setup, held: bool, what: &str) -> cliphold::Record {
    let mut last = None;
    let ok = wait_until(WAIT, || {
        last = record_of(setup);
        last.is_some_and(|r| r.told.is_some() == held)
    });
    assert!(ok, "{what}: {HOLD_FILE} was {last:?}");
    last.unwrap()
}

fn close_settings(l: &Launcher) {
    assert_eq!(l.command(WM_TEST_SETTINGS, CLOSE), 1);
    assert!(wait_until(WAIT, || windows_of_process(CLASS, l.pid()).into_iter().all(|h| !is_shown(h))), "the settings window closed");
}

fn items(l: &Launcher, setup: &Setup, n: u32, what: &str) {
    show_page(l, setup, "数据");
    query(l, setup, what, |m| form(m, ids::CLIPBOARD).starts_with(&format!("剪贴板历史：共 {n} 条")));
    show_page(l, setup, "剪贴板历史");
}

fn held_shown(l: &Launcher, setup: &Setup, held: bool, what: &str) {
    query(l, setup, what, |m| (form(m, ids::HELD) != "hidden") == held && (form(m, ids::TIDY) != "hidden") == held);
}

/// K-423 (REQ-429, SAFE-404): with ten items, 最大条数 3 first asks; Enter takes the default 取消 and nothing
/// changes; confirmed, the setting is saved and seven items go.
#[test]
fn k423_a_smaller_limit_asks_before_history_goes() {
    let _one = serial();
    let _desk = Desk::new();
    let setup = Setup::new("pr9-k423");
    std::fs::write(setup.data.join("test-clip-seed.txt"), "10").unwrap();
    let l = setup.start_test_build();
    let before = max_items(&clip_file(&setup, "the start", |_| true));
    let field = ids::CLIP_FIELD;
    open_page(&l, &setup, "剪贴板历史");
    // A normal start holds nothing: no line, and the field shows the stored value.
    query(&l, &setup, "no hold", |m| form(m, ids::HELD) == "hidden" && form(m, field) == before.to_string());
    record_held(&setup, false, "a normal start holds nothing");
    items(&l, &setup, 10, "ten items");

    typed(&l, &setup, field, TYPE_AND_COMMIT, "3");
    let prompt = wait_dialog(&l, "移除剪贴板历史");
    wait_log(&l, "the dry run counted seven", |t| t.contains("would remove 7 items"));
    enter_on_cancel(prompt);
    wait_closed(&l, "Enter");
    wait_log(&l, "Enter cancelled", |t| t.contains("confirm 「移除剪贴板历史」 cancelled"));
    let m = query(&l, &setup, "the value in effect back", |m| form(m, field) == before.to_string());
    assert_eq!(form(&m, field + 1), "", "no reason shows after a cancel");
    items(&l, &setup, 10, "cancelled: ten items");
    clip_file(&setup, "nothing was saved", |c| max_items(c) == before);

    typed(&l, &setup, field, TYPE_AND_COMMIT, "3");
    let prompt = wait_dialog(&l, "移除剪贴板历史");
    confirm_with(prompt, "移除");
    wait_closed(&l, "Tab, Enter");
    clip_file(&setup, "最大条数 3 saved", |c| max_items(c) == 3);
    query(&l, &setup, "the field shows 3", |m| form(m, field) == "3");
    items(&l, &setup, 3, "three items left");
    close_settings(&l);
}

/// K-424 (REQ-430): a template without {q} is refused with 03's reason and the list does not change.
#[test]
fn k424_a_template_without_q_is_refused() {
    let _one = serial();
    let _desk = Desk::new();
    let setup = Setup::new("pr9-k424");
    let l = setup.start_test_build();
    open_page(&l, &setup, "动作");
    let m = query(&l, &setup, "the engine list", |m| !form(m, ids::ENGINES).is_empty());
    let rows = form(&m, ids::ENGINES).to_string();
    typed(&l, &setup, ids::ENGINE_NAME, TYPE, "Example");
    typed(&l, &setup, ids::ENGINE_TEMPLATE, TYPE, "https://example.com/");
    click(&l, ids::ADD);
    let m = query(&l, &setup, "the reason", |m| form(m, ids::ENGINE_REASON) == "地址模板里要有一个 {q}，代表搜索的文字。");
    assert_eq!(form(&m, ids::ENGINES), rows, "the list is unchanged");
    // The same row with {q} is taken.
    typed(&l, &setup, ids::ENGINE_TEMPLATE, TYPE, "https://example.com/?q={q}");
    click(&l, ids::ADD);
    query(&l, &setup, "one more row", |m| form(m, ids::ENGINES) != rows && form(m, ids::ENGINE_REASON).is_empty());
    let mut file = String::new();
    assert!(wait_until(WAIT, || {
        file = std::fs::read_to_string(setup.data.join(Group::Actions.file())).unwrap_or_default();
        file.contains("example.com/?q={q}")
    }));
    // Read after the later save: the refused template was never written.
    assert!(!file.contains("\"https://example.com/\""), "the refused template is not saved: {file}");
    close_settings(&l);
}

/// The stored terminal choice, by its row name in 动作's list, and the custom command, from one decoded read of
/// `actions.json` (03's file spells the choice `"custom"`, `ft-actions-core/src/terminal.rs`); `None` while the file
/// is missing or does not decode.
fn stored_terminal(setup: &Setup) -> Option<(String, String)> {
    let text = std::fs::read_to_string(setup.data.join(Group::Actions.file())).ok()?;
    let Value::Actions(a) = decode(Group::Actions, &text).ok()? else { return None };
    let name = ft_prefs_core::actionfields::TERMINALS.iter().find(|(t, _)| *t == a.terminal.choice())?.1;
    Some((name.to_string(), a.terminal.custom_command().to_string()))
}

/// G1-3: 自定义命令 from the defaults: chosen, its field shows with 03's reason and nothing is saved; a refused command
/// leaves `actions.json` as it was; a command that passes saves the choice and the command together.
#[test]
fn custom_terminal_is_reached_from_the_defaults() {
    let _one = serial();
    let _desk = Desk::new();
    let setup = Setup::new("pr9-custom");
    let l = setup.start_test_build();
    open_page(&l, &setup, "动作");
    let m = query(&l, &setup, "the defaults", |m| form(m, ids::COMMAND) == "hidden");
    let custom = ft_prefs_core::actionfields::TERMINALS.iter().position(|(_, n)| *n == "自定义命令").expect("the 自定义命令 row");
    assert_ne!(form(&m, ids::TERMINAL).split('\t').next(), Some(custom.to_string().as_str()));
    let before = stored_terminal(&setup);
    assert_ne!(before.as_ref().map(|(n, _)| n.as_str()), Some("自定义命令"), "not stored as 自定义命令 at the start");
    post(&l, ids::TERMINAL, 2 | (custom << 8));
    let m = query(&l, &setup, "a pending 自定义命令 with its field", |m| form(m, ids::COMMAND) != "hidden" && !form(m, ids::COMMAND_REASON).is_empty());
    assert!(form(&m, ids::TERMINAL).starts_with(&format!("{custom}\t")), "the choice shows: {}", form(&m, ids::TERMINAL));
    assert_eq!(stored_terminal(&setup), before, "choosing saves nothing");
    typed(&l, &setup, ids::COMMAND, TYPE_AND_COMMIT, "bad");
    query(&l, &setup, "refused, still pending", |m| form(m, ids::COMMAND) != "hidden" && !form(m, ids::COMMAND_REASON).is_empty());
    assert_eq!(stored_terminal(&setup), before, "the refused command left actions.json as it was");
    let command = r#""C:\T\t.exe" -d {path}"#;
    typed(&l, &setup, ids::COMMAND, TYPE_AND_COMMIT, command);
    query(&l, &setup, "taken", |m| form(m, ids::COMMAND_REASON).is_empty() && form(m, ids::TERMINAL).starts_with(&format!("{custom}\t")));
    let want = Some(("自定义命令".to_string(), command.to_string()));
    let mut last = None;
    assert!(
        wait_until(WAIT, || {
            last = stored_terminal(&setup);
            last == want
        }),
        "the choice and the command saved together: {last:?}"
    );
    close_settings(&l);
}

/// Review 5: with 自定义命令 chosen and a changed command typed but not committed, a different 带入时限 selected is
/// saved: the pending command is committed first and the selection is not lost to that commit's redraw.
#[test]
fn a_bring_in_choice_with_a_command_typed_is_saved() {
    let _one = serial();
    let _desk = Desk::new();
    let setup = Setup::new("pr9-bring-in");
    let l = setup.start_test_build();
    open_page(&l, &setup, "动作");
    query(&l, &setup, "the defaults", |m| form(m, ids::COMMAND) == "hidden");
    let custom = ft_prefs_core::actionfields::TERMINALS.iter().position(|(_, n)| *n == "自定义命令").expect("the 自定义命令 row");
    post(&l, ids::TERMINAL, 2 | (custom << 8));
    query(&l, &setup, "a pending 自定义命令 with its field", |m| form(m, ids::COMMAND) != "hidden");
    let first = r#""C:\T\t.exe" -d {path}"#;
    typed(&l, &setup, ids::COMMAND, TYPE_AND_COMMIT, first);
    let stored = |setup: &Setup| {
        let text = std::fs::read_to_string(setup.data.join(Group::Actions.file())).ok()?;
        let Value::Actions(a) = decode(Group::Actions, &text).ok()? else { return None };
        let row = ft_prefs_core::actionfields::BRING_IN.iter().position(|(b, _)| *b == a.bring_in)?;
        Some((row, a.terminal.choice() == ft_prefs_core::actionfields::TERMINALS[custom].0, a.terminal.custom_command().to_string()))
    };
    let mut last = None;
    assert!(wait_until(WAIT, || {
        last = stored(&setup);
        last.as_ref().is_some_and(|(_, c, cmd)| *c && cmd == first)
    }), "自定义命令 saved: {last:?}");
    let was = last.as_ref().map(|(r, _, _)| *r).unwrap();
    let want = (was + 1) % ft_prefs_core::actionfields::BRING_IN.len();
    let second = r#""C:\T\t.exe" -d {path} -x"#;
    typed(&l, &setup, ids::COMMAND, TYPE, second);
    post(&l, ids::BRING_IN, 2 | (want << 8));
    assert!(wait_until(WAIT, || {
        last = stored(&setup);
        last == Some((want, true, second.to_string()))
    }), "the typed command and the 带入时限 asked for ({want}) both saved: {last:?}");
    query(&l, &setup, "the list shows it", |m| form(m, ids::BRING_IN).starts_with(&format!("{want}\t")));
    close_settings(&l);
}

/// G1-4: the selected engine removed, the selection and its draft are both cleared, so 保存修改 cannot write the
/// removed row's draft over the row that took its place.
#[test]
fn removing_the_selected_engine_clears_its_draft() {
    let _one = serial();
    let _desk = Desk::new();
    let setup = Setup::new("pr9-draft");
    let l = setup.start_test_build();
    open_page(&l, &setup, "动作");
    let m = query(&l, &setup, "the engine list", |m| form(m, ids::ENGINES).starts_with("-1\t"));
    let count: usize = form(&m, ids::ENGINES).split('\t').nth(1).and_then(|n| n.parse().ok()).expect("a row count");
    post(&l, ids::ENGINES, 2);
    let m = query(&l, &setup, "row 0 and its draft", |m| form(m, ids::ENGINES).starts_with("0\t") && !form(m, ids::ENGINE_NAME).is_empty());
    let removed = form(&m, ids::ENGINE_NAME).to_string();
    click(&l, ids::REMOVE);
    query(&l, &setup, "the row gone, selection and draft cleared", |m| {
        form(m, ids::ENGINES) == format!("-1\t{}", count - 1) && form(m, ids::ENGINE_NAME).is_empty() && form(m, ids::ENGINE_TEMPLATE).is_empty()
    });
    click(&l, ids::SAVE);
    let m = query(&l, &setup, "nothing to save", |m| form(m, ids::ENGINE_REASON) == "请先在列表里选一个搜索引擎。");
    assert_eq!(form(&m, ids::ENGINES), format!("-1\t{}", count - 1));
    let mut file = String::new();
    assert!(wait_until(WAIT, || {
        file = std::fs::read_to_string(setup.data.join(Group::Actions.file())).unwrap_or_default();
        !file.is_empty() && !file.contains(&removed)
    }), "the removal saved and {removed} written nowhere: {file}");
    close_settings(&l);
}

/// Each engine's name, from one decoded read of `actions.json`; `None` while it is missing or does not decode.
fn stored_engines(setup: &Setup) -> Option<Vec<String>> {
    let text = std::fs::read_to_string(setup.data.join(Group::Actions.file())).ok()?;
    let Value::Actions(a) = decode(Group::Actions, &text).ok()? else { return None };
    Some(a.engines.iter().map(|e| e.name().to_string()).collect())
}

/// The stored engines' names and switches, in order.
fn stored_engine_rows(setup: &Setup) -> Option<Vec<(String, bool)>> {
    let text = std::fs::read_to_string(setup.data.join(Group::Actions.file())).ok()?;
    let Value::Actions(a) = decode(Group::Actions, &text).ok()? else { return None };
    Some(a.engines.iter().map(|e| (e.name().to_string(), e.enabled)).collect())
}

fn engine_rows_saved(setup: &Setup, what: &str, pred: impl Fn(&[(String, bool)]) -> bool) -> Vec<(String, bool)> {
    let mut last = None;
    assert!(
        wait_until(WAIT, || {
            last = stored_engine_rows(setup);
            last.as_deref().is_some_and(&pred)
        }),
        "{what}: actions.json engines {last:?}"
    );
    last.unwrap_or_default()
}

fn engines_saved(setup: &Setup, what: &str, pred: impl Fn(&[String]) -> bool) -> Vec<String> {
    let mut last = None;
    assert!(
        wait_until(WAIT, || {
            last = stored_engines(setup);
            last.as_deref().is_some_and(&pred)
        }),
        "{what}: actions.json engines {last:?}"
    );
    last.unwrap()
}

/// Selects engine row `r` and waits for its draft in the fields.
fn select_engine(l: &Launcher, setup: &Setup, r: usize) -> BTreeMap<String, String> {
    post(l, ids::ENGINES, 2 | (r << 8));
    query(l, setup, &format!("row {r} and its draft"), |m| form(m, ids::ENGINES).starts_with(&format!("{r}\t")) && !form(m, ids::ENGINE_NAME).is_empty())
}

/// G1-4 and R3 with two engines of one name and template (B): what was typed on a row is saved onto that row or onto
/// none, so (1) the second of the two (switched off), selected and edited, is the one 保存修改 replaces; (2) with both
/// equal again (switched on), the first, edited without saving and removed, leaves no draft behind, and 保存修改 then
/// replaces nothing, so the equal row that remains keeps its name.
#[test]
fn identical_engines_keep_the_selected_row() {
    let _one = serial();
    let _desk = Desk::new();
    let setup = Setup::new("pr9-twins");
    let l = setup.start_test_build();
    open_page(&l, &setup, "动作");
    let m = query(&l, &setup, "the engine list", |m| form(m, ids::ENGINES).starts_with("-1\t"));
    let n: usize = form(&m, ids::ENGINES).split('\t').nth(1).and_then(|c| c.parse().ok()).expect("a row count");
    // A twin of row 0 at the end, then switched off.
    let m = select_engine(&l, &setup, 0);
    let name = form(&m, ids::ENGINE_NAME).to_string();
    click(&l, ids::ADD);
    query(&l, &setup, "the twin added and selected", |m| form(m, ids::ENGINES) == format!("{n}\t{}", n + 1));
    // The first row's switch from a bounded read of the file the Add wrote, before the Toggle.
    let added = engine_rows_saved(&setup, "the twin added", |e| e.len() == n + 1 && e[n] == (name.clone(), true));
    let first_on = added[0].1;
    click(&l, ids::TOGGLE);
    engine_rows_saved(&setup, "the twin saved, switched off", |e| e.len() == n + 1 && e[0] == (name.clone(), first_on) && e[n] == (name.clone(), false));

    // (1) The second twin selected, renamed, saved: that row changes, the first keeps its name.
    select_engine(&l, &setup, n);
    typed(&l, &setup, ids::ENGINE_NAME, TYPE, "副本");
    click(&l, ids::SAVE);
    let e = engines_saved(&setup, "the second twin renamed", |e| e.len() == n + 1 && e[n] == "副本");
    assert_eq!(e[0], name, "the first twin is untouched");
    let m = query(&l, &setup, "the renamed row still selected", |m| form(m, ids::ENGINES).starts_with(&format!("{n}\t")));
    assert_eq!(form(&m, ids::ENGINE_REASON), "", "no reason shows");

    // Twins again: the same name, then switched as the first row is.
    typed(&l, &setup, ids::ENGINE_NAME, TYPE, &name);
    click(&l, ids::SAVE);
    engines_saved(&setup, "the name back", |e| e.len() == n + 1 && e[n] == name);
    if first_on {
        click(&l, ids::TOGGLE);
    }
    engine_rows_saved(&setup, "twins again", |e| e.len() == n + 1 && e[n] == e[0]);
    query(&l, &setup, "the twin still selected", |m| form(m, ids::ENGINES).starts_with(&format!("{n}\t")));

    // (2) The first twin selected, edited without saving, removed: no draft is left for the twin that remains.
    select_engine(&l, &setup, 0);
    typed(&l, &setup, ids::ENGINE_NAME, TYPE, "改过");
    click(&l, ids::REMOVE);
    query(&l, &setup, "removed: nothing selected, the fields cleared", |m| {
        form(m, ids::ENGINES) == format!("-1\t{n}") && form(m, ids::ENGINE_NAME).is_empty() && form(m, ids::ENGINE_TEMPLATE).is_empty()
    });
    click(&l, ids::SAVE);
    query(&l, &setup, "nothing to save", |m| form(m, ids::ENGINE_REASON) == "请先在列表里选一个搜索引擎。");
    let e = engines_saved(&setup, "the removal saved", |e| e.len() == n);
    assert_eq!(e[n - 1], name, "the remaining twin keeps its name: {e:?}");
    assert!(!e.iter().any(|x| x == "改过"), "the removed row's draft was written nowhere: {e:?}");
    close_settings(&l);
}

/// R3 on the page, the reviewer's second case: row 0 typed on, 下移, 保存修改. The move shows the list again at once;
/// the draft follows its row once, so the save lands on the moved row and the row now above keeps its name.
#[test]
fn a_draft_moved_down_then_saved_lands_on_its_own_row() {
    let _one = serial();
    let _desk = Desk::new();
    let setup = Setup::new("pr9-move-save");
    let l = setup.start_test_build();
    open_page(&l, &setup, "动作");
    let m = select_engine(&l, &setup, 0);
    let a = form(&m, ids::ENGINE_NAME).to_string();
    typed(&l, &setup, ids::ENGINE_NAME, TYPE, "移后");
    click(&l, ids::DOWN);
    let moved = engines_saved(&setup, "moved down", |e| e.len() > 1 && e[1] == a);
    let b = moved[0].clone();
    query(&l, &setup, "the moved row selected", |m| form(m, ids::ENGINES).starts_with("1\t"));
    click(&l, ids::SAVE);
    let e = engines_saved(&setup, "saved onto the moved row", |e| e.len() == moved.len() && e[1] == "移后");
    assert_eq!(e[0], b, "the row above keeps its name: {e:?}");
    close_settings(&l);
}

/// The empty-text crash class (PR 7's guard, 52f2a27): every search engine removed, then the empty list given the
/// keyboard focus. An empty owner-drawn list is painted with no row and no text when it takes the focus; the launcher
/// still answers afterwards, and its settings window is still there.
#[test]
fn an_empty_engine_list_with_the_focus_paints_and_the_launcher_answers() {
    use ft_launcher_win::windows::Win32::UI::WindowsAndMessaging::{GetDlgCtrlID, GetGUIThreadInfo, GetWindowThreadProcessId, IsChild, GUITHREADINFO};
    let _one = serial();
    let _desk = Desk::new();
    let setup = Setup::new("pr9-no-engines");
    let mut l = setup.start_test_build();
    let settings = open_page(&l, &setup, "动作");
    let m = query(&l, &setup, "the engine list", |m| form(m, ids::ENGINES).starts_with("-1\t"));
    let n: usize = form(&m, ids::ENGINES).split('\t').nth(1).and_then(|c| c.parse().ok()).expect("a row count");
    for left in (0..n).rev() {
        select_engine(&l, &setup, 0);
        click(&l, ids::REMOVE);
        engines_saved(&setup, "one engine fewer", |e| e.len() == left);
    }
    query(&l, &setup, "the list empty", |m| form(m, ids::ENGINES) == "-1\t0");
    post(&l, ids::ENGINES, FOCUS);
    // The focus on the empty list: its focus paint has happened by the time the thread reports it.
    let focused = || {
        let mut gui = GUITHREADINFO { cbSize: std::mem::size_of::<GUITHREADINFO>() as u32, ..Default::default() };
        // SAFETY: plain queries on this test's launcher's windows; `gui` outlives the call.
        unsafe {
            let thread = GetWindowThreadProcessId(settings, None);
            GetGUIThreadInfo(thread, &mut gui).is_ok() && IsChild(settings, gui.hwndFocus).as_bool() && GetDlgCtrlID(gui.hwndFocus) == i32::from(ids::ENGINES)
        }
    };
    assert!(wait_until(WAIT, focused), "the empty list has the focus\n{}", desk_report());
    query(&l, &setup, "the launcher answers with the list empty", |m| form(m, ids::ENGINES) == "-1\t0");
    assert!(!text_timed(settings).is_empty(), "the settings window answers");
    assert!(l.alive(), "the launcher still runs");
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
/// empties 最近区 and 学习记录 only: user items, aliases, pins and the clipboard history stay. Running 设置 itself
/// adds a recent and what `shezhi` learned, so the page opens on two of each.
#[test]
fn k428_clearing_usage_history_keeps_everything_else() {
    let _one = serial();
    let _desk = Desk::new();
    let setup = Setup::new("pr9-k428");
    setup.write_user_data(&seeded_user(&setup));
    std::fs::write(setup.data.join("test-clip-seed.txt"), "2").unwrap();
    let l = setup.start_test_build();
    open_page(&l, &setup, "数据");
    let m = query(&l, &setup, "the readouts", |m| form(m, ids::USAGE).starts_with("使用历史：最近区 2 项，学习记录 2 条") && form(m, ids::CLIPBOARD).starts_with("剪贴板历史：共 2 条"));
    let settings = form(&m, ids::SETTINGS_DATA).to_string();
    assert!(settings.starts_with("设置与指令数据：自添条目 1 项，别名 1 个，固定 1 项"), "{settings}");
    assert_eq!(form(&m, ids::DIR), setup.data.display().to_string());

    click(&l, ids::CLEAR_USAGE);
    let prompt = wait_dialog(&l, "清空使用历史");
    enter_on_cancel(prompt);
    wait_closed(&l, "Enter");
    let m = query(&l, &setup, "still there", |m| form(m, ids::USAGE).starts_with("使用历史：最近区 2 项，学习记录 2 条"));
    assert_eq!(form(&m, ids::DATA_LINE), "");

    click(&l, ids::CLEAR_USAGE);
    let prompt = wait_dialog(&l, "清空使用历史");
    confirm_with(prompt, "清空");
    wait_closed(&l, "Tab, Enter");
    let m = query(&l, &setup, "usage history empty", |m| form(m, ids::USAGE).starts_with("使用历史：最近区 0 项，学习记录 0 条"));
    assert_eq!(form(&m, ids::DATA_LINE), "已清空使用历史。");
    assert!(form(&m, ids::SETTINGS_DATA).starts_with("设置与指令数据：自添条目 1 项，别名 1 个，固定 1 项"), "{m:?}");
    assert!(form(&m, ids::CLIPBOARD).starts_with("剪贴板历史：共 2 条"), "the clipboard history stays: {m:?}");
    close_settings(&l);
    // The pin shows in the empty launcher.
    l.summon();
    l.clear();
    let s = l.wait_shown("the pin stays", |s| s.actions.iter().any(|a| a.section == "Pinned"));
    assert!(!s.actions.iter().any(|a| a.section == "Recent"), "no recent: {:?}", s.actions);
    escape_launcher(&l);
}

/// K-426's diagnostics half (REQ-436, SAFE-406): 复制诊断信息 hands over numbers only: nothing from user data or the
/// clipboard history, which holds the secret, and no path.
#[test]
fn k426_diagnostics_hold_no_user_data() {
    let _one = serial();
    let _desk = Desk::new();
    let setup = Setup::new("pr9-k426");
    setup.write_user_data(&seeded_user(&setup));
    std::fs::write(setup.data.join("test-clip-seed.txt"), format!("1,0,{SECRET}")).unwrap();
    let l = setup.start_test_build();
    open_page(&l, &setup, "数据");
    query(&l, &setup, "the secret in the clipboard history", |m| form(m, ids::CLIPBOARD).starts_with("剪贴板历史：共 1 条"));
    show_page(&l, &setup, "关于");
    click(&l, ids::COPY_DIAGNOSTICS);
    query(&l, &setup, "copied", |m| form(m, ids::ABOUT_LINE) == "已复制诊断信息。");
    let mut copy = String::new();
    assert!(wait_until(WAIT, || {
        let handed = std::fs::read_to_string(setup.data.join("desk-handed.txt")).unwrap_or_default();
        copy = handed.lines().find_map(|l| l.strip_prefix("copy\t")).map(unescape).unwrap_or_default();
        !copy.is_empty()
    }));
    assert!(copy.starts_with("FinalTools 诊断信息\n"), "{copy}");
    assert!(copy.contains("操作系统：Windows "), "{copy}");
    assert!(copy.contains("别名：1\n") && copy.contains("固定：1\n"), "{copy}");
    assert!(!copy.contains(SECRET), "{copy}");
    assert!(!copy.contains(&setup.data.display().to_string()), "{copy}");
    assert!(!copy.contains(":\\"), "no Windows path: {copy}");
    // 打开日志文件夹 hands the data folder over and opens nothing.
    click(&l, ids::OPEN_LOG);
    assert!(wait_until(WAIT, || std::fs::read_to_string(setup.data.join("desk-handed.txt")).unwrap_or_default().contains("open\t")));
    let m = query(&l, &setup, "the version", |m| form(m, ids::VERSION).starts_with("版本 "));
    assert_eq!(form(&m, ids::VERSION + 1), "许可证：MIT OR Apache-2.0");
    close_settings(&l);
}

/// REQ-437: with 详细日志 off the trace writes nothing; switched on, the next summon's trace line is written.
#[test]
fn verbose_log_off_writes_no_trace_line() {
    let _one = serial();
    let _desk = Desk::new();
    let setup = Setup::new("pr9-verbose");
    // The trace follows the switch, as in a normal build.
    std::fs::write(setup.data.join("test-verbose-rule.txt"), "").unwrap();
    let l = setup.start_test_build();
    l.summon();
    escape_launcher(&l);
    assert!(wait_until(WAIT, || !l.shown()), "hidden");
    open_page(&l, &setup, "数据");
    query(&l, &setup, "off", |m| form(m, ids::VERBOSE) == "off");
    click(&l, ids::VERBOSE);
    query(&l, &setup, "on", |m| form(m, ids::VERBOSE) == "on");
    // The switch's own line is written after the summons above: what precedes it holds no trace line.
    let text = wait_log(&l, "the switch's line", |t| t.contains("log: 详细日志 on"));
    let before = &text[..text.find("log: 详细日志 on").unwrap()];
    assert!(!before.contains("hotkey: "), "no trace line with 详细日志 off:\n{before}");
    let mut prefs = None;
    assert!(wait_until(WAIT, || {
        let text = std::fs::read_to_string(setup.data.join(Group::Preferences.file())).unwrap_or_default();
        prefs = match decode(Group::Preferences, &text) {
            Ok(Value::Preferences(p)) => Some(p),
            _ => None,
        };
        prefs.as_ref().is_some_and(|p| p.verbose_log)
    }), "详细日志 saved: {prefs:?}");
    close_settings(&l);
    l.summon();
    wait_log(&l, "a trace line once on", |t| t.contains("hotkey: "));
    escape_launcher(&l);
}

/// SAFE-404 for 恢复默认列表 and 清空日志: Enter takes 取消.
#[test]
fn the_other_confirms_default_to_cancel() {
    let _one = serial();
    let _desk = Desk::new();
    let setup = Setup::new("pr9-confirms");
    let l = setup.start_test_build();
    open_page(&l, &setup, "动作");
    typed(&l, &setup, ids::ENGINE_NAME, TYPE, "Example");
    typed(&l, &setup, ids::ENGINE_TEMPLATE, TYPE, "https://example.com/?q={q}");
    click(&l, ids::ADD);
    let m = query(&l, &setup, "four rows", |m| form(m, ids::ENGINES).ends_with("\t4"));
    let rows = form(&m, ids::ENGINES).to_string();
    click(&l, ids::DEFAULTS);
    let prompt = wait_dialog(&l, "恢复默认搜索引擎");
    enter_on_cancel(prompt);
    wait_closed(&l, "Enter on 恢复默认搜索引擎");
    query(&l, &setup, "still four", |m| form(m, ids::ENGINES) == rows);

    show_page(&l, &setup, "数据");
    click(&l, ids::CLEAR_LOG);
    let prompt = wait_dialog(&l, "清空日志");
    enter_on_cancel(prompt);
    wait_closed(&l, "Enter on 清空日志");
    // The cancel's own line lands after the start's: both there, so nothing was cleared.
    let text = wait_log(&l, "cancelled", |t| t.contains("confirm 「清空日志」 cancelled"));
    assert!(text.contains("confirm 「恢复默认搜索引擎」 cancelled"), "the log was kept:\n{text}");
    click(&l, ids::CLEAR_LOG);
    let prompt = wait_dialog(&l, "清空日志");
    confirm_with(prompt, "清空");
    wait_closed(&l, "Tab, Enter on 清空日志");
    query(&l, &setup, "cleared", |m| form(m, ids::DATA_LINE) == "已清空日志。");
    let text = wait_log(&l, "the clear's own line", |t| t.contains("settings: the log was cleared"));
    assert!(!text.contains("confirm 「清空日志」 cancelled"), "the earlier lines went:\n{text}");
    close_settings(&l);
}

/// The children of `dialog` of window class `class`, in z order, each with its text (`WM_GETTEXT`) and its rectangle
/// in the dialog's client coordinates.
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
        out.push((text_timed(next), r));
        after = next;
    }
}

/// 02's clear dialog after PR 9 gave it a shared body: the same title, texts, check box, size (400 by 156 DIP) and
/// places as on main; only D1's default changed (Enter on the check box cancels). Its dark style is
/// `appearance_captures_are_saved`'s capture, unchanged. The test cannot set a fractional scale; the check box's 48
/// DIP is scaled on its own, as on main, at any scale.
#[test]
fn the_clear_dialog_keeps_its_layout() {
    use ft_launcher_win::windows::Win32::Foundation::RECT;
    use ft_launcher_win::windows::Win32::UI::HiDpi::GetDpiForWindow;
    use ft_launcher_win::windows::Win32::UI::WindowsAndMessaging::GetWindowRect;
    let _one = serial();
    let _desk = Desk::new();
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
    assert_eq!(text_timed(prompt), "清空剪贴板历史");
    let labels = children(prompt, "Static");
    assert_eq!(labels.len(), 1, "{labels:?}");
    assert_eq!(labels[0].0, "清空全部历史项？置顶的条目默认保留。");
    let near = |a: RECT, b: (i32, i32, i32, i32)| (a.left - b.0).abs() <= 1 && (a.top - b.1).abs() <= 1 && (a.right - a.left - b.2).abs() <= 1 && (a.bottom - a.top - b.3).abs() <= 1;
    assert!(near(labels[0].1, (px(12), px(12), px(400) - px(24), px(28))), "the label's place: {:?}", labels[0].1);
    let buttons = children(prompt, "Button");
    let names: Vec<&str> = buttons.iter().map(|(t, _)| t.as_str()).collect();
    assert_eq!(names, ["同时移除置顶项", "清空", "取消"], "the controls in tab order");
    assert!(near(buttons[0].1, (px(12), px(48), px(400) - px(24), px(28))), "the check box's place: {:?}", buttons[0].1);
    assert!(near(buttons[1].1, (px(400) - px(196), px(156) - px(52), px(88), px(32))), "清空's place: {:?}", buttons[1].1);
    assert!(near(buttons[2].1, (px(400) - px(100), px(156) - px(52), px(88), px(32))), "取消's place: {:?}", buttons[2].1);
    // D1: Enter on the focused check box cancels, and the history stays.
    key_on(prompt, "同时移除置顶项", VK_RETURN);
    l.wait("the dialog closed", |s| s.dialog.is_none());
    assert!(l.shown(), "the history stays");
    assert!(wait_until(WAIT, || foreground() == l.hwnd && l.state().mode == "history"), "the history in front before Escape
{}", desk_report());
    press(VK_ESCAPE);
    l.wait_hidden("the history hid");
    // The 数据 page opens the same dialog; Space ticks 同时移除置顶项, Tab reaches 清空.
    open_page(&l, &setup, "数据");
    query(&l, &setup, "two items", |m| form(m, ids::CLIPBOARD).starts_with("剪贴板历史：共 2 条"));
    click(&l, ids::CLEAR_CLIPBOARD);
    let prompt = wait_dialog(&l, "清空剪贴板历史");
    let names: Vec<String> = children(prompt, "Button").into_iter().map(|(t, _)| t).collect();
    assert_eq!(names, ["同时移除置顶项", "清空", "取消"]);
    key_on(prompt, "同时移除置顶项", VK_SPACE);
    key_on(prompt, "同时移除置顶项", VK_TAB);
    key_on(prompt, "清空", VK_RETURN);
    wait_closed(&l, "Space, Tab, Enter");
    let m = query(&l, &setup, "cleared", |m| form(m, ids::CLIPBOARD).starts_with("剪贴板历史：共 0 条"));
    assert_eq!(form(&m, ids::DATA_LINE), "已移除 2 条剪贴板历史。");
    close_settings(&l);
}

/// Starts a launcher whose clipboard.json cannot be used, with five items 400 days old (past 02's default of 90
/// days to keep, inside the hold's 3650). The reset brings 02's default history hotkey, Alt+Shift+V, so the test
/// holds it first, as K-429 does, and the launcher registers nothing on the desktop for it.
fn start_reset(setup: &Setup) -> (Launcher, HeldChord) {
    let held = hold_default_chord();
    setup.write_settings();
    std::fs::write(setup.data.join("clipboard.json"), "这不是设置 {").unwrap();
    std::fs::write(setup.data.join("test-clip-seed.txt"), "5,400").unwrap();
    let l = setup.start_as_written();
    assert_eq!(l.state().build.as_deref(), Some("desktop-tests"), "not a desktop-tests build: no input is sent");
    (l, held)
}

/// 02's default history hotkey, Alt+Shift+V, held by the test: a reset or a missing clipboard.json brings it.
fn hold_default_chord() -> HeldChord {
    use ft_launcher_win::windows::Win32::UI::Input::KeyboardAndMouse::{HOT_KEY_MODIFIERS, MOD_ALT, MOD_SHIFT};
    hold_chord(HOT_KEY_MODIFIERS(MOD_ALT.0 | MOD_SHIFT.0), 0x56)
}

/// The same data folder again, as the test left it.
fn restart(l: Launcher, setup: &Setup) -> Launcher {
    l.quit();
    let l = setup.start_as_written();
    assert_eq!(l.state().build.as_deref(), Some("desktop-tests"), "not a desktop-tests build: no input is sent");
    l
}

/// Starts a launcher on 保留天数 1000 with five items 400 days old: nothing is held and nothing goes.
fn start_kept(setup: &Setup) -> Launcher {
    setup.write_settings();
    let c = clip_file(setup, "the written settings", |_| true);
    write_clip(setup, &with_days(&c, 1000));
    std::fs::write(setup.data.join("test-clip-seed.txt"), "5,400").unwrap();
    let l = setup.start_as_written();
    assert_eq!(l.state().build.as_deref(), Some("desktop-tests"), "not a desktop-tests build: no input is sent");
    l
}

/// The hold after a reset: nothing goes at the start; 按当前设置整理历史 cancelled changes nothing and keeps the hold;
/// a 记录 edit is saved and keeps the hold; the trim confirmed removes what the defaults remove, ends the hold and
/// and the record says nothing is held.
#[test]
fn a_reset_holds_history_until_the_trim_is_confirmed() {
    let _one = serial();
    let _desk = Desk::new();
    let setup = Setup::new("pr9-hold");
    let (l, _held) = start_reset(&setup);
    wait_log(&l, "the reset notice", |t| t.contains("notice: ") && t.contains("设置无法读取"));
    wait_log(&l, "the hold notice", |t| t.contains("notice: ") && t.contains("暂未生效"));
    record_held(&setup, true, "the reset is held");
    open_page(&l, &setup, "数据");
    items(&l, &setup, 5, "five items kept at the start");
    let m = query(&l, &setup, "the hold line", |m| form(m, ids::HELD) != "hidden" && !form(m, ids::HELD).is_empty());
    assert_eq!(form(&m, ids::CLIP_FIELD), "2000", "the page shows the defaults");

    click(&l, ids::TIDY);
    let prompt = wait_dialog(&l, "移除剪贴板历史");
    wait_log(&l, "the dry run counted five", |t| t.contains("would remove 5 items"));
    enter_on_cancel(prompt);
    wait_closed(&l, "Enter");
    items(&l, &setup, 5, "cancelled: five items");
    held_shown(&l, &setup, true, "cancelled: the hold stays");

    click(&l, ids::RECORD);
    query(&l, &setup, "记录 off", |m| form(m, ids::RECORD) == "off" && form(m, ids::HELD) != "hidden");
    clip_file(&setup, "记录 saved", |c| !record(c));
    items(&l, &setup, 5, "a 记录 edit keeps the hold: five items");
    click(&l, ids::RECORD);
    query(&l, &setup, "记录 on", |m| form(m, ids::RECORD) == "on");

    click(&l, ids::TIDY);
    let prompt = wait_dialog(&l, "移除剪贴板历史");
    confirm_with(prompt, "移除");
    wait_closed(&l, "Tab, Enter");
    held_shown(&l, &setup, false, "the hold ended");
    record_held(&setup, false, "the hold file goes when the trim is confirmed");
    items(&l, &setup, 0, "the trim removed the five");
    clip_file(&setup, "the limits are the defaults", |c| max_items(c) == 2000 && days(c) == 90);
    close_settings(&l);
}

/// The hold after a reset ends when the person sets one of the held limits: a value that removes nothing is saved
/// with no confirm, and the history stays; a later value that would remove asks, and 取消 leaves it as it was.
#[test]
fn setting_a_held_limit_ends_the_hold() {
    let _one = serial();
    let _desk = Desk::new();
    let setup = Setup::new("pr9-hold-edit");
    let (l, _held) = start_reset(&setup);
    wait_log(&l, "the reset notice", |t| t.contains("notice: ") && t.contains("设置无法读取"));
    open_page(&l, &setup, "数据");
    items(&l, &setup, 5, "five items kept at the start");
    typed(&l, &setup, RETENTION, TYPE_AND_COMMIT, "3650");
    query(&l, &setup, "saved, the hold ended", |m| form(m, RETENTION) == "3650" && form(m, ids::HELD) == "hidden");
    clip_file(&setup, "3650 saved", |c| days(c) == 3650);
    record_held(&setup, false, "nothing left to hold");
    items(&l, &setup, 5, "nothing removed");
    typed(&l, &setup, RETENTION, TYPE_AND_COMMIT, "90");
    let prompt = wait_dialog(&l, "移除剪贴板历史");
    wait_log(&l, "the dry run counted five", |t| t.contains("would remove 5 items"));
    enter_on_cancel(prompt);
    wait_closed(&l, "Enter");
    query(&l, &setup, "the value in effect back", |m| form(m, RETENTION) == "3650" && form(m, ids::HELD) == "hidden");
    items(&l, &setup, 5, "cancelled: five items");
    close_settings(&l);
}

/// H2 across restarts: a cancelled trim, then a quit and a start, still holds and removes nothing; a 记录 save while
/// held, then a quit and a start, still holds too.
#[test]
fn a_hold_survives_a_cancel_a_record_save_and_restarts() {
    let _one = serial();
    let _desk = Desk::new();
    let setup = Setup::new("pr9-hold-restart");
    let (l, held) = start_reset(&setup);
    open_page(&l, &setup, "剪贴板历史");
    // The engine attached: the count for 整理 can be had.
    items(&l, &setup, 5, "five items before the first click");
    held_shown(&l, &setup, true, "held at the start");
    click(&l, ids::TIDY);
    let prompt = wait_dialog(&l, "移除剪贴板历史");
    enter_on_cancel(prompt);
    wait_closed(&l, "Enter");
    close_settings(&l);

    let l = restart(l, &setup);
    record_held(&setup, true, "still held after the restart");
    open_page(&l, &setup, "数据");
    items(&l, &setup, 5, "the restart removed nothing");
    held_shown(&l, &setup, true, "the hold shows after the restart");
    click(&l, ids::RECORD);
    clip_file(&setup, "记录 saved while held", |c| !record(c));
    close_settings(&l);

    let l = restart(l, &setup);
    record_held(&setup, true, "still held after a 记录 save and a restart");
    open_page(&l, &setup, "数据");
    items(&l, &setup, 5, "nothing removed after the 记录 save and the restart");
    held_shown(&l, &setup, true, "the hold shows");
    close_settings(&l);
    drop(held);
}

/// H2 for outside edits: 保留天数 3650 from outside removes nothing and applies; 90 from outside would remove the
/// five, so it is held and told, nothing goes, and the file keeps 90. Back to 1000 from outside, nothing would go:
/// the hold ends and the record says so. 90 again, then the trim confirmed: the five go and the hold ends.
#[test]
fn an_outside_edit_to_3650_then_to_90_is_held_and_asked() {
    let _one = serial();
    let _desk = Desk::new();
    let setup = Setup::new("pr9-outside");
    let l = start_kept(&setup);
    let base = clip_file(&setup, "the start", |c| days(c) == 1000);
    open_page(&l, &setup, "数据");
    items(&l, &setup, 5, "five items at the start");

    write_clip(&setup, &with_days(&base, 3650));
    query(&l, &setup, "3650 in effect", |m| form(m, RETENTION) == "3650" && form(m, ids::HELD) == "hidden");
    let r = record_held(&setup, false, "a raise holds nothing");
    assert_eq!(r.applied.retention_days, 3650, "the raise is recorded");

    write_clip(&setup, &with_days(&base, 90));
    held_shown(&l, &setup, true, "90 from outside is held");
    query(&l, &setup, "the page shows the stored 90", |m| form(m, RETENTION) == "90");
    l.wait_notice("the person is told", "暂未生效");
    record_held(&setup, true, "the hold is kept");
    items(&l, &setup, 5, "nothing removed");
    clip_file(&setup, "the file keeps its value", |c| days(c) == 90);

    write_clip(&setup, &with_days(&base, 1000));
    held_shown(&l, &setup, false, "back to 1000: nothing would go");
    record_held(&setup, false, "the hold file goes when the limits go back");
    items(&l, &setup, 5, "still five");

    write_clip(&setup, &with_days(&base, 90));
    held_shown(&l, &setup, true, "90 again is held");
    click(&l, ids::TIDY);
    let prompt = wait_dialog(&l, "移除剪贴板历史");
    wait_log(&l, "the question names five", |t| t.matches("would remove 5 items").count() >= 1);
    confirm_with(prompt, "移除");
    wait_closed(&l, "Tab, Enter");
    held_shown(&l, &setup, false, "the trim ended the hold");
    record_held(&setup, false, "the hold file goes when the trim is confirmed");
    items(&l, &setup, 0, "the five went once confirmed");
    close_settings(&l);
}

/// H4: an outside edit that arrives while the question is open wins; the confirmed edit made on the older values is
/// declined and nothing goes.
#[test]
fn an_edit_arriving_while_the_question_is_open_is_declined() {
    let _one = serial();
    let _desk = Desk::new();
    let setup = Setup::new("pr9-during");
    let l = start_kept(&setup);
    let base = clip_file(&setup, "the start", |c| days(c) == 1000);
    open_page(&l, &setup, "数据");
    items(&l, &setup, 5, "five items at the start");
    typed(&l, &setup, RETENTION, TYPE_AND_COMMIT, "90");
    let prompt = wait_dialog(&l, "移除剪贴板历史");
    write_clip(&setup, &with_days(&base, 3650));
    // The watcher took the file in while the question is open: the page, behind it, shows the outside value.
    query(&l, &setup, "the outside edit taken in under the question", |m| form(m, RETENTION) == "3650");
    assert_eq!(l.state().dialog.as_deref(), Some("移除剪贴板历史"), "the question is still open");
    confirm_with(prompt, "移除");
    wait_closed(&l, "Tab, Enter");
    query(&l, &setup, "declined: the outside value shows", |m| form(m, RETENTION) == "3650" && form(m, RETENTION + 1) == "设置已被文件更改，请重试。");
    clip_file(&setup, "the outside value stands", |c| days(c) == 3650);
    items(&l, &setup, 5, "nothing removed");
    close_settings(&l);
}

/// The hold ends when its count falls to zero: the history cleared from 数据, the record says nothing is held.
#[test]
fn the_hold_ends_when_nothing_is_left_to_remove() {
    let _one = serial();
    let _desk = Desk::new();
    let setup = Setup::new("pr9-hold-zero");
    let (l, _held) = start_reset(&setup);
    record_held(&setup, true, "held at the start");
    open_page(&l, &setup, "数据");
    query(&l, &setup, "five items", |m| form(m, ids::CLIPBOARD).starts_with("剪贴板历史：共 5 条"));
    click(&l, ids::CLEAR_CLIPBOARD);
    let prompt = wait_dialog(&l, "清空剪贴板历史");
    key_on(prompt, "同时移除置顶项", VK_TAB);
    key_on(prompt, "清空", VK_RETURN);
    wait_closed(&l, "Tab, Enter");
    query(&l, &setup, "cleared", |m| form(m, ids::CLIPBOARD).starts_with("剪贴板历史：共 0 条"));
    record_held(&setup, false, "the hold file goes when the pending count falls to zero");
    show_page(&l, &setup, "剪贴板历史");
    held_shown(&l, &setup, false, "no hold shows");
    close_settings(&l);
}

/// H3: with no engine, lowering a limit is refused and nothing is saved; raising one is saved.
#[test]
fn with_no_engine_a_lowering_is_refused() {
    let _one = serial();
    let _desk = Desk::new();
    let mut setup = Setup::new("pr9-no-engine");
    setup.engine_fail = true;
    let l = setup.start_test_build();
    let before = max_items(&clip_file(&setup, "the start", |_| true));
    open_page(&l, &setup, "剪贴板历史");
    typed(&l, &setup, ids::CLIP_FIELD, TYPE_AND_COMMIT, "3");
    query(&l, &setup, "refused", |m| form(m, ids::CLIP_FIELD + 1) == "剪贴板历史没有在运行，无法得知会移除多少条，这项更改没有进行。" && form(m, ids::CLIP_FIELD) == before.to_string());
    clip_file(&setup, "nothing saved", |c| max_items(c) == before);
    typed(&l, &setup, ids::CLIP_FIELD, TYPE_AND_COMMIT, "3000");
    query(&l, &setup, "a raise is taken", |m| form(m, ids::CLIP_FIELD) == "3000" && form(m, ids::CLIP_FIELD + 1).is_empty());
    clip_file(&setup, "3000 saved", |c| max_items(c) == 3000);
    close_settings(&l);
}

/// A record that cannot be used never lowers anything: the start runs the range maxima and the five items 400 days
/// old stay under the stored 90 days, held.
#[test]
fn a_damaged_hold_file_never_lowers_the_limits() {
    let _one = serial();
    let _desk = Desk::new();
    let setup = Setup::new("pr9-hold-damaged");
    setup.write_settings();
    std::fs::write(setup.data.join(HOLD_FILE), "{damaged").unwrap();
    std::fs::write(setup.data.join("test-clip-seed.txt"), "5,400").unwrap();
    let l = setup.start_as_written();
    assert_eq!(l.state().build.as_deref(), Some("desktop-tests"), "not a desktop-tests build: no input is sent");
    open_page(&l, &setup, "数据");
    items(&l, &setup, 5, "five items kept");
    held_shown(&l, &setup, true, "held");
    clip_file(&setup, "the stored 90 days", |c| days(c) == 90);
    close_settings(&l);
}

/// The record as the attachment's reconcile writes it on a start with nothing held: applied at `days` days.
fn recorded_days(setup: &Setup, days: u32, what: &str) {
    let mut last = None;
    let ok = wait_until(WAIT, || {
        last = record_of(setup);
        last.is_some_and(|r| r.told.is_none() && r.applied.retention_days == days)
    });
    assert!(ok, "{what}: {HOLD_FILE} was {last:?}");
}

/// A (first scenario): five items 400 days old under 1000 days; quit; `clipboard.json` set to 90 by hand; start.
/// The engine starts on the recorded 1000, nothing goes, the hold shows and the person is told.
#[test]
fn an_offline_lowering_is_held_at_the_next_start() {
    let _one = serial();
    let _desk = Desk::new();
    let setup = Setup::new("pr9-offline");
    let l = start_kept(&setup);
    let base = clip_file(&setup, "the start", |c| days(c) == 1000);
    recorded_days(&setup, 1000, "the engine's limits recorded");
    l.quit();
    write_clip(&setup, &with_days(&base, 90));
    let l = setup.start_as_written();
    assert_eq!(l.state().build.as_deref(), Some("desktop-tests"), "not a desktop-tests build: no input is sent");
    record_held(&setup, true, "held at the start");
    wait_log(&l, "the person is told", |t| t.contains("notice: ") && t.contains("暂未生效"));
    open_page(&l, &setup, "数据");
    items(&l, &setup, 5, "the start removed nothing");
    held_shown(&l, &setup, true, "the hold shows");
    close_settings(&l);
}

/// A (second scenario): a lowering to 90 on the page, cancelled; quit; the record deleted and 90 written by hand;
/// start. An unknown record starts on the range maxima: nothing goes and the hold shows.
#[test]
fn the_record_deleted_after_a_cancel_holds_at_the_next_start() {
    let _one = serial();
    let _desk = Desk::new();
    let setup = Setup::new("pr9-record-gone");
    let l = start_kept(&setup);
    let base = clip_file(&setup, "the start", |c| days(c) == 1000);
    open_page(&l, &setup, "数据");
    items(&l, &setup, 5, "five items at the start");
    typed(&l, &setup, RETENTION, TYPE_AND_COMMIT, "90");
    let prompt = wait_dialog(&l, "移除剪贴板历史");
    enter_on_cancel(prompt);
    wait_closed(&l, "Enter");
    clip_file(&setup, "nothing saved", |c| days(c) == 1000);
    close_settings(&l);
    l.quit();
    std::fs::remove_file(setup.data.join(HOLD_FILE)).expect("the record was there");
    write_clip(&setup, &with_days(&base, 90));
    let l = setup.start_as_written();
    assert_eq!(l.state().build.as_deref(), Some("desktop-tests"), "not a desktop-tests build: no input is sent");
    let r = record_held(&setup, true, "held at the start");
    assert_eq!(r.applied, Limits::MAX, "the range maxima");
    open_page(&l, &setup, "数据");
    items(&l, &setup, 5, "the start removed nothing");
    held_shown(&l, &setup, true, "the hold shows");
    close_settings(&l);
}

/// D (second scenario): 90 from outside is held under 1000; quit; 1000 written back by hand; start. The attachment's
/// reconcile ends the hold with no page opened.
#[test]
fn an_offline_raise_back_ends_the_hold_at_the_start() {
    let _one = serial();
    let _desk = Desk::new();
    let setup = Setup::new("pr9-raise-back");
    let l = start_kept(&setup);
    let base = clip_file(&setup, "the start", |c| days(c) == 1000);
    recorded_days(&setup, 1000, "the engine's limits recorded");
    write_clip(&setup, &with_days(&base, 90));
    record_held(&setup, true, "90 from outside is held");
    l.quit();
    write_clip(&setup, &with_days(&base, 1000));
    let l = setup.start_as_written();
    assert_eq!(l.state().build.as_deref(), Some("desktop-tests"), "not a desktop-tests build: no input is sent");
    record_held(&setup, false, "no hold after the start, with no page opened");
    open_page(&l, &setup, "数据");
    items(&l, &setup, 5, "nothing removed");
    held_shown(&l, &setup, false, "no hold shows");
    close_settings(&l);
}

/// An outside lowering while the engine is not running, then a start with it: the record still holds what the engine
/// last ran on, so nothing goes and the hold shows.
#[test]
fn an_outside_lowering_with_no_engine_is_held_at_the_next_start() {
    let _one = serial();
    let _desk = Desk::new();
    let mut setup = Setup::new("pr9-no-engine-restart");
    let l = start_kept(&setup);
    let base = clip_file(&setup, "the start", |c| days(c) == 1000);
    recorded_days(&setup, 1000, "the engine's limits recorded");
    l.quit();
    setup.engine_fail = true;
    let l = setup.start_as_written();
    write_clip(&setup, &with_days(&base, 90));
    open_page(&l, &setup, "剪贴板历史");
    query(&l, &setup, "90 taken in, held from the record", |m| form(m, RETENTION) == "90" && form(m, ids::HELD) != "hidden");
    close_settings(&l);
    l.quit();
    setup.engine_fail = false;
    let l = setup.start_as_written();
    assert_eq!(l.state().build.as_deref(), Some("desktop-tests"), "not a desktop-tests build: no input is sent");
    record_held(&setup, true, "held at the start");
    open_page(&l, &setup, "数据");
    items(&l, &setup, 5, "the start removed nothing");
    close_settings(&l);
}

/// 04's PR 10, review finding 12: the 数据 page's three backup buttons reach the flows through the page's own
/// handler. 导出备份 writes the file the test names (`backup-path.txt`, beside the data folder); each confirm opens with
/// 取消 the default, and Enter there changes nothing; the confirming button imports or restores; a file that is not a
/// backup is refused before any confirm opens.
#[test]
fn the_backup_buttons_confirm_and_refuse_through_the_page() {
    let _one = serial();
    let _desk = Desk::new();
    let setup = Setup::new("pr10-buttons");
    let path = setup.root.0.join("backup.json");
    std::fs::write(setup.data.join("backup-path.txt"), path.to_string_lossy().as_bytes()).unwrap();
    let l = setup.start_test_build();
    open_page(&l, &setup, "数据");

    click(&l, ids::EXPORT);
    query(&l, &setup, "exported", |m| form(m, ids::DATA_LINE).starts_with("已导出备份："));
    assert!(path.is_file(), "the backup was written");

    click(&l, ids::IMPORT);
    let prompt = wait_dialog(&l, "导入备份");
    enter_on_cancel(prompt);
    wait_closed(&l, "Enter on 导入备份");
    query(&l, &setup, "the import cancelled", |m| form(m, ids::DATA_LINE).is_empty());
    click(&l, ids::IMPORT);
    let prompt = wait_dialog(&l, "导入备份");
    confirm_with(prompt, "导入");
    wait_closed(&l, "Tab, Enter on 导入备份");
    query(&l, &setup, "imported", |m| form(m, ids::DATA_LINE).starts_with("已导入备份。"));

    std::fs::write(&path, "not a backup").unwrap();
    click(&l, ids::IMPORT);
    query(&l, &setup, "refused", |m| {
        let line = form(m, ids::DATA_LINE);
        !line.is_empty() && !line.starts_with("已导入备份")
    });
    wait_closed(&l, "a refused file opens no confirm");

    click(&l, ids::RESTORE);
    let prompt = wait_dialog(&l, "恢复默认设置");
    enter_on_cancel(prompt);
    wait_closed(&l, "Enter on 恢复默认设置");
    query(&l, &setup, "the restore cancelled", |m| form(m, ids::DATA_LINE).is_empty());
    click(&l, ids::RESTORE);
    let prompt = wait_dialog(&l, "恢复默认设置");
    confirm_with(prompt, "恢复默认");
    wait_closed(&l, "Tab, Enter on 恢复默认设置");
    query(&l, &setup, "restored", |m| form(m, ids::DATA_LINE).starts_with("已恢复默认设置。"));
    close_settings(&l);
}

/// PR 10's fix round 3, L4: while the import's confirm is open, an import and a restore posted to the 数据 page start
/// nothing: no other dialog, the page's line as it was. The open flow then ends as answered and closes its own
/// record.
#[test]
fn a_second_backup_flow_does_not_start_while_one_is_open() {
    let _one = serial();
    let _desk = Desk::new();
    let setup = Setup::new("pr10-one-flow");
    let path = setup.root.0.join("backup.json");
    std::fs::write(setup.data.join("backup-path.txt"), path.to_string_lossy().as_bytes()).unwrap();
    let l = setup.start_test_build();
    open_page(&l, &setup, "数据");
    click(&l, ids::EXPORT);
    let m = query(&l, &setup, "exported", |m| form(m, ids::DATA_LINE).starts_with("已导出备份："));
    let line = form(&m, ids::DATA_LINE).to_string();

    click(&l, ids::IMPORT);
    let prompt = wait_dialog(&l, "导入备份");
    click(&l, ids::IMPORT);
    click(&l, ids::RESTORE);
    wait_log(&l, "both clicks refused while the flow is open", |t| t.matches("another backup flow is open").count() >= 2);
    assert_eq!(front_prompt(&l), prompt, "the first confirm is the only one");
    let m = query(&l, &setup, "the line as it was", |_| true);
    assert_eq!(form(&m, ids::DATA_LINE), line);
    confirm_with(prompt, "导入");
    wait_closed(&l, "Tab, Enter on 导入备份");
    query(&l, &setup, "imported", |m| form(m, ids::DATA_LINE).starts_with("已导入备份。"));
    assert!(!setup.data.join("import.pending").exists(), "the flow closed its own record");
    close_settings(&l);
}

/// PR 10's fix round 4, L4 (G2 C), at the flow's level: the first import's run has written its record and stopped in
/// the limits step's question (asked again there, since the limits were changed from outside, 2000 to 3000, while the
/// confirm was open). An invalid import and a valid one posted then start nothing: no other dialog, the page's line
/// as it was, the first record still there. Answered, the first flow applies its 4 items on the new settings and
/// closes its own record.
#[test]
fn no_backup_flow_starts_while_one_is_in_its_limits_question() {
    let _one = serial();
    let _desk = Desk::new();
    let setup = Setup::new("pr10-one-flow-step");
    std::fs::write(setup.data.join("test-clip-seed.txt"), "10").unwrap();
    let path = setup.root.0.join("backup.json");
    let set_path = |p: &std::path::Path| std::fs::write(setup.data.join("backup-path.txt"), p.to_string_lossy().as_bytes()).unwrap();
    set_path(&path);
    let l = setup.start_test_build();
    let base = clip_file(&setup, "the start", |c| max_items(c) == 2000);
    open_page(&l, &setup, "数据");
    click(&l, ids::EXPORT);
    let m = query(&l, &setup, "exported", |m| form(m, ids::DATA_LINE).starts_with("已导出备份："));
    let line = form(&m, ids::DATA_LINE).to_string();
    // The backup keeps 4 items: 6 of the 10 go.
    let mut b = ft_prefs_core::backup::decode(&std::fs::read(&path).unwrap()).unwrap();
    b.clipboard.max_items = 4;
    std::fs::write(&path, ft_prefs_core::backup::encode(&b)).unwrap();

    click(&l, ids::IMPORT);
    let first = wait_dialog(&l, "导入备份");
    write_clip(&setup, &with_items(&base, 3000));
    l.wait("3000 taken while the confirm is open", |s| {
        s.settings.get("clipboard").and_then(|t| decode(Group::Clipboard, t).ok()).is_some_and(|v| max_items(&v) == 3000)
    });
    confirm_with(first, ft_prefs_core::backup::text::IMPORT_YES);
    wait_log(&l, "the limits step asks again", |t| t.contains("settings replace: the clipboard limits would remove 6 items; asked"));
    let second = wait_dialog(&l, "导入备份");
    assert!(setup.data.join("import.pending").exists(), "the first run's record is written");

    let bad = setup.root.0.join("bad.json");
    std::fs::write(&bad, "{").unwrap();
    set_path(&bad);
    click(&l, ids::IMPORT);
    wait_log(&l, "the invalid import does not start", |t| t.matches("another backup flow is open").count() >= 1);
    set_path(&path);
    click(&l, ids::IMPORT);
    let log = wait_log(&l, "the valid import does not start", |t| t.matches("another backup flow is open").count() >= 2);
    assert!(!log.contains("backup: import refused"), "the invalid file was never read");
    assert_eq!(front_prompt(&l), second, "the limits question is the only prompt");
    let m = query(&l, &setup, "the line as it was", |_| true);
    assert_eq!(form(&m, ids::DATA_LINE), line);
    assert!(setup.data.join("import.pending").exists(), "the first run's record is still there");

    confirm_with(second, ft_prefs_core::backup::text::IMPORT_YES);
    wait_closed(&l, "Tab, Enter on the limits question");
    query(&l, &setup, "imported", |m| form(m, ids::DATA_LINE).starts_with("已导入备份。"));
    clip_file(&setup, "4 items on the settings taken meanwhile", |c| max_items(c) == 4);
    assert!(!setup.data.join("import.pending").exists(), "the flow closed its own record");
    close_settings(&l);
}
