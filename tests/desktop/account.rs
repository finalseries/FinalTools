//! Signing in with the person's account through the real launcher, against a server of the test's own on 127.0.0.1 that
//! stands in for the site (`account-test.txt` in the data folder points the test build at it; a normal build never
//! reads that file, and a test build without it reaches nothing). No browser opens: the address is in the log.

use std::io::{Read as _, Write as _};
use std::time::Duration;

use ft_launcher_win::windows::Win32::Foundation::{HWND, RECT};
use ft_launcher_win::windows::Win32::UI::HiDpi::GetDpiForWindow;
use ft_launcher_win::windows::Win32::UI::WindowsAndMessaging::GetClientRect;

use super::update::{click, close_settings, on_page, open_page, query, says, Answer, Server};
use crate::kit::*;

const TEST_FILE: &str = "account-test.txt";
/// `centre::account`'s buttons.
const SIGN_IN: u32 = 170;
const SIGN_OUT: u32 = 173;

const TOKEN: &str = "yat_0123456789abcdef";

fn to_account(l: &Launcher, setup: &Setup, centre: HWND) {
    // Still growing as it comes up.
    std::thread::sleep(Duration::from_millis(600));
    let mut r = RECT::default();
    // SAFETY: plain queries of the launcher's own window into a local.
    let scale = unsafe {
        GetClientRect(centre, &mut r).expect("the client area");
        GetDpiForWindow(centre) as f32 / 96.0
    };
    click_client(centre, (60.0 * scale) as i32, r.bottom - (28.0 * scale) as i32, false);
    on_page(l, setup, "账号");
}

/// The page the launcher would open, which this test build writes to its log.
fn page_opened(l: &Launcher) -> String {
    let opened = || l.log_text().lines().rev().find_map(|line| line.split_once("would open ").map(|(_, a)| a.trim().to_string()));
    assert!(wait_until(WAIT, || opened().is_some()), "{}", l.log_text());
    opened().unwrap()
}

fn value(address: &str, name: &str) -> String {
    address.split(['?', '&']).find_map(|p| p.strip_prefix(name)?.strip_prefix('=')).unwrap_or_default().to_string()
}

fn heading(m: &std::collections::BTreeMap<String, String>, text: &str) -> bool {
    m.iter().any(|(k, v)| k.starts_with("heading_") && v == text)
}

#[test]
fn a01_the_person_signs_in_with_the_browser_stays_so_and_signs_out() {
    let _one = serial();
    let _desk = Desk::new();
    let setup = Setup::new("account");
    let path = |p: &str| format!("/api/app-login/{p}");
    let (token, me, out) = (path("token"), path("me"), path("sign-out"));
    let server = Server::start(vec![(&token, Answer::ok(format!(r#"{{"token":"{TOKEN}","account":{{"name":"夜羽","avatar":null}}}}"#)))]);
    let site = server.releases().trim_end_matches("/releases").to_string();
    std::fs::write(setup.data.join(TEST_FILE), format!("url\t{site}")).unwrap();

    let l = setup.start_test_build();
    let centre = open_page(&l, &setup, "输入窗");
    to_account(&l, &setup, centre);
    query(&l, &setup, "signed out", |m| heading(m, "未登录"));
    assert_eq!(server.paths(), Vec::<String>::new(), "nothing is asked before the person signs in");
    click(&l, SIGN_IN);
    query(&l, &setup, "waiting for the browser", |m| heading(m, "请在浏览器里继续"));
    let page = page_opened(&l);
    assert!(page.starts_with(&format!("{site}/app-login?app=finaltools&")), "{page}");
    // As the browser comes back once the person allowed it.
    let mut browser = std::net::TcpStream::connect(format!("127.0.0.1:{}", value(&page, "port"))).expect("the launcher waits there");
    browser.write_all(format!("GET /?code=yac_0123456789abcdef&state={} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n", value(&page, "state")).as_bytes()).unwrap();
    // Its head is all there is to it; a launcher that says nothing fails the test and does not hold the desktop.
    browser.set_read_timeout(Some(WAIT)).unwrap();
    let (mut said, mut some) = (Vec::new(), [0; 1024]);
    while !said.windows(4).any(|w| w == b"\r\n\r\n") {
        let n = browser.read(&mut some).expect("the launcher answers the browser");
        assert_ne!(n, 0, "the whole head: {}", String::from_utf8_lossy(&said));
        said.extend_from_slice(&some[..n]);
    }
    let answer = String::from_utf8_lossy(&said);
    assert!(answer.contains(&format!("Location: {site}/app-login?done=ok\r\n")), "{answer}");
    query(&l, &setup, "signed in", |m| heading(m, "夜羽"));
    close_settings(&l);
    let log = l.log_text();
    assert!(!log.contains(TOKEN) && !log.contains("yac_"), "no credential in the log");
    l.quit();

    // The next run: still in, the name as the site has it now.
    server.set(vec![(&me, Answer::ok(r#"{"name":"新名","avatar":null}"#)), (&out, Answer::ok("{}"))]);
    let l = setup.start_test_build();
    let centre = open_page(&l, &setup, "输入窗");
    to_account(&l, &setup, centre);
    query(&l, &setup, "the new name", |m| heading(m, "新名"));
    click(&l, SIGN_OUT);
    query(&l, &setup, "signed out again", |m| heading(m, "未登录"));
    assert!(wait_until(WAIT, || server.paths().contains(&out)), "the site is told: {:?}", server.paths());
    assert!(!setup.data.join("account.bin").exists(), "nothing of it is left");
    close_settings(&l);
    l.quit();
}

/// Against the site itself, run on this computer: `FT_ACCOUNT_SITE` is its loopback address and `FT_ACCOUNT_PAGE` a file the
/// page's address goes to, for whoever opens it and allows the sign-in there within a minute.
#[test]
#[ignore = "needs the site running on this computer and someone to allow the sign-in there"]
fn a02_the_site_itself_signs_the_person_in() {
    let _one = serial();
    let _desk = Desk::new();
    let setup = Setup::new("account-site");
    let site = std::env::var("FT_ACCOUNT_SITE").expect("FT_ACCOUNT_SITE");
    std::fs::write(setup.data.join(TEST_FILE), format!("url\t{site}")).unwrap();
    let l = setup.start_test_build();
    let centre = open_page(&l, &setup, "输入窗");
    to_account(&l, &setup, centre);
    click(&l, SIGN_IN);
    std::fs::write(std::env::var("FT_ACCOUNT_PAGE").expect("FT_ACCOUNT_PAGE"), page_opened(&l)).unwrap();
    assert!(wait_until(Duration::from_secs(60), || setup.data.join("account.bin").exists()), "allowed\n{}", l.log_text());
    let m = query(&l, &setup, "signed in", |m| says(m, "已用 yohaneowo.com 账号登录。这个版本只读取你的名称和头像；设置、剪贴板记录和插件都留在这台电脑。"));
    println!("signed in: {m:?}");
    std::thread::sleep(Duration::from_secs(2));
    click(&l, SIGN_OUT);
    query(&l, &setup, "signed out", |m| heading(m, "未登录"));
    // The launcher asks for 15 s at most, and says in its log how it ended.
    assert!(wait_until(Duration::from_secs(20), || l.log_text().contains("told of the sign-out")), "{}", l.log_text());
    assert!(l.log_text().contains("the site was told of the sign-out"), "{}", l.log_text());
    close_settings(&l);
    l.quit();
}
