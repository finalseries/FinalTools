use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Instant;

use super::*;
use crate::centre::plugins::tests::{app_entry, entry, installed_now, now};
use crate::centre::plugins::{GettingNow, LastStep, PluginsHooks};
use crate::composio::tests::{gmail, with_site};

const BEGUN: (u16, &str) = (200, r#"{"id":"cli_1","code":"AB12","code_challenge_method":"S256"}"#);
const LINKED: (u16, &str) = (200, r#"{"status":"linked","api_key":"ak_0123456789abcdef"}"#);
const PROJECT: (u16, &str) = (200, r#"{"project":{"name":"mine"}}"#);
const CONNECTED: (u16, &str) = (200, r#"{"items":[{"id":"ca_1","status":"ACTIVE"}]}"#);

thread_local! {
    static NOW: RefCell<Option<PluginsNow>> = const { RefCell::new(None) };
    static ASKED: RefCell<Vec<PluginsAct>> = const { RefCell::new(Vec::new()) };
}

fn set(f: impl FnOnce(&mut PluginsNow)) {
    NOW.with(|n| f(n.borrow_mut().as_mut().unwrap()));
}

/// The store as a test has it: an install is under way until the test ends it.
fn act(a: PluginsAct) -> PluginsNow {
    ASKED.with(|asked| asked.borrow_mut().push(a.clone()));
    if let PluginsAct::Install { id, .. } = a {
        set(|n| n.getting = vec![GettingNow { id, line: "下载".into(), waits: false, part: None }]);
    }
    if let PluginsAct::Enable(_, on) = last_asked() {
        set(|n| n.installed.iter_mut().for_each(|p| p.enabled = Some(on)));
        plugins_changed();
    }
    plugins::current().unwrap()
}

fn last_asked() -> PluginsAct {
    ASKED.with(|a| a.borrow().last().cloned().unwrap())
}

/// On a thread of its own, one at a time ([`NEWS`] is the process's): the store lists `echo` and `mail`, an app.
fn alone(apps: Apps, test: impl FnOnce() + Send + 'static) {
    static ONE: Mutex<()> = Mutex::new(());
    // Turns no other test has: what a thread that one left behind tells late is not taken for this one's.
    static TURNS: AtomicU32 = AtomicU32::new(0);
    let _one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
    NEWS.lock().unwrap_or_else(PoisonError::into_inner).clear();
    std::thread::spawn(move || {
        let index = IndexNow::Ready { entries: vec![entry("echo", "1.0.0"), app_entry("mail", "1.0.0", &["GMAIL_FETCH_EMAILS"])].into(), front: Default::default(), age_secs: 1, refresh_failed: None };
        NOW.with(|n| *n.borrow_mut() = Some(PluginsNow { index, ..now() }));
        plugins::install(PluginsHooks { current: || NOW.with(|n| n.borrow().clone()), act, leave: || {} });
        install(apps);
        with(|l| l.turn = TURNS.fetch_add(1000, Ordering::Relaxed));
        test();
    })
    .join()
    .unwrap();
}

/// `mail` is here, as the store leaves it.
fn mail_installed() {
    set(|n| {
        n.installed = vec![InstalledNow { app: Some(gmail()), ..installed_now("mail", "1.0.0") }];
        n.getting.clear();
    });
    plugins_changed();
}

fn page() -> plugins::Drawn {
    drawn(plugins::current().as_ref())
}

/// The rows: what each is called, says, and has at its end.
fn rows() -> Vec<(String, String, String)> {
    let shelf = page().items.into_iter().find_map(|i| if let Item::Shelf { rows, .. } = i { Some(rows) } else { None });
    shelf.unwrap().into_iter().map(|w| (w.name, w.line, w.end.unwrap().label)).collect()
}

/// What lies over the page: its title, its texts, and its buttons that can be pressed.
fn over_it() -> Option<(String, String, Vec<u32>)> {
    let Sheet::Ask { title, texts, buttons, .. } = page().sheet? else { panic!() };
    let texts = texts.into_iter().map(|t| if let Item::Text { text, .. } = t { text } else { String::new() }).collect::<Vec<_>>().join("\n");
    Some((title, texts, buttons.iter().filter(|b| b.enabled).map(|b| b.id).collect()))
}

fn texts() -> String {
    page().items.iter().filter_map(|i| if let Item::Text { text, .. } = i { Some(text.as_str()) } else { None }).collect::<Vec<_>>().join("\n")
}

fn click(id: u32) -> Option<Way> {
    let (taken, way) = event(&Event::Click(id));
    assert!(taken);
    way
}

fn until(done: impl Fn() -> bool) {
    let began = Instant::now();
    while !done() {
        assert!(began.elapsed() < Duration::from_secs(20), "{:?} {}", rows(), texts());
        std::thread::sleep(Duration::from_millis(5));
        arrived();
    }
}

fn doing() -> bool {
    with(|l| l.doing.is_some()).unwrap()
}

#[test]
fn one_press_installs_signs_in_and_connects() {
    let (apps, _dir, asked) = with_site(&[BEGUN, LINKED, PROJECT, CONNECTED], false);
    alone(apps, || {
        let names: Vec<_> = rows().into_iter().map(|(name, _, end)| (name, end)).collect();
        assert_eq!(names, [("Composio".to_string(), text::SIGN_IN.to_string()), ("mail tool".into(), text::JOIN.into())], "only apps");
        event(&Event::Press(ids::LIST, 1));
        let (title, said, buttons) = over_it().unwrap();
        assert_eq!((title, buttons), (text::ask("mail tool"), vec![ids::CLOSE, ids::JOIN]));
        assert!(said.contains(&text::steps(&["安装扩展", "打开浏览器登录 Composio", "在网页上同意授权"])) && said.contains(text::SCOPE.s()) && said.contains(store::TRUST.s()), "{said}");
        click(ids::JOIN);
        assert_eq!(over_it(), None);
        assert_eq!(rows()[1], ("mail tool".into(), text::INSTALLING.into(), text::DOING.into()));
        assert!(!with(|l| l.apps.signed_in()).unwrap(), "nothing is asked of Composio before the plug-in is there");
        mail_installed();
        until(|| with(|l| l.doing.as_ref().is_some_and(|d| d.page.is_some())).unwrap() || !doing());
        until(|| !doing());
        assert_eq!(rows()[1], ("mail tool".into(), format!("{}。", text::joined(Some("mail"))), text::JOINED.into()));
        event(&Event::Select(ids::LIST, 1));
        assert_eq!(over_it().unwrap().2, [ids::PART, ids::CLOSE, ids::OPEN]);
        assert_eq!(click(ids::OPEN), Some(Way::Open("mail".into())));
        assert!(matches!(&ASKED.with(|a| a.borrow().clone())[..], [PluginsAct::Install { id, .. }] if id == "mail"));
    });
    assert_eq!(asked.join().unwrap().len(), 4);
}

/// The person is told which project to take, not what to weigh.
#[test]
fn the_page_says_which_project_to_choose() {
    let waiting: Vec<_> = [BEGUN].into_iter().chain([(200, r#"{"status":"pending"}"#); 2]).collect();
    let (apps, _dir, _asked) = with_site(&waiting, false);
    alone(apps, || {
        event(&Event::Press(ids::LIST, 0));
        assert!(matches!(page().sheet, Some(Sheet::Ask { picture: Some(_), .. })), "Composio's own");
        click(ids::SIGN_IN);
        until(|| texts().contains(text::COMES_BACK.s()));
        assert!(texts().contains("选第一个就好") && texts().contains("AB12"), "{}", texts());
        click(ids::CANCEL);
        assert!(!doing() && !texts().contains(text::COMES_BACK.s()));
        assert_eq!(rows()[0].1, text::COMPOSIO_LINE, "a sign-in taken back is not said to have failed");
    });
    assert!(text::sign_in_there(Some("mine")).contains("选「mine」，上次用的是它"));
}

#[test]
fn a_plugin_that_is_not_installed_ends_it_and_says_why() {
    let (apps, _dir, asked) = with_site(&[], false);
    alone(apps, || {
        event(&Event::Press(ids::LIST, 1));
        click(ids::JOIN);
        set(|n| {
            n.getting.clear();
            n.outcomes = vec![LastStep { plugin: Some("mail".into()), ok: false, text: "下载失败".into() }];
        });
        plugins_changed();
        assert_eq!(rows()[1], ("mail tool".into(), "下载失败".into(), text::JOIN.into()));
        set(|n| n.store_allowed = false);
        with(|l| l.said = None);
        assert_eq!(rows()[1].1, store::STORE_OFF, "why it cannot be pressed");
        event(&Event::Press(ids::LIST, 1));
        assert_eq!(over_it().unwrap().2, [ids::CLOSE]);
    });
    assert!(asked.join().unwrap().is_empty());
}

/// Before the last word on it nothing of the person's stays connected behind their back: when Composio cannot be told, they
/// are, and choose.
#[test]
fn signing_out_disconnects_first_or_says_that_it_could_not() {
    let (apps, _dir, asked) = with_site(&[(500, "{}")], true);
    alone(apps, || {
        mail_installed();
        event(&Event::Press(ids::LIST, 0));
        click(ids::SIGN_OUT);
        assert!(over_it().unwrap().1.contains("mail tool"));
        click(ids::CONFIRM_SIGN_OUT);
        until(|| !doing());
        let (_, said, buttons) = over_it().unwrap();
        assert!(said.contains("mail tool") && buttons == [ids::CLOSE, ids::FORGET], "{said}");
        assert_eq!(rows()[0].2, text::SIGNED_IN);
        click(ids::FORGET);
        assert_eq!((over_it(), rows()[0].2.as_str(), rows()[1].2.as_str()), (None, text::SIGN_IN.s(), text::JOIN.s()));
    });
    assert_eq!(asked.join().unwrap().len(), 1);
}

#[test]
fn an_app_is_disconnected_and_its_plugin_stays() {
    let (apps, _dir, asked) = with_site(&[(200, "{}")], true);
    alone(apps, || {
        mail_installed();
        show("mail");
        click(ids::PART);
        until(|| !doing());
        assert_eq!(rows()[1], ("mail tool".into(), text::PARTED.into(), text::JOIN.into()));
        event(&Event::Press(ids::LIST, 1));
        assert!(over_it().unwrap().1.contains(&text::steps(&["在网页上同意授权"])), "only what is missing");
        assert!(event(&Event::Escape(SHEET)).0);
        assert_eq!((over_it(), event(&Event::Escape(ids::LIST))), (None, (false, None)), "the next Esc is the window's");
    });
    assert!(asked.join().unwrap()[0].contains("/connected_accounts/ca_1/revoke"));
}

/// The plug-in was removed: the service can still be disconnected here.
#[test]
fn a_service_without_its_plugin_can_be_disconnected() {
    let (apps, _dir, _asked) = with_site(&[], true);
    alone(apps, || {
        event(&Event::Press(ids::LIST, 1));
        let (_, said, buttons) = over_it().unwrap();
        assert_eq!(buttons, [ids::PART, ids::CLOSE, ids::JOIN]);
        assert!(said.contains(&text::steps(&["安装扩展"])) && !said.contains(text::SCOPE.s()));
    });
}

/// Nor does the store know the plug-in any more: the service has a row of its own until it is disconnected.
#[test]
fn a_service_no_plugin_uses_can_be_disconnected() {
    let (apps, _dir, asked) = with_site(&[(200, "{}")], true);
    alone(apps, || {
        set(|n| n.index = IndexNow::NotFetched);
        assert_eq!(rows()[1..], [("gmail".into(), text::NO_PLUGIN.into(), text::JOINED.into())]);
        event(&Event::Press(ids::LIST, 1));
        assert_eq!(over_it().unwrap().2, [ids::PART, ids::CLOSE]);
        click(ids::PART);
        until(|| !doing());
        assert!(rows().len() == 1 && texts().contains(text::PARTED.s()));
    });
    asked.join().unwrap();
}

/// Two plug-ins of one service: each asks for itself. And one whose listed version is of another service is shown as it is
/// here.
#[test]
fn a_plugin_is_shown_as_itself() {
    let (apps, _dir, _asked) = with_site(&[], false);
    alone(apps, || {
        let other = |app: App| InstalledNow { app: Some(app), ..installed_now("other", "1.0.0") };
        set(|n| n.installed = vec![other(gmail())]);
        let name = installed_now("other", "1.0.0").name;
        show("other");
        assert_eq!(over_it().unwrap().0, text::ask(&name));
        show("none");
        assert_eq!(over_it().unwrap().0, text::ask(&name), "no such plug-in");

        set(|n| n.installed = vec![InstalledNow { id: "mail".into(), ..other(App { service: "slack".into(), tools: vec!["SLACK_SEND".into()] }) }]);
        assert_eq!(rows()[1].0, name, "not the listed one's");
    });
}

/// A plug-in's call found that the sign-in is gone: what was said before is not said any more.
#[test]
fn what_is_not_true_any_more_is_not_said() {
    let (apps, _dir, asked) = with_site(&[CONNECTED, (401, "{}")], true);
    let calls = apps.clone();
    alone(apps, move || {
        mail_installed();
        with(|l| begin(l, "mail", Step::Join));
        go_on(Some(gmail()));
        until(|| !doing());
        assert_eq!(rows()[1].1, format!("{}。", text::joined(Some("mail"))));
        calls.call(&gmail(), "GMAIL_FETCH_EMAILS", "{}", &|_| true, &|| false);
        assert!(!rows()[1].1.contains(text::JOINED.s()) && rows()[1].2 == text::JOIN, "{:?}", rows());
    });
    asked.join().unwrap();
}

/// Composio knows the key no more: the person is told what may still be connected there, by the plug-in they have and not by
/// another of the same service that is only listed.
#[test]
fn a_sign_out_says_what_may_still_be_connected() {
    let (apps, _dir, asked) = with_site(&[(401, "{}")], true);
    alone(apps, || {
        set(|n| n.installed = vec![InstalledNow { app: Some(gmail()), ..installed_now("other", "1.0.0") }]);
        event(&Event::Press(ids::LIST, 0));
        click(ids::SIGN_OUT);
        click(ids::CONFIRM_SIGN_OUT);
        until(|| !doing());
        assert!(page().sheet.is_none());
        assert_eq!((rows()[0].1.as_str(), rows()[0].2.as_str()), (text::SIGNED_OUT.s(), text::SIGN_IN.s()));
        assert!(texts().contains(&text::unsure(&["other tool（gmail）".into()])), "{}", texts());
    });
    asked.join().unwrap();
}

/// The plug-in is turned on once, and the service asked for once, though the store tells of the change meanwhile.
#[test]
fn a_plugin_that_is_turned_off_is_turned_on() {
    let (apps, _dir, asked) = with_site(&[BEGUN, LINKED, PROJECT, CONNECTED], false);
    alone(apps, || {
        mail_installed();
        set(|n| n.installed[0].enabled = Some(false));
        event(&Event::Press(ids::LIST, 1));
        click(ids::JOIN);
        until(|| !doing());
        assert_eq!(rows()[1].2, text::JOINED);
        assert_eq!(ASKED.with(|a| a.borrow().clone()), [PluginsAct::Enable("mail".into(), true)]);
    });
    assert_eq!(asked.join().unwrap().len(), 4);
}

#[test]
fn steps_and_names_read_as_a_sentence_in_either_language() {
    use ft_common::lang::{with, Lang};
    let names = ["Gmail".to_string(), "Slack".to_string()];
    assert!(text::unsure(&names).contains("断开 Gmail、Slack。"));
    with(Lang::En, || {
        assert!(text::unsure(&names).contains(" disconnected: Gmail, Slack. "));
        assert!(text::sign_out_about(&names).contains(": Gmail, Slack. ") && text::forget_about(&names).contains(" Gmail, Slack will "));
    });
    assert_eq!(text::steps(&["安装扩展", "同意授权"]), "接下来会安装扩展，然后同意授权。");
    assert_eq!(with(Lang::En, || text::steps(&["install the plug-in", "open the browser"])), "You’ll install the plug-in, then open the browser.");
}
