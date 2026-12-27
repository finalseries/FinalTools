//! A plug-in's request (`http::plugin_request`) against a server of this test's own on 127.0.0.1: what is sent (the
//! method, the path and query, the plug-in's headers, the body; no cookie, no sign-in), what comes back (any status
//! with its headers and body, a `3xx` as it is), the body's limit and a cancel. Nothing here reaches the internet; the
//! address is plain `http` to the loopback, which the session would never let a plug-in name and which the transport
//! takes the same way.

use std::io::{Read as _, Write as _};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use ft_plugin_core::protocol::{Header, Method};
use ft_plugin_core::url::{parse, Url};
use ft_update_win::http::{plugin_request, FetchError};

const UA: &str = "FinalTools/0.1.0";
const LIMIT: usize = 1 << 20;
/// The patience of the tests whose server answers at once.
const WAIT: Duration = Duration::from_secs(15);

/// One request as the server read it: the head (request line and headers) and the body.
#[derive(Clone, Debug)]
struct Seen {
    head: String,
    body: Vec<u8>,
}

impl Seen {
    fn line(&self) -> &str {
        self.head.lines().next().unwrap_or("")
    }
    fn header(&self, name: &str) -> Option<String> {
        self.head.lines().skip(1).find_map(|l| {
            let (n, v) = l.split_once(':')?;
            n.trim().eq_ignore_ascii_case(name).then(|| v.trim().to_string())
        })
    }
}

/// What the server does with each connection, given the request it read.
type Reply = Arc<dyn Fn(&Seen, &mut TcpStream) + Send + Sync>;

struct Server {
    port: u16,
    seen: Arc<Mutex<Vec<Seen>>>,
    connections: Arc<AtomicUsize>,
}

impl Server {
    fn start(reply: Reply) -> Server {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a loopback port");
        let port = listener.local_addr().unwrap().port();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let connections = Arc::new(AtomicUsize::new(0));
        let (s, c) = (seen.clone(), connections.clone());
        thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { break };
                c.fetch_add(1, Ordering::SeqCst);
                let (s, reply) = (s.clone(), reply.clone());
                thread::spawn(move || {
                    if let Some(req) = read_request(&mut stream) {
                        s.lock().unwrap().push(req.clone());
                        reply(&req, &mut stream);
                    }
                });
            }
        });
        Server { port, seen, connections }
    }

    fn url(&self, path: &str) -> Url {
        parse(&format!("http://127.0.0.1:{}{path}", self.port)).expect("a loopback address")
    }

    fn seen(&self) -> Vec<Seen> {
        self.seen.lock().unwrap().clone()
    }
}

fn read_request(stream: &mut TcpStream) -> Option<Seen> {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    let mut data = Vec::new();
    let mut buf = [0u8; 4096];
    let end = loop {
        if let Some(i) = data.windows(4).position(|w| w == b"\r\n\r\n") {
            break i + 4;
        }
        let n = stream.read(&mut buf).ok()?;
        if n == 0 {
            return None;
        }
        data.extend_from_slice(&buf[..n]);
    };
    let head = String::from_utf8_lossy(&data[..end]).to_string();
    let mut seen = Seen { head, body: data[end..].to_vec() };
    let want: usize = seen.header("content-length").and_then(|v| v.parse().ok()).unwrap_or(0);
    while seen.body.len() < want {
        let n = stream.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        seen.body.extend_from_slice(&buf[..n]);
    }
    Some(seen)
}

fn answer(stream: &mut TcpStream, status: &str, headers: &[(&str, &str)], body: &[u8]) {
    let mut out = format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n", body.len());
    for (n, v) in headers {
        out.push_str(&format!("{n}: {v}\r\n"));
    }
    out.push_str("\r\n");
    let _ = stream.write_all(out.as_bytes());
    let _ = stream.write_all(body);
    let _ = stream.flush();
}

fn header(name: &str, value: &str) -> Header {
    Header { name: name.into(), value: value.into() }
}

fn never() -> impl Fn() -> bool {
    || false
}

/// An answer is kept up to `limit` bytes.
fn upto(limit: usize) -> impl Fn(usize) -> bool {
    move |total| total <= limit
}

