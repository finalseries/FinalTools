//! 崩溃记录 through the real launcher (04-preferences' K-470 to K-475): a test build fails where it is told to
//! (`WM_TEST_CRASH`), the next start says so once in the input window's bar, and the 关于 page reports it. No browser opens:
//! a test build keeps the address in its state. The session's end and Task Manager's (K-474) are for a person.

use std::collections::BTreeMap;
use std::time::Duration;

use ft_launcher_win::app::{WM_TEST_CRASH, WM_TEST_SHOT};
use ft_launcher_win::centre::more::ids;
use ft_launcher_win::windows::Win32::Foundation::{LPARAM, RECT, WPARAM};
use ft_launcher_win::windows::Win32::UI::HiDpi::GetDpiForWindow;
use ft_launcher_win::windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use ft_launcher_win::windows::Win32::UI::WindowsAndMessaging::{GetClientRect, PostMessageW};

use super::update::{click, close_settings, on_page, query, says, show_page};
use crate::kit::*;

const CAUGHT: usize = 1;
const FAULT: usize = 2;

/// `none`, `waits` or `drawn`, and how many records there are.
fn line(setup: &Setup, wanted: &str) -> bool {
    std::fs::read_to_string(setup.state_file()).is_ok_and(|t| t.contains(&format!("\ncrash\t{wanted}\n")))
}

/// The launcher ends where it is told to.
fn fails(mut l: Launcher) {
    // SAFETY: posting a number to this test's own launcher.
    unsafe { PostMessageW(Some(l.hwnd), WM_TEST_CRASH, WPARAM(FAULT), LPARAM(0)) }.expect("the post");
    assert!(wait_until(WAIT, || !l.alive()), "it ended");
}

/// The input window shows and says `wanted`; Esc puts it away.
fn summons(l: &Launcher, setup: &Setup, wanted: &str) {
    l.summon();
    assert!(wait_until(WAIT, || line(setup, wanted)), "{wanted}: {:?}", std::fs::read_to_string(setup.state_file()));
}

fn away(l: &Launcher) {
    tap(VK_ESCAPE);
    assert!(wait_until(WAIT, || !l.shown()), "Esc puts it away");
}

/// The report the page shows: the only text that begins as one.
fn report(m: &BTreeMap<String, String>) -> Option<String> {
    m.iter().find(|(k, v)| k.starts_with("text_") && v.starts_with("版本：")).map(|(_, v)| v.clone())
}

#[test]
fn a_quit_is_told_once_and_reported_by_the_person_alone() {
    let _one = serial();
    let _desk = Desk::new();
    let setup = Setup::new("crash-told");
    fails(setup.start_test_build());
    let l = setup.start();
    std::thread::sleep(Duration::from_secs(2));
    assert!(!l.shown() && !l.notice_shown(), "nothing comes up by itself");
    summons(&l, &setup, "drawn\t1");
    // K-470: it is in nobody's way.
    l.search("shezhi");
    // The first Esc takes the text.
    tap(VK_ESCAPE);
    l.wait("no text", |s| s.text.is_empty());
    away(&l);
    summons(&l, &setup, "none\t1");
    away(&l);
    fails(l);

    // The same place again: one record, told again, and this time the line is pressed.
    let l = setup.start();
    summons(&l, &setup, "drawn\t1");
    let input = l.input_window().expect("the input window");
    let mut r = RECT::default();
    // SAFETY: plain queries of the launcher's own window.
    let to = |v: f32| (v * unsafe { GetDpiForWindow(input) } as f32 / 96.0) as i32;
    unsafe { GetClientRect(input, &mut r) }.expect("the client area");
    click_client(input, to(110.0), r.bottom - to(22.0), false);
    on_page(&l, &setup, "关于");
    let m = query(&l, &setup, "the record is open", |m| report(m).is_some());
    let shown = report(&m).unwrap();
    assert!(shown.contains("次数：2") && shown.contains("系统异常 0xC0000005") && shown.contains("finaltools.exe 0x"), "{shown}");
    assert!(m.values().any(|v| v.contains("提交后任何人都能看到")), "before anything is handed over");
    // K-471: what is copied and handed over is what is shown.
    click(&l, ids::CRASHES + ids::COPY_REPORT);
    query(&l, &setup, "copied", |m| m.values().any(|v| v.ends_with("已复制报告。")));
    let copied = std::fs::read_to_string(setup.data.join("desk-handed.txt")).unwrap();
    assert_eq!(copied, format!("copy\t{}\n", shown.replace('\\', "\\\\").replace('\n', "\\n")));
    click(&l, ids::CRASHES + ids::REPORT);
    let s = l.wait("the browser's part", |s| !s.opened.is_empty());
    assert_eq!(s.opened, [ft_launcher_win::app::crash_report::address(&shown)]);
    assert!(!l.log_text().contains("issues/new?"), "the log does not hold the report");
    // Deleted, there is none, and nothing to tell of.
    click(&l, ids::CRASHES + ids::DELETE);
    query(&l, &setup, "the page says there is none", |m| says(m, "没有崩溃记录"));
    close_settings(&l);
    l.quit_clean();
}

