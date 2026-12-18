//! The check and the download against a server of this test's own on 127.0.0.1: what is sent, what each answer
//! comes to, and what is left on disk. Nothing here reaches the internet; the manifests are signed with a key pair made
//! in the test, never the owner's.

use std::io::{Read as _, Write as _};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use ft_update_core::manifest::{self, Manifest, Release};
use ft_update_core::policy::{CheckOutcome, DownloadFailure};
use ft_update_core::version::Version;
use ft_update_core::{base64, hex};
use ft_update_win::check;
use ft_update_win::crypto::{self, KeyPair};

const UA: &str = "FinalTools/0.1.0";

/// One canned answer: the status line's code and the body; `redirect` adds a `Location` header.
#[derive(Clone)]
struct Answer {
    status: u32,
    body: Vec<u8>,
    redirect: Option<String>,
    /// Close the connection right after accepting it, sending nothing.
    cut: bool,
}

impl Answer {
    fn ok(body: impl Into<Vec<u8>>) -> Answer {
        Answer { status: 200, body: body.into(), redirect: None, cut: false }
    }
    fn status(status: u32) -> Answer {
        Answer { status, body: b"x".to_vec(), redirect: None, cut: false }
    }
    fn status_with(status: u32, body: impl Into<Vec<u8>>) -> Answer {
        Answer { status, body: body.into(), redirect: None, cut: false }
    }
    fn redirect(to: &str) -> Answer {
        Answer { status: 302, body: Vec::new(), redirect: Some(to.to_string()), cut: false }
    }
    fn cut() -> Answer {
        Answer { status: 0, body: Vec::new(), redirect: None, cut: true }
    }
}

/// A server that answers each path with its canned answer and keeps every request's head.
struct Server {
    base: String,
    requests: Arc<Mutex<Vec<String>>>,
}

impl Server {
    fn start(routes: Vec<(&str, Answer)>) -> Server {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a loopback port");
        let port = listener.local_addr().unwrap().port();
        let routes: Vec<(String, Answer)> = routes.into_iter().map(|(p, a)| (p.to_string(), a)).collect();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let seen = requests.clone();
        thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { break };
                let routes = routes.clone();
                let seen = seen.clone();
                thread::spawn(move || serve(&mut stream, &routes, &seen));
            }
        });
        Server { base: format!("http://127.0.0.1:{port}"), requests }
    }

    fn url(&self, path: &str) -> String {
        format!("{}{path}", self.base)
    }

    fn requests(&self) -> Vec<String> {
        self.requests.lock().unwrap().clone()
    }
}

fn serve(stream: &mut TcpStream, routes: &[(String, Answer)], seen: &Mutex<Vec<String>>) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let mut head = Vec::new();
    let mut buf = [0u8; 1024];
    while !head.windows(4).any(|w| w == b"\r\n\r\n") {
        let Ok(n) = stream.read(&mut buf) else { return };
        if n == 0 {
            return;
        }
        head.extend_from_slice(&buf[..n]);
    }
    let head = String::from_utf8_lossy(&head).to_string();
    seen.lock().unwrap().push(head.clone());
    let path = head.split_whitespace().nth(1).unwrap_or("/").to_string();
    let answer = routes.iter().find(|(p, _)| *p == path).map(|(_, a)| a.clone()).unwrap_or(Answer::status(404));
    if answer.cut {
        return;
    }
    let mut out = format!("HTTP/1.1 {} X\r\nContent-Length: {}\r\nConnection: close\r\n", answer.status, answer.body.len());
    if let Some(to) = &answer.redirect {
        out.push_str(&format!("Location: {to}\r\n"));
    }
    out.push_str("\r\n");
    let _ = stream.write_all(out.as_bytes());
    let _ = stream.write_all(&answer.body);
    let _ = stream.flush();
}

/// A manifest for `version` over `installer`'s bytes, signed by `pair`.
fn signed(pair: &KeyPair, version: &str, installer: &[u8]) -> (String, Release) {
    let file = format!("FinalTools-{version}-Setup.exe");
    let sha = hex::encode(&crypto::sha256(installer).unwrap());
    let line = manifest::signing_line(version, &file, installer.len() as u64, &sha);
    let sig = pair.sign(&crypto::sha256(&line).unwrap()).unwrap();
    let m = Manifest { v: 1, version: version.into(), file, size: installer.len() as u64, sha256: sha, sig: base64::encode(&sig) };
    let text = manifest::encode(&m);
    let release = manifest::decode(&text).unwrap();
    (text, release)
}

fn installer_bytes() -> Vec<u8> {
    (0..200_000u32).map(|i| (i % 251) as u8).collect()
}