#[test]
fn a_post_goes_with_its_headers_and_body_and_the_answer_comes_back_whole() {
    let server = Server::start(Arc::new(|req: &Seen, s: &mut TcpStream| {
        let got = format!("{}", req.body.len());
        answer(s, "201 Created", &[("X-Got", &got), ("Set-Cookie", "id=1"), ("Location", "https://api.example.com/out/7")], b"{\"ok\":true}");
    }));
    let body = vec![7u8; 200_000];
    let r = plugin_request(&server.url("/shrink?level=2"), Method::Post, &[header("Authorization", "Basic a2V5"), header("X-Kind", "png")], &body, UA, WAIT, &upto(LIMIT), &never())
        .expect("an answer");
    assert_eq!(r.status, 201);
    assert_eq!(r.body, b"{\"ok\":true}");
    let has = |n: &str, v: &str| r.headers.iter().any(|h| h.name.eq_ignore_ascii_case(n) && h.value == v);
    assert!(has("X-Got", "200000"), "the response's headers: {:?}", r.headers);
    assert!(has("Location", "https://api.example.com/out/7"));
    let seen = server.seen();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].line(), "POST /shrink?level=2 HTTP/1.1");
    assert_eq!(seen[0].header("authorization").as_deref(), Some("Basic a2V5"), "the plug-in's own header goes as it is");
    assert_eq!(seen[0].header("x-kind").as_deref(), Some("png"));
    assert_eq!(seen[0].header("user-agent").as_deref(), Some(UA));
    assert_eq!(seen[0].body, body, "the body arrives whole, sent in rounds");

    // A second request: the cookie the server set is not sent back.
    plugin_request(&server.url("/again"), Method::Get, &[], &[], UA, WAIT, &upto(LIMIT), &never()).expect("an answer");
    let seen = server.seen();
    assert_eq!(seen[1].line(), "GET /again HTTP/1.1");
    assert_eq!(seen[1].header("cookie"), None, "no cookie goes with a plug-in's request");
    assert_eq!(seen[1].header("content-length").unwrap_or_else(|| "0".into()), "0");
}

#[test]
fn a_redirect_comes_back_as_it_is_and_is_not_followed() {
    let server = Server::start(Arc::new(|req: &Seen, s: &mut TcpStream| {
        if req.line().starts_with("GET /from ") {
            answer(s, "302 Found", &[("Location", "/to")], b"");
        } else {
            answer(s, "200 OK", &[], b"followed");
        }
    }));
    let r = plugin_request(&server.url("/from"), Method::Get, &[], &[], UA, WAIT, &upto(LIMIT), &never()).expect("an answer");
    assert_eq!(r.status, 302);
    assert!(r.headers.iter().any(|h| h.name.eq_ignore_ascii_case("location") && h.value == "/to"));
    thread::sleep(Duration::from_millis(300));
    assert_eq!(server.seen().len(), 1, "the new address is not asked for");
    assert_eq!(server.connections.load(Ordering::SeqCst), 1);
}

#[test]
fn an_error_status_comes_back_with_its_body() {
    let server = Server::start(Arc::new(|_: &Seen, s: &mut TcpStream| answer(s, "429 Too Many Requests", &[("Retry-After", "30")], b"slow down")));
    let r = plugin_request(&server.url("/"), Method::Put, &[], b"x", UA, WAIT, &upto(LIMIT), &never()).expect("an answer");
    assert_eq!((r.status, r.body.as_slice()), (429, &b"slow down"[..]));
    assert_eq!(server.seen()[0].line(), "PUT / HTTP/1.1");
}

#[test]
fn a_body_past_the_limit_is_too_large_and_nothing_is_kept() {
    let server = Server::start(Arc::new(|_: &Seen, s: &mut TcpStream| answer(s, "200 OK", &[], &[1u8; 5_000])));
    assert_eq!(plugin_request(&server.url("/big"), Method::Get, &[], &[], UA, WAIT, &upto(4_999), &never()), Err(FetchError::TooLarge));
    let r = plugin_request(&server.url("/big"), Method::Get, &[], &[], UA, WAIT, &upto(5_000), &never()).expect("at the limit");
    assert_eq!(r.body.len(), 5_000);
}