#[test]
fn switched_off_nothing_is_told_and_clearing_the_log_takes_the_records() {
    let _one = serial();
    let _desk = Desk::new();
    let setup = Setup::new("crash-quiet");
    std::fs::write(setup.data.join("preferences.json"), r#"{"v":1,"data":{"crash_notice":false}}"#).unwrap();
    fails(setup.start_test_build());
    let l = setup.start();
    summons(&l, &setup, "none\t1");
    super::update::open_page_from(&l, &setup, "关于");
    query(&l, &setup, "the record", |m| m.values().any(|v| v.starts_with("主程序意外退出，")));
    show_page(&l, &setup, "数据");
    query(&l, &setup, "counted", |m| m.values().any(|v| v.contains("崩溃记录 1 份")));
    click(&l, ids::CLEAR_LOG);
    let ask = {
        l.wait("the question", |s| s.dialog.is_some());
        foreground()
    };
    assert_eq!(pid_of(ask), l.pid());
    press(ft_launcher_win::windows::Win32::UI::Input::KeyboardAndMouse::VK_TAB);
    press(ft_launcher_win::windows::Win32::UI::Input::KeyboardAndMouse::VK_RETURN);
    query(&l, &setup, "cleared", |m| m.values().any(|v| v.contains("崩溃记录 0 份")));
    show_page(&l, &setup, "关于");
    query(&l, &setup, "the page says there is none", |m| says(m, "没有崩溃记录"));
    close_settings(&l);
    l.quit_clean();
}

/// K-474's first part and K-475: a clean end is none, what the launcher goes on after and the screenshot program's end are
/// records without a line.
#[test]
fn what_it_goes_on_after_and_the_screenshot_programs_end_are_only_recorded() {
    let _one = serial();
    let _desk = Desk::new();
    let setup = Setup::new("crash-goes-on");
    std::fs::write(setup.data.join("screenshot-enabled"), b"1").unwrap();
    let l = setup.start_test_build();
    for _ in 0..3 {
        l.command(WM_TEST_CRASH, CAUGHT);
    }
    // The next start of the screenshot program ends at once.
    let sent = |l: &Launcher, wp: usize, lp: isize| {
        // SAFETY: posting numbers to this test's own launcher.
        unsafe { PostMessageW(Some(l.hwnd), WM_TEST_SHOT, WPARAM(wp), LPARAM(lp)) }.expect("the post");
    };
    sent(&l, 7, 1);
    sent(&l, 1, 0);
    assert!(wait_until(WAIT, || l.command(WM_TEST_SHOT, 14) > 0), "the screenshot program ended");
    // A note settles after two seconds.
    std::thread::sleep(Duration::from_secs(3));
    summons(&l, &setup, "none\t2");
    super::update::open_page_from(&l, &setup, "关于");
    let m = query(&l, &setup, "both records", |m| m.values().any(|v| v.starts_with("截图意外退出，")) && m.values().any(|v| v.starts_with("主程序出错后继续运行，")));
    assert!(m.values().any(|v| v.contains("共 3 次")), "{m:?}");
    let kept = std::fs::read_to_string(setup.data.join("crashes").join("records.json")).unwrap();
    assert!(!kept.contains("secret"), "{kept}");
    close_settings(&l);
    // It ends right after another one it caught: still no unexpected end.
    l.command(WM_TEST_CRASH, CAUGHT);
    l.quit_clean();
    let l = setup.start();
    summons(&l, &setup, "none\t2");
    away(&l);
    l.quit_clean();
}