fn temp(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("ft-update-win-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

#[test]
fn a_signed_manifest_is_found_and_the_request_names_only_the_program() {
    let pair = KeyPair::generate().unwrap();
    let key = pair.public().unwrap();
    let (text, release) = signed(&pair, "0.1.1", &installer_bytes());
    let s = Server::start(vec![("/releases/latest/download/FinalTools-update.json", Answer::ok(text))]);
    let done = check::check(&s.url("/releases/latest/download/FinalTools-update.json"), UA, Some(&key));
    assert_eq!(done.outcome, CheckOutcome::Found(release), "{}", done.detail);
    let reqs = s.requests();
    assert_eq!(reqs.len(), 1);
    let head = &reqs[0];
    assert!(head.starts_with("GET /releases/latest/download/FinalTools-update.json HTTP/1.1\r\n"), "{head}");
    let headers: Vec<(String, String)> = head.lines().skip(1).filter_map(|l| l.split_once(':')).map(|(k, v)| (k.trim().to_lowercase(), v.trim().to_string())).collect();
    assert!(headers.contains(&("user-agent".into(), UA.into())), "{head}");
    assert!(headers.iter().any(|(k, v)| k == "host" && v.starts_with("127.0.0.1:")), "{head}");
    for (k, _) in &headers {
        assert!(matches!(k.as_str(), "user-agent" | "host" | "connection" | "accept" | "accept-encoding" | "cache-control" | "pragma"), "an unexpected header {k} in {head}");
    }
    assert!(!head.to_lowercase().contains("cookie"), "{head}");
}

#[test]
fn a_redirect_is_followed_as_github_sends_one() {
    let pair = KeyPair::generate().unwrap();
    let key = pair.public().unwrap();
    let (text, release) = signed(&pair, "0.2.0", b"abc");
    let s = Server::start(vec![("/latest/download/FinalTools-update.json", Answer::redirect("/objects/FinalTools-update.json")), ("/objects/FinalTools-update.json", Answer::ok(text))]);
    let done = check::check(&s.url("/latest/download/FinalTools-update.json"), UA, Some(&key));
    assert_eq!(done.outcome, CheckOutcome::Found(release), "{}", done.detail);
    assert_eq!(s.requests().len(), 2);
}

#[test]
fn each_other_answer_comes_to_its_outcome() {
    let pair = KeyPair::generate().unwrap();
    let key = pair.public().unwrap();
    let other = KeyPair::generate().unwrap();
    let (good, _) = signed(&pair, "0.1.1", b"abc");
    let (foreign, _) = signed(&other, "0.1.2", b"abc");
    let big = vec![b'{'; manifest::MAX_MANIFEST + 1];
    let s = Server::start(vec![
        ("/good", Answer::ok(good.clone())),
        ("/foreign", Answer::ok(foreign)),
        ("/big", Answer::ok(big.clone())),
        ("/html", Answer::ok("<html>not json</html>")),
        ("/half", Answer::ok(r#"{"v":1,"version":"0.1.3","file":"x"}"#)),
        ("/limited", Answer::status(429)),
        ("/broken", Answer::status(500)),
        ("/broken-big", Answer::status_with(500, big.clone())),
        ("/found-json", Answer::status_with(503, good.clone())),
        ("/cut", Answer::cut()),
    ]);
    let v = |s: &str| Version::parse(s).unwrap();
    assert_eq!(check::check(&s.url("/missing"), UA, Some(&key)).outcome, CheckOutcome::None);
    assert_eq!(check::check(&s.url("/limited"), UA, Some(&key)).outcome, CheckOutcome::Http(429));
    assert_eq!(check::check(&s.url("/broken"), UA, Some(&key)).outcome, CheckOutcome::Http(500));
    // Decided by the status before the body: an error page of any size is its status, and a manifest under another
    // status is not a manifest.
    assert_eq!(check::check(&s.url("/broken-big"), UA, Some(&key)).outcome, CheckOutcome::Http(500), "the body is not read");
    assert_eq!(check::check(&s.url("/found-json"), UA, Some(&key)).outcome, CheckOutcome::Http(503));
    assert_eq!(check::check(&s.url("/good"), UA, None).outcome, CheckOutcome::NoKey, "a build with no key verifies nothing");
    assert_eq!(check::check(&s.url("/foreign"), UA, Some(&key)).outcome, CheckOutcome::Unverifiable { version: Some(v("0.1.2")) }, "another key's signature");
    assert_eq!(check::check(&s.url("/big"), UA, Some(&key)).outcome, CheckOutcome::Unverifiable { version: None });
    assert_eq!(check::check(&s.url("/html"), UA, Some(&key)).outcome, CheckOutcome::Unverifiable { version: None });
    assert_eq!(check::check(&s.url("/half"), UA, Some(&key)).outcome, CheckOutcome::Unverifiable { version: Some(v("0.1.3")) }, "the version a refused body names is held back");
    assert_eq!(check::check(&s.url("/cut"), UA, Some(&key)).outcome, CheckOutcome::Unreachable);
    // A port nobody listens on, and an address that is not one.
    let closed = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    assert_eq!(check::check(&format!("http://127.0.0.1:{closed}/x"), UA, Some(&key)).outcome, CheckOutcome::Unreachable);
    assert_eq!(check::check("nothing", UA, Some(&key)).outcome, CheckOutcome::Unreachable);
}

#[test]
fn a_download_is_kept_only_when_whole_and_matching() {
    let pair = KeyPair::generate().unwrap();
    let bytes = installer_bytes();
    let (_, release) = signed(&pair, "0.1.1", &bytes);
    let mut wrong = bytes.clone();
    wrong[1000] ^= 0xff;
    let s = Server::start(vec![
        ("/dl/good", Answer::ok(bytes.clone())),
        ("/dl/wrong", Answer::ok(wrong)),
        ("/dl/short", Answer::ok(bytes[..bytes.len() - 1].to_vec())),
        ("/dl/long", Answer::ok([bytes.clone(), vec![0]].concat())),
        ("/dl/gone", Answer::status(404)),
    ]);
    let folder = temp("download");
    let file = folder.join("FinalTools-0.1.1-Setup.exe");
    let part = folder.join("FinalTools-0.1.1-Setup.exe.part");
    let nothing_left = || !file.exists() && !part.exists();

    let d = check::download(&s.url("/dl/wrong"), UA, &release, &folder, &AtomicBool::new(false));
    assert_eq!(d.outcome, Err(DownloadFailure::Hash), "{}", d.detail);
    assert!(nothing_left(), "a wrong file is deleted");
    for path in ["/dl/short", "/dl/long", "/dl/gone"] {
        let d = check::download(&s.url(path), UA, &release, &folder, &AtomicBool::new(false));
        assert_eq!(d.outcome, Err(DownloadFailure::Fetch), "{path}: {}", d.detail);
        assert!(nothing_left(), "{path}: nothing left");
    }
    let d = check::download(&s.url("/dl/good"), UA, &release, &folder, &AtomicBool::new(false));
    assert_eq!(d.outcome, Ok(file.clone()), "{}", d.detail);
    assert_eq!(std::fs::read(&file).unwrap(), bytes);
    assert!(!part.exists());
    // Downloaded and verified already: no request at all.
    let before = s.requests().len();
    let d = check::download(&s.url("/dl/gone"), UA, &release, &folder, &AtomicBool::new(false));
    assert_eq!(d.outcome, Ok(file.clone()));
    assert_eq!(s.requests().len(), before, "the file on disk was taken as it is");
    // A damaged file on disk is fetched again.
    std::fs::write(&file, b"damaged").unwrap();
    let d = check::download(&s.url("/dl/good"), UA, &release, &folder, &AtomicBool::new(false));
    assert_eq!(d.outcome, Ok(file.clone()));
    assert_eq!(std::fs::read(&file).unwrap().len(), bytes.len());
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn a_cancelled_download_leaves_nothing_and_stale_partials_are_removed() {
    let pair = KeyPair::generate().unwrap();
    let bytes = installer_bytes();
    let (_, release) = signed(&pair, "0.1.1", &bytes);
    let s = Server::start(vec![("/dl/good", Answer::ok(bytes.clone()))]);
    let folder = temp("cancel");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("damaged"), b"damaged").unwrap();
    // Cancelled before it starts (the program closing as the step is reached): no request, nothing kept.
    let cancelled = AtomicBool::new(true);
    let before = s.requests().len();
    let d = check::download(&s.url("/dl/good"), UA, &release, &folder, &cancelled);
    assert_eq!(d.outcome, Err(DownloadFailure::Fetch), "{}", d.detail);
    assert!(d.detail.contains("Cancelled"), "{}", d.detail);
    assert_eq!(s.requests().len(), before, "no request once cancelled");
    assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1, "only the file that was there");
    // Partials left by an exit or a crash go at start; other files stay.
    std::fs::write(folder.join("FinalTools-0.1.1-Setup.exe.part"), b"half").unwrap();
    std::fs::write(folder.join("FinalTools-0.1.0-Setup.exe.part"), b"older").unwrap();
    assert_eq!(check::remove_partials(&folder), 2);
    let left: Vec<String> = std::fs::read_dir(&folder).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    assert_eq!(left, vec!["damaged".to_string()]);
    assert_eq!(check::remove_partials(&folder.join("not-there")), 0);
    let _ = std::fs::remove_dir_all(&folder);
}