#[test]
fn a_cancelled_request_sends_nothing_and_one_cancelled_on_its_way_stops_reading() {
    let server = Server::start(Arc::new(|_: &Seen, s: &mut TcpStream| answer(s, "200 OK", &[], b"x")));
    assert_eq!(plugin_request(&server.url("/"), Method::Get, &[], &[], UA, WAIT, &upto(LIMIT), &|| true), Err(FetchError::Cancelled));
    thread::sleep(Duration::from_millis(200));
    assert_eq!(server.connections.load(Ordering::SeqCst), 0, "nothing reached the server");

    // A long body sent slowly: the request is cancelled once the answer began, and the server's writes then fail.
    let (began, began_rx) = mpsc::channel::<()>();
    let sent = Arc::new(AtomicUsize::new(0));
    let total = 64 * 1024 * 200;
    let (began, counted) = (Mutex::new(began), sent.clone());
    let slow = Server::start(Arc::new(move |_: &Seen, s: &mut TcpStream| {
        let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {total}\r\nConnection: close\r\n\r\n");
        if s.write_all(head.as_bytes()).is_err() {
            return;
        }
        let chunk = vec![0u8; 64 * 1024];
        for i in 0..200 {
            if s.write_all(&chunk).and_then(|_| s.flush()).is_err() {
                return;
            }
            counted.fetch_add(chunk.len(), Ordering::SeqCst);
            if i == 0 {
                let _ = began.lock().unwrap().send(());
            }
            thread::sleep(Duration::from_millis(25));
        }
    }));
    let cancel = Arc::new(AtomicBool::new(false));
    let flag = cancel.clone();
    let url = slow.url("/slow");
    let request = thread::spawn(move || plugin_request(&url, Method::Get, &[], &[], UA, WAIT, &upto(64 << 20), &|| flag.load(Ordering::SeqCst)));
    began_rx.recv_timeout(Duration::from_secs(20)).expect("the answer began");
    cancel.store(true, Ordering::SeqCst);
    let t = Instant::now();
    assert_eq!(request.join().unwrap(), Err(FetchError::Cancelled));
    assert!(t.elapsed() < Duration::from_secs(5), "ended within a round or two: {:?}", t.elapsed());
    thread::sleep(Duration::from_millis(500));
    assert!(sent.load(Ordering::SeqCst) < total, "the server could not send the whole body: {}", sent.load(Ordering::SeqCst));
}

#[test]
fn no_server_is_a_send_failure() {
    let port = {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    };
    let url = parse(&format!("http://127.0.0.1:{port}/")).unwrap();
    assert!(matches!(plugin_request(&url, Method::Get, &[], &[], UA, WAIT, &upto(LIMIT), &never()), Err(FetchError::Send(_))));
}

/// A server that reads the request and says nothing for `silence`, then answers.
fn silent(silence: Duration) -> Server {
    Server::start(Arc::new(move |_: &Seen, s: &mut TcpStream| {
        thread::sleep(silence);
        answer(s, "200 OK", &[], b"late");
    }))
}

#[test]
fn a_silent_server_is_waited_for_as_long_as_the_request_says() {
    let server = silent(Duration::from_millis(2_500));
    let t = Instant::now();
    let short = plugin_request(&server.url("/"), Method::Post, &[], b"x", UA, Duration::from_millis(500), &upto(LIMIT), &never());
    assert!(matches!(short, Err(FetchError::Receive(_))), "out of patience: {short:?}");
    assert!(t.elapsed() < Duration::from_millis(2_400), "it did not wait for the answer: {:?}", t.elapsed());
    let long = plugin_request(&server.url("/"), Method::Post, &[], b"x", UA, WAIT, &upto(LIMIT), &never()).expect("an answer in time");
    assert_eq!(long.body, b"late");
}

/// A request without a body has the same wait as one with: WinHTTP takes its waiting for the answer for sending.
#[test]
fn a_silent_server_is_waited_for_as_long_without_a_body() {
    let server = silent(Duration::from_millis(1_500));
    let ask = |patience: u64| plugin_request(&server.url("/"), Method::Get, &[], &[], UA, Duration::from_millis(patience), &upto(LIMIT), &never());
    let t = Instant::now();
    let short = ask(500);
    assert!(matches!(short, Err(FetchError::Receive(_))), "out of patience: {short:?}");
    assert!(t.elapsed() < Duration::from_millis(1_400), "it did not wait for the answer: {:?}", t.elapsed());
    assert_eq!(ask(15_000).expect("an answer in time").body, b"late");
}

