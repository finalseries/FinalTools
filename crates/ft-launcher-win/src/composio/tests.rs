use std::io::{BufRead, BufReader, Read as _};
use std::net::TcpListener;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;

const KEY: &str = "ak_0123456789abcdef";

/// A Composio that gives `answers` in turn, then goes; what it was asked, each as its first line, what proves who asks and
/// the body. One that is not asked in time ends the test that waits for it.
fn site(answers: &[(u16, &str)]) -> (Site, std::thread::JoinHandle<Vec<String>>) {
    let answers: Vec<(u16, String)> = answers.iter().map(|(s, b)| (*s, b.to_string())).collect();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let api = format!("http://{}", listener.local_addr().unwrap());
    listener.set_nonblocking(true).unwrap();
    let asked = std::thread::spawn(move || {
        let mut asked = Vec::new();
        for (status, body) in answers {
            let began = Instant::now();
            let stream = loop {
                match listener.accept() {
                    Ok((stream, _)) => break stream,
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock && began.elapsed() < Duration::from_secs(20) => std::thread::sleep(Duration::from_millis(2)),
                    Err(e) => panic!("not asked for {status} {body}: {e}; asked before: {asked:?}"),
                }
            };
            stream.set_nonblocking(false).unwrap();
            stream.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
            let mut reader = BufReader::new(stream);
            let (mut first, mut proof, mut length) = (String::new(), String::new(), 0);
            reader.read_line(&mut first).unwrap();
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                let Some((name, value)) = line.trim().split_once(": ") else { break };
                match name.to_ascii_lowercase().as_str() {
                    n @ ("x-api-key" | "x-user-api-key" | "x-cli-session-secret") => proof = format!(" [{n} {value}]"),
                    "content-length" => length = value.parse().unwrap(),
                    _ => {}
                }
            }
            let mut sent = vec![0; length];
            reader.read_exact(&mut sent).unwrap();
            asked.push(format!("{}{proof} {}", first.trim().trim_end_matches(" HTTP/1.1"), String::from_utf8(sent).unwrap()));
            let mut stream = reader.into_inner();
            stream.write_all(format!("HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).unwrap();
        }
        asked
    });
    (Site { api, user_agent: "test".into(), look: Duration::from_millis(5) }, asked)
}

/// A folder of its own for one test, gone with it.
pub(crate) struct Folder(PathBuf);

impl Folder {
    fn new() -> Folder {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!("ft-apps-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        std::fs::create_dir_all(&dir).unwrap();
        Folder(dir)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The program with a Composio that gives `answers`, signed in with Gmail connected or not signed in, for the tests of what
/// uses it. The folder goes with the test.
pub(crate) fn with_site(answers: &[(u16, &str)], signed_in: bool) -> (Apps, Folder, std::thread::JoinHandle<Vec<String>>) {
    let (site, asked) = site(answers);
    let dir = Folder::new();
    let apps = if signed_in { ready(site, &dir, Some(&["GMAIL_FETCH_EMAILS"])) } else { Apps::with(Some(site), Store::new(&dir.0)) };
    (apps, dir, asked)
}

pub(crate) fn gmail() -> App {
    App { service: "gmail".into(), tools: vec!["GMAIL_FETCH_EMAILS".into()] }
}

/// Signed in, with Gmail connected and a session, when `session` names its tools.
fn ready(site: Site, dir: &Folder, session: Option<&[&str]>) -> Apps {
    let apps = Apps::with(Some(site), Store::new(&dir.0));
    let session = session.map(|tools| ("s_1".to_string(), tools.iter().map(|t| t.to_string()).collect()));
    let gmail = Connection { account: "ca_1".into(), session };
    assert!(apps.change(|k| *k = Kept { key: Some(KEY.into()), project: Some("mine".into()), connections: [("gmail".to_string(), gmail)].into() }));
    apps
}

fn call(apps: &Apps, arguments: &str) -> (ToolOutcome, String) {
    let (outcome, result) = apps.call(&gmail(), "GMAIL_FETCH_EMAILS", arguments, &|_| true, &|| false).unwrap();
    (outcome, String::from_utf8(result).unwrap())
}

const TOOLS: Option<&[&str]> = Some(&["GMAIL_FETCH_EMAILS"]);
const BEGUN: &str = r#"{"id":"52c03f5e-91af","code":"5CC09F","status":"pending","code_challenge_method":"S256"}"#;
const ACTIVE: &str = r#"{"id":"ca_1","status":"ACTIVE"}"#;

#[test]
fn a_sign_in_waits_for_the_browser_and_gives_the_key_to_the_one_who_began_it() {
    let linked = format!(r#"{{"status":"linked","api_key":"{KEY}"}}"#);
    let (site, asked) = site(&[(201, BEGUN), (200, r#"{"status":"pending","api_key":null}"#), (503, ""), (200, &linked), (200, r#"{"project":{"name":" my\n project "}}"#)]);
    let dir = Folder::new();
    let apps = Apps::with(Some(site), Store::new(&dir.0));
    assert_eq!((apps.signed_in(), apps.state("gmail"), apps.project()), (false, AppState::Out, None));
    let pages = Mutex::new(Vec::new());
    assert_eq!(apps.sign_in(&|p| pages.lock().unwrap().push(p), &Cancel::default()), Ok(true));
    assert_eq!(*pages.lock().unwrap(), [Page { url: "https://dashboard.composio.dev/?cliKey=52c03f5e-91af".into(), code: Some("5CC09F".into()) }]);
    assert_eq!((apps.signed_in(), apps.state("gmail"), apps.project().as_deref()), (true, AppState::Apart, Some("my project")));

    let asked = asked.join().unwrap();
    let sent: Value = serde_json::from_str(asked[0].strip_prefix("POST /cli/create-session ").unwrap()).unwrap();
    let verifier = asked[1].strip_prefix("GET /cli/get-session?id=52c03f5e-91af [x-cli-session-secret ").unwrap().trim_end_matches("] ");
    assert_eq!(sent["code_challenge"], url_safe(&sha256(verifier.as_bytes()).unwrap()));
    assert!(!asked[0].contains(verifier), "the secret is told only for the key");
    assert_eq!(asked[4], format!("GET /auth/session/info [x-api-key {KEY}] "));

    let again = Apps::with(None, Store::new(&dir.0));
    assert!(again.signed_in(), "kept for the next start");
    let raw = std::fs::read(dir.0.join("apps.bin")).unwrap();
    assert!(!raw.windows(KEY.len()).any(|w| w == KEY.as_bytes()));
}

#[test]
fn a_sign_in_that_is_not_bound_or_not_finished_gives_none() {
    let begun = |answers: &[(u16, &str)]| {
        let (site, asked) = site(answers);
        let dir = Folder::new();
        let apps = Apps::with(Some(site), Store::new(&dir.0));
        let got = apps.sign_in(&|_| {}, &Cancel::default());
        asked.join().unwrap();
        assert!(!apps.signed_in());
        got
    };
    assert_eq!(begun(&[(201, r#"{"id":"a","code":"b"}"#)]), Err(Why::Site), "anybody could fetch that key");
    assert_eq!(begun(&[(201, r#"{"id":"a&b","code":"b","code_challenge_method":"S256"}"#)]), Err(Why::Site));
    assert_eq!(begun(&[(201, BEGUN), (404, "{}")]), Err(Why::Expired));
    assert_eq!(begun(&[(201, BEGUN), (409, "{}")]), Err(Why::Site));
    assert_eq!(begun(&[(201, BEGUN), (200, r#"{"status":"linked","api_key":"a b\r\nc: d"}"#)]), Err(Why::Site));

    let (mut site, asked) = site(&[(201, BEGUN)]);
    site.look = Duration::from_secs(60);
    let cancel = Cancel::default();
    assert_eq!(site.sign_in(&|_| cancel.cancel(), &cancel), Err(Why::Cancelled));
    asked.join().unwrap();
}

#[test]
fn a_service_is_connected_in_the_browser_once() {
    let link = r#"{"redirect_url":"https://connect.composio.dev/link/lk_1","connected_account_id":"ca_1"}"#;
    let (site_, asked) = site(&[(200, r#"{"items":[{"id":"ca_0","status":"EXPIRED"}]}"#), (201, r#"{"session_id":"s_1"}"#), (201, link), (200, r#"{"status":"INITIATED"}"#), (200, ACTIVE)]);
    let dir = Folder::new();
    let apps = ready(site_, &dir, None);
    apps.change(|k| k.connections.clear());
    let told = Arc::new(AtomicUsize::new(0));
    let counted = told.clone();
    apps.on_change(move || {
        counted.fetch_add(1, Ordering::SeqCst);
    });
    let pages = Mutex::new(Vec::new());
    assert_eq!(apps.connect(&gmail(), &|p| pages.lock().unwrap().push(p.url), &Cancel::default()), Ok(true));
    assert_eq!(*pages.lock().unwrap(), ["https://connect.composio.dev/link/lk_1"]);
    assert_eq!((apps.state("gmail"), apps.state("slack"), told.load(Ordering::SeqCst)), (AppState::Ready, AppState::Apart, 1));
    let asked = asked.join().unwrap();
    assert_eq!(asked[0], format!("GET /connected_accounts?toolkit_slugs=gmail&statuses=ACTIVE&user_ids=finaltools-gmail [x-api-key {KEY}] "));
    let session: Value = serde_json::from_str(asked[1].split_once("] ").unwrap().1).unwrap();
    assert_eq!(session["tools"], json!({ "gmail": { "enable": ["GMAIL_FETCH_EMAILS"] } }));
    assert_eq!((&session["workbench"]["enable"], &session["manage_connections"]["enable"], &session["instant"]), (&json!(false), &json!(false), &json!(false)));

    // On another computer of the person's: nothing is left to agree to.
    let (site, asked) = site(&[(200, r#"{"items":[{"id":"ca_2","status":"ACTIVE","is_disabled":true},{"id":"ca_1","status":"ACTIVE"}]}"#)]);
    let dir = Folder::new();
    let apps = ready(site, &dir, None);
    apps.change(|k| k.connections.clear());
    assert_eq!(apps.connect(&gmail(), &|p| panic!("{p:?}"), &Cancel::default()), Ok(true));
    asked.join().unwrap();
}

#[test]
fn a_service_that_is_not_allowed_stays_apart() {
    let link = |url: &str| format!(r#"{{"redirect_url":"{url}","connected_account_id":"ca_1"}}"#);
    let connect = |url: &str, more: &[(u16, &str)]| {
        let link = link(url);
        let mut answers = vec![(200, r#"{"items":[]}"#), (201, r#"{"session_id":"s_1"}"#), (201, link.as_str())];
        answers.extend(more);
        let (site, asked) = site(&answers);
        let dir = Folder::new();
        let apps = ready(site, &dir, None);
        apps.change(|k| k.connections.clear());
        let got = apps.connect(&gmail(), &|_| {}, &Cancel::default());
        asked.join().unwrap();
        (got, apps.state("gmail"))
    };
    let good = "https://connect.composio.dev/l";
    assert_eq!(connect(good, &[(200, r#"{"status":"FAILED"}"#)]), (Err(Why::Denied), AppState::Apart));
    assert_eq!(connect(good, &[(401, "{}")]), (Err(Why::Out), AppState::Out), "the key is none any more");
    assert_eq!(connect("http://composio.dev/l", &[]), (Err(Why::Site), AppState::Apart));
    assert_eq!(connect("file:///c:/x.exe", &[]), (Err(Why::Site), AppState::Apart));
}

#[test]
fn a_tool_is_called_in_the_session_with_the_persons_key() {
    let (site, asked) = site(&[(200, r#"{"result_type":"completed","data":{"messages":["字"]},"error":null,"log_id":"l"}"#)]);
    let dir = Folder::new();
    let apps = ready(site, &dir, TOOLS);
    assert_eq!(call(&apps, r#"{"query":"is:unread"}"#), (ToolOutcome::Done, r#"{"messages":["字"]}"#.into()));
    assert_eq!(asked.join().unwrap(), [format!(r#"POST /tool_router/session/s_1/execute [x-api-key {KEY}] {{"tool_slug":"GMAIL_FETCH_EMAILS","arguments":{{"query":"is:unread"}}}}"#)]);

    let (outcome, _) = apps.call(&gmail(), "GMAIL_SEND_EMAIL", "{}", &|_| true, &|| false).unwrap();
    assert_eq!(outcome, ToolOutcome::Refused, "not one of its tools: nothing is asked");
    assert_eq!(apps.call(&gmail(), "GMAIL_FETCH_EMAILS", "{}", &|_| true, &|| true), None);
    assert_eq!(call(&apps, "{}").0, ToolOutcome::Unreachable);
    apps.change(|k| k.connections.clear());
    assert_eq!(call(&apps, "{}").0, ToolOutcome::Apart);
    assert!(apps.forget());
    assert_eq!(call(&apps, "{}").0, ToolOutcome::Out);
}

#[test]
fn a_session_with_other_tools_or_one_that_is_gone_is_opened_again_once() {
    let done = r#"{"result_type":"completed","data":{},"error":null}"#;
    let opened = r#"{"session_id":"s_2"}"#;
    for (tools, answers, wanted, sent) in [
        (&["ANOTHER"][..], &[(201, opened), (200, done)][..], ToolOutcome::Done, &["session", "s_2/execute"][..]),
        (&["GMAIL_FETCH_EMAILS"], &[(404, "{}"), (201, opened), (200, done)], ToolOutcome::Done, &["s_1/execute", "session", "s_2/execute"]),
        (&["GMAIL_FETCH_EMAILS"], &[(404, "{}"), (201, opened), (404, "{}"), (200, ACTIVE)], ToolOutcome::Failed { text: String::new() }, &["s_1/execute", "session", "s_2/execute", "ca_1"]),
    ] {
        let (site, asked) = site(answers);
        let dir = Folder::new();
        let apps = ready(site, &dir, Some(tools));
        assert_eq!(call(&apps, "{}").0, wanted);
        let asked = asked.join().unwrap();
        assert_eq!(asked.len(), sent.len());
        for (asked, end) in asked.iter().zip(sent) {
            assert!(asked.split(' ').nth(1).unwrap().ends_with(end), "{asked} {end}");
        }
        assert_eq!(apps.look(|k| k.connections["gmail"].session.clone()).unwrap().0, "s_2");
    }
}

#[test]
fn why_a_tool_gave_nothing_is_told_apart() {
    let failed = r#"{"result_type":"failed","data":{},"error":"No\n such mail"}"#;
    let no_such_mail = ToolOutcome::Failed { text: "No such mail".into() };
    for (answers, wanted, state) in [
        (&[(200, failed), (200, ACTIVE)][..], no_such_mail.clone(), AppState::Ready),
        (&[(200, failed), (503, "")], no_such_mail, AppState::Ready),
        (&[(200, failed), (200, r#"{"status":"EXPIRED"}"#)], ToolOutcome::Apart, AppState::Apart),
        (&[(400, r#"{"error":{"message":"bad"}}"#), (404, "{}")], ToolOutcome::Apart, AppState::Apart),
        (&[(400, r#"{"error":{"message":"bad"}}"#), (200, ACTIVE)], ToolOutcome::Failed { text: "bad".into() }, AppState::Ready),
        (&[(401, "{}")], ToolOutcome::Out, AppState::Out),
        (&[(402, "{}")], ToolOutcome::Busy, AppState::Ready),
        (&[(429, "{}")], ToolOutcome::Busy, AppState::Ready),
        (&[(502, "<html>")], ToolOutcome::Unreachable, AppState::Ready),
        (&[(413, "{}")], ToolOutcome::TooLarge, AppState::Ready),
    ] {
        let (site, asked) = site(answers);
        let dir = Folder::new();
        let apps = ready(site, &dir, TOOLS);
        assert_eq!((call(&apps, "{}"), apps.state("gmail")), ((wanted, String::new()), state), "{answers:?}");
        asked.join().unwrap();
    }
}

#[test]
fn a_sign_out_disconnects_every_service_first() {
    let (site_, asked) = site(&[(200, "{}")]);
    let dir = Folder::new();
    let apps = ready(site_, &dir, TOOLS);
    let left = |forgotten, unsure: &[&str]| Ok(SignedOut { forgotten, unsure: unsure.iter().map(|s| s.to_string()).collect() });
    assert_eq!(apps.sign_out(), left(true, &[]));
    assert_eq!((apps.state("gmail"), apps.project().as_deref()), (AppState::Out, Some("mine")), "the name helps the next sign-in");
    assert_eq!(asked.join().unwrap(), [format!("POST /connected_accounts/ca_1/revoke [x-api-key {KEY}] {{}}")]);

    let (site_, asked) = site(&[(500, "{}"), (404, "{}")]);
    let dir = Folder::new();
    let apps = ready(site_, &dir, TOOLS);
    assert_eq!((apps.sign_out(), apps.state("gmail")), (Err(Why::Site), AppState::Ready), "it still has access");
    assert_eq!((apps.disconnect("gmail"), apps.state("gmail")), (Ok(()), AppState::Apart), "gone there already");
    asked.join().unwrap();
    assert_eq!(apps.disconnect("gmail"), Ok(()), "nothing to ask");

    // The key is none any more: what was not disconnected is told, the one that was is not.
    let (site_, asked) = site(&[(200, "{}"), (401, "{}")]);
    let dir = Folder::new();
    let apps = ready(site_, &dir, TOOLS);
    for service in ["notion", "slack"] {
        apps.change(|k| drop(k.connections.insert(service.into(), Connection { account: "ca_2".into(), session: None })));
    }
    assert_eq!((apps.sign_out(), apps.signed_in()), (left(true, &["notion", "slack"]), false));
    asked.join().unwrap();
}

/// What is not in the file is said not to be, and written once it can be, though nothing changes any more.
#[test]
fn what_could_not_be_written_is_said_and_written_later() {
    let (site, asked) = site(&[(200, r#"{"items":[{"id":"ca_1","status":"ACTIVE"}]}"#), (200, "{}")]);
    let dir = Folder::new();
    let apps = ready(site, &dir, None);
    apps.change(|k| k.connections.clear());
    // In the way of the file written beside.
    let in_the_way = dir.0.join("apps.tmp");
    std::fs::create_dir(&in_the_way).unwrap();
    assert_eq!((apps.connect(&gmail(), &|_| {}, &Cancel::default()), apps.state("gmail")), (Ok(false), AppState::Ready));
    assert_eq!(apps.sign_out(), Ok(SignedOut { forgotten: false, unsure: Vec::new() }));
    asked.join().unwrap();
    assert!(Store::new(&dir.0).load().unwrap().key.is_some());
    std::fs::remove_dir(&in_the_way).unwrap();
    assert!(apps.forget() && Store::new(&dir.0).load().unwrap().key.is_none());
}

#[test]
fn what_a_signed_out_key_was_told_changes_nothing() {
    let (site, _) = site(&[]);
    let dir = Folder::new();
    let apps = ready(site, &dir, None);
    apps.change_of("another", |k| k.key = None);
    apps.lost("another");
    assert!(apps.signed_in());
    assert!(apps.forget());
    apps.change_of(KEY, |k| k.project = None);
    assert_eq!(apps.project().as_deref(), Some("mine"));
}

#[test]
fn what_is_kept_is_checked_when_it_is_read() {
    let dir = Folder::new();
    let store = Store::new(&dir.0);
    assert!(store.load().is_none());
    let (site, _) = site(&[]);
    let apps = ready(site, &dir, TOOLS);
    let kept = apps.look(Clone::clone);
    assert!(store.load() == Some(kept.clone()));
    assert!(decode(&encode(&kept)) == Some(kept));
    let odd = br#"{"key":"ak_0123456789","connections":{"gmail":{"account":"../x"},"../y":{"account":"ca_1"},"slack":{"account":"ca_2"}}}"#;
    assert_eq!(decode(odd).unwrap().connections.into_keys().collect::<Vec<_>>(), ["slack"]);
    assert!(decode(br#"{"key":null,"connections":{"slack":{"account":"ca_2"}}}"#).unwrap().connections.is_empty());
    let raw = std::fs::read(dir.0.join("apps.bin")).unwrap();
    std::fs::write(dir.0.join("apps.bin"), &raw[..raw.len() / 2]).unwrap();
    assert!(store.load().is_none(), "a damaged file is no sign-in");
}

#[test]
fn a_key_is_sent_as_what_it_is_and_words_of_others_are_one_line() {
    assert_eq!((key_header("uak_x").name.as_str(), key_header("ak_x").name.as_str()), ("x-user-api-key", "x-api-key"));
    for bad in [json!(null), json!("short"), json!("a b c d e f g"), json!("短短短短短短")] {
        assert_eq!(key_of(&bad), None);
    }
    assert_eq!(one_line(" a\r\n\tb ", 5), "a b");
    assert_eq!(one_line(&"字".repeat(9), 5), "字字字字…");
}