/// The wait is for the headers whole: sent piece by piece they do not make it longer. Each round of the body has it
/// anew.
#[test]
fn headers_in_pieces_have_one_wait_and_each_part_of_the_body_its_own() {
    let slowly = |parts: &'static [&'static str]| {
        Server::start(Arc::new(move |_: &Seen, s: &mut TcpStream| {
            for part in parts {
                if s.write_all(part.as_bytes()).and_then(|_| s.flush()).is_err() {
                    return;
                }
                thread::sleep(Duration::from_millis(600));
            }
        }))
    };
    let ask = |server: &Server| plugin_request(&server.url("/"), Method::Get, &[], &[], UA, Duration::from_secs(1), &upto(LIMIT), &never());
    let headers = slowly(&["HTTP/1.1 200 OK\r\n", "X-A: 1\r\n", "X-B: 2\r\n", "Content-Length: 0\r\n\r\n"]);
    assert!(matches!(ask(&headers), Err(FetchError::Receive(_))));
    let body = slowly(&["HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\na", "b", "c", "d"]);
    assert_eq!(ask(&body).expect("never silent for a second").body, b"abcd");
}

#[test]
fn a_request_waiting_for_a_silent_server_ends_at_once_when_cancelled() {
    let (closed, closed_rx) = mpsc::channel::<()>();
    let closed = Mutex::new(closed);
    let server = Server::start(Arc::new(move |_: &Seen, s: &mut TcpStream| {
        // Nothing is answered; the read ends when the other side closes the connection.
        let _ = s.set_read_timeout(Some(Duration::from_secs(30)));
        let mut b = [0u8; 1];
        if matches!(s.read(&mut b), Ok(0) | Err(_)) {
            let _ = closed.lock().unwrap().send(());
        }
    }));
    let cancel = Arc::new(AtomicBool::new(false));
    let (flag, url) = (cancel.clone(), server.url("/wait"));
    let request = thread::spawn(move || plugin_request(&url, Method::Post, &[], b"x", UA, Duration::from_secs(300), &upto(LIMIT), &|| flag.load(Ordering::SeqCst)));
    let until = Instant::now() + Duration::from_secs(10);
    while server.seen().is_empty() {
        assert!(Instant::now() < until, "the request reached the server");
        thread::sleep(Duration::from_millis(10));
    }
    cancel.store(true, Ordering::SeqCst);
    let t = Instant::now();
    assert_eq!(request.join().unwrap(), Err(FetchError::Cancelled));
    assert!(t.elapsed() < Duration::from_secs(2), "ended at once: {:?}", t.elapsed());
    closed_rx.recv_timeout(Duration::from_secs(5)).expect("the connection is closed, not left to the server");
}

#[test]
fn many_requests_wait_side_by_side() {
    let server = silent(Duration::from_millis(800));
    let t = Instant::now();
    let all: Vec<_> = (0..8)
        .map(|i| {
            let url = server.url(&format!("/{i}"));
            thread::spawn(move || plugin_request(&url, Method::Post, &[], &[i as u8; 100_000], UA, WAIT, &upto(LIMIT), &never()).map(|r| r.body))
        })
        .collect();
    for request in all {
        assert_eq!(request.join().unwrap(), Ok(b"late".to_vec()));
    }
    assert!(t.elapsed() < Duration::from_millis(800 * 4), "not one after another: {:?}", t.elapsed());
}

/// An upload whose rounds are done as fast as they are asked for still ends once it is cancelled.
#[test]
fn a_cancelled_upload_stops_sending() {
    const TOTAL: usize = 64 << 20;
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = parse(&format!("http://127.0.0.1:{}/up", listener.local_addr().unwrap().port())).unwrap();
    let got = Arc::new(AtomicUsize::new(0));
    let counted = got.clone();
    let server = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut chunk = vec![0u8; 64 * 1024];
        while let Ok(n @ 1..) = stream.read(&mut chunk) {
            counted.fetch_add(n, Ordering::SeqCst);
        }
    });
    let cancelled = || got.load(Ordering::SeqCst) > 1 << 20;
    assert_eq!(plugin_request(&url, Method::Post, &[], &vec![0; TOTAL], UA, WAIT, &upto(LIMIT), &cancelled), Err(FetchError::Cancelled));
    server.join().unwrap();
    assert!(got.load(Ordering::SeqCst) < TOTAL / 2, "the rest was not sent: {}", got.load(Ordering::SeqCst));
}
