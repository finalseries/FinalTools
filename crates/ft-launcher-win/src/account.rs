//! The person's yohaneowo.com account: signing in through the browser, and what is kept of it.
//!
//! The program never sees a password. It waits at a port of 127.0.0.1 ([`Door`]) and opens the site's page in the
//! browser, where the person signs in and allows it; the browser then brings a code to that port, and the program
//! trades it for a token (OAuth's way for desktop programs: RFC 8252, with RFC 7636's proof that the one who trades the
//! code is the one who asked). The token reads the account's name and picture, gets the passes a plug-in sends files with
//! ([`Site::pass`]) and signs itself out. The token, the name, the picture and the plug-ins the person let use the account
//! are kept in one file of the data folder, encrypted for the person's Windows account; neither the token, the code nor a
//! pass is ever logged, and a pass is kept nowhere.
//!
//! Nothing here runs on the thread of the windows, except [`Store`]'s small file.

use std::collections::BTreeMap;
use std::io::{self, Read as _, Write as _};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::{Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

use ft_plugin_core::protocol::{Header, Method};
use ft_plugin_core::url;
use ft_update_core::base64;
use ft_update_win::crypto::{random_u32, sha256};
use ft_update_win::http::plugin_request;
use ft_ui::picture::Picture;
use serde_json::{json, Value};

use crate::backup_disk::move_over;
use crate::sealed::{seal, unseal};
use crate::util::log;

/// The one site there is an account of.
#[cfg(not(feature = "desktop-tests"))]
const SITE: &str = "https://yohaneowo.com";
/// A test build's stand-in for the site: `url`, a tab and a loopback address. Without it a test build reaches nothing.
#[cfg(feature = "desktop-tests")]
pub const TEST_FILE: &str = "account-test.txt";

const MAX_ANSWER: usize = 64 << 10;
const MAX_PICTURE: usize = 1 << 20;
const PATIENCE: Duration = Duration::from_secs(15);
/// How long the person has in the browser.
const OPEN_FOR: Duration = Duration::from_secs(10 * 60);
/// How often the port is looked at meanwhile.
const LOOK: Duration = Duration::from_millis(100);
/// What a browser may take to say what it wants, how long that may be, and how many may be at it: a browser opens
/// connections ahead of need and says nothing on them.
const SAID_WITHIN: Duration = Duration::from_secs(10);
const LONGEST_REQUEST: usize = 16 << 10;
const MOST_VISITORS: usize = 16;
/// The longest a pass may be good for, in seconds.
const LONGEST_PASS: u32 = 60 * 60;
/// The longest name shown, in characters.
const MAX_NAME: usize = 60;

/// Whose account it is, as the site says it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Profile {
    pub name: String,
    /// Another text when the picture is another one; `None` without a picture.
    pub picture: Option<String>,
}

/// What is kept of a sign-in. No `Debug`: the token is a credential.
#[derive(Clone, PartialEq, Eq)]
pub struct Kept {
    token: String,
    pub profile: Profile,
    /// The picture's file, a PNG or a JPEG; empty without one.
    pub picture: Vec<u8>,
    /// The plug-ins the person let use the account, each id with the name it was asked about by. They go with the sign-in.
    pub allowed: BTreeMap<String, String>,
}

/// What came of asking the site for a pass. No `Debug`: a pass is a credential.
pub enum Lent {
    Pass { pass: String, seconds: u32 },
    /// The person allowed this sign-in before it could be used for sending: they are to sign in once more.
    Again,
    /// The site no longer knows the sign-in.
    Gone,
    /// The site gives none now.
    Unavailable,
    Unreachable,
}

impl Kept {
    /// A pass for sending files with this account, from `site`.
    pub fn pass(&self, site: &Site) -> Lent {
        site.pass(&self.token)
    }

    /// Tells `site` to forget this sign-in. False when it did not say it has.
    pub fn sign_out(&self, site: &Site) -> bool {
        site.sign_out(&self.token)
    }
}

/// Why there is no sign-in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// No answer from the site.
    Offline,
    /// The site answered something else than it should.
    Site,
    /// The person chose not to allow it.
    Denied,
    /// Not allowed in time.
    Expired,
    Cancelled,
}

/// How a kept sign-in stands with the site.
pub enum Standing {
    Same,
    Changed(Kept),
    /// The site no longer knows the token: signed out there, or not used for too long.
    Gone,
    /// The site could not be asked.
    Unknown,
}

/// Ends a waiting sign-in at once.
#[derive(Default)]
pub struct Cancel {
    on: Mutex<bool>,
    changed: Condvar,
}

impl Cancel {
    pub fn cancel(&self) {
        *self.on.lock().unwrap_or_else(PoisonError::into_inner) = true;
        self.changed.notify_all();
    }

    pub fn cancelled(&self) -> bool {
        *self.on.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Waits `time`; true as soon as it is cancelled.
    pub(crate) fn wait(&self, time: Duration) -> bool {
        let on = self.on.lock().unwrap_or_else(PoisonError::into_inner);
        *self.changed.wait_timeout_while(on, time, |on| !*on).unwrap_or_else(PoisonError::into_inner).0
    }
}

/// The site, and how the program names itself to it.
#[derive(Clone)]
pub struct Site {
    origin: String,
    user_agent: String,
}

impl Site {
    #[cfg(not(feature = "desktop-tests"))]
    pub fn new(_data_dir: &Path, user_agent: String) -> Option<Site> {
        Some(Site { origin: SITE.to_string(), user_agent })
    }

    #[cfg(feature = "desktop-tests")]
    pub fn new(data_dir: &Path, user_agent: String) -> Option<Site> {
        let text = std::fs::read_to_string(data_dir.join(TEST_FILE)).ok()?;
        let origin = text.trim().strip_prefix("url\t")?.to_string();
        let host = url::parse(&origin)?.host;
        (host == "localhost" || host == "127.0.0.1").then_some(Site { origin, user_agent })
    }

    /// Waits for the browser from now on. `device` is what the site calls this computer to the person.
    pub fn open_door(&self, device: &str) -> io::Result<Door> {
        let random = || secret_of_32_bytes().ok_or_else(|| io::Error::other("no random numbers"));
        let (verifier, state) = (random()?, random()?);
        let challenge = url_safe(&sha256(verifier.as_bytes()).ok_or_else(|| io::Error::other("no hash"))?);
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        listener.set_nonblocking(true)?;
        let port = listener.local_addr()?.port();
        let page = format!("{}/app-login?app=finaltools&device={}&port={port}&state={state}&challenge={challenge}", self.origin, encoded(device));
        Ok(Door { listener, verifier, state, page })
    }

    /// Where the browser goes from the port, to say how it ended.
    fn ended_page(&self, how: &str) -> String {
        format!("{}/app-login?done={how}", self.origin)
    }

    pub fn settings_page(&self) -> String {
        format!("{}/settings", self.origin)
    }

    fn ask(&self, method: Method, path: &str, token: Option<&str>, body: Option<&Value>, longest: usize) -> Result<(u16, Vec<u8>), Why> {
        let target = url::parse(&format!("{}/api/app-login/{path}", self.origin)).ok_or(Why::Site)?;
        let mut headers = Vec::new();
        if let Some(token) = token {
            headers.push(Header { name: "Authorization".into(), value: format!("Bearer {token}") });
        }
        if body.is_some() {
            headers.push(Header { name: "Content-Type".into(), value: "application/json".into() });
        }
        let body = body.map(|b| b.to_string().into_bytes()).unwrap_or_default();
        match plugin_request(&target, method, &headers, &body, &self.user_agent, PATIENCE, &|size| size <= longest, &|| false) {
            Ok(r) => Ok((r.status, r.body)),
            Err(e) => {
                log(&format!("account: no answer to {path} ({e:?})"));
                Err(Why::Offline)
            }
        }
    }

    /// Signs in with what the browser brings to `door`. On a thread of its own: the person takes their time.
    pub fn sign_in(&self, door: &Door, cancel: &Cancel) -> Result<Kept, Why> {
        let (mut browser, code) = door.wait(cancel, OPEN_FOR)?;
        let mut end = |how: &str| answer(&mut browser, &format!("302 Found\r\nLocation: {}", self.ended_page(how)));
        let Some(code) = code else {
            end("denied");
            return Err(Why::Denied);
        };
        // Not ended by a cancel: the site gives the token once, and one that came must be signed out, not lost.
        let answered = self.ask(Method::Post, "token", None, Some(&json!({ "code": code, "verifier": door.verifier })), MAX_ANSWER);
        let got = match answered {
            Ok((200, answer)) => token_and_profile(&answer).ok_or(Why::Site),
            Ok((status, _)) => {
                log(&format!("account: the site gave no token ({status})"));
                Err(Why::Site)
            }
            Err(why) => Err(why),
        };
        let (token, profile) = got.inspect_err(|_| end("failed"))?;
        if cancel.cancelled() {
            end("failed");
            self.sign_out(&token);
            return Err(Why::Cancelled);
        }
        end("ok");
        let picture = if profile.picture.is_some() { self.picture(&token).unwrap_or_default() } else { Vec::new() };
        Ok(Kept { token, profile, picture, allowed: BTreeMap::new() })
    }

    /// Asks the site whose token it is now, and for the picture when it is another one or never came.
    pub fn look_again(&self, kept: &Kept) -> Standing {
        let mut profile = match self.ask(Method::Get, "me", Some(&kept.token), None, MAX_ANSWER) {
            Ok((200, answer)) => match serde_json::from_slice(&answer).ok().as_ref().and_then(profile) {
                Some(p) => p,
                None => return Standing::Unknown,
            },
            Ok((401, _)) => return Standing::Gone,
            _ => return Standing::Unknown,
        };
        let picture = match &profile.picture {
            None => Vec::new(),
            Some(_) if profile.picture == kept.profile.picture && !kept.picture.is_empty() => kept.picture.clone(),
            // One that does not come now leaves the one there was, by its own name: so the next look asks again.
            Some(_) => self.picture(&kept.token).unwrap_or_else(|| {
                profile.picture = kept.profile.picture.clone();
                kept.picture.clone()
            }),
        };
        let now = Kept { token: kept.token.clone(), profile, picture, allowed: kept.allowed.clone() };
        if now == *kept {
            Standing::Same
        } else {
            Standing::Changed(now)
        }
    }

    /// Tells the site to forget the token. False when it did not say it has.
    fn sign_out(&self, token: &str) -> bool {
        // A token the site does not know is one it has forgotten.
        matches!(self.ask(Method::Post, "sign-out", Some(token), None, MAX_ANSWER), Ok((200 | 401, _)))
    }

    fn pass(&self, token: &str) -> Lent {
        let (status, answer) = match self.ask(Method::Post, "send", Some(token), None, MAX_ANSWER) {
            Ok(got) => got,
            Err(_) => return Lent::Unreachable,
        };
        let said = serde_json::from_slice::<Value>(&answer).unwrap_or_default();
        match status {
            200 => {
                let seconds = said["seconds"].as_u64().and_then(|s| u32::try_from(s).ok()).filter(|s| (1..=LONGEST_PASS).contains(s));
                match (pass(&said["pass"]), seconds) {
                    (Some(pass), Some(seconds)) => return Lent::Pass { pass, seconds },
                    _ => log("account: the site's pass is not one"),
                }
            }
            401 => return Lent::Gone,
            403 if said["error"] == "signInAgain" => return Lent::Again,
            _ => log(&format!("account: the site gave no pass ({status})")),
        }
        Lent::Unavailable
    }

    /// The picture, when what came can be shown as one.
    fn picture(&self, token: &str) -> Option<Vec<u8>> {
        match self.ask(Method::Get, "avatar", Some(token), None, MAX_PICTURE) {
            Ok((200, bytes)) if Picture::from_sent(&bytes).is_some() => Some(bytes),
            _ => None,
        }
    }
}

/// The port this program waits at for the browser, and what only this program knows of the sign-in.
pub struct Door {
    listener: TcpListener,
    /// Shown to the site only with the code: who has the code alone has nothing.
    verifier: String,
    /// Comes back with the answer: one without it is not the answer to this sign-in.
    state: String,
    /// The site's page that asks the person.
    pub page: String,
}

struct Visitor {
    stream: TcpStream,
    said: Vec<u8>,
    since: Instant,
}

impl Door {
    /// The browser that brings this sign-in's answer, still waiting for its own, and the code; `None` when the person
    /// did not allow it. Whoever else comes to the port is sent away.
    fn wait(&self, cancel: &Cancel, time: Duration) -> Result<(TcpStream, Option<String>), Why> {
        let end = Instant::now() + time;
        let mut visitors: Vec<Visitor> = Vec::new();
        loop {
            if cancel.wait(LOOK) {
                return Err(Why::Cancelled);
            }
            if Instant::now() >= end {
                return Err(Why::Expired);
            }
            while let Ok((stream, _)) = self.listener.accept() {
                if visitors.len() == MOST_VISITORS {
                    visitors.remove(0);
                }
                if stream.set_nonblocking(true).is_ok() {
                    visitors.push(Visitor { stream, said: Vec::new(), since: Instant::now() });
                }
            }
            for mut v in std::mem::take(&mut visitors) {
                match v.listen() {
                    None => visitors.push(v),
                    Some(false) => {}
                    Some(true) => match self.answer_in(&v.said) {
                        Some(code) => return Ok((v.stream, code)),
                        None => answer(&mut v.stream, "404 Not Found"),
                    },
                }
            }
        }
    }

    /// What a request brings: the code, or `None` inside for a refusal; `None` when it is not this sign-in's answer.
    fn answer_in(&self, request: &[u8]) -> Option<Option<String>> {
        let line = std::str::from_utf8(request).ok()?.lines().next()?;
        let query = line.strip_prefix("GET /?")?.split(' ').next()?;
        let of = |name: &str| query.split('&').find_map(|p| p.strip_prefix(name)?.strip_prefix('='));
        if of("state") != Some(&self.state) {
            return None;
        }
        match of("code") {
            Some(code) => secret(&Value::from(code)).map(Some),
            None => of("error").map(|_| None),
        }
    }
}

impl Visitor {
    /// Reads what came. True once the request is whole, false when none will be.
    fn listen(&mut self) -> Option<bool> {
        let mut part = [0u8; 4096];
        loop {
            match self.stream.read(&mut part) {
                Ok(0) => return Some(false),
                Ok(n) => self.said.extend_from_slice(&part[..n]),
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => return (self.since.elapsed() > SAID_WITHIN).then_some(false),
                Err(_) => return Some(false),
            }
            if self.said.windows(4).any(|w| w == b"\r\n\r\n") {
                return Some(true);
            }
            if self.said.len() > LONGEST_REQUEST {
                return Some(false);
            }
        }
    }
}

/// Answers a browser with `status`, further headers among it, and is done with it. One that is gone misses nothing.
fn answer(browser: &mut TcpStream, status: &str) {
    let _ = browser.set_nonblocking(false);
    let _ = browser.set_write_timeout(Some(Duration::from_secs(2)));
    let _ = browser.write_all(format!("HTTP/1.1 {status}\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").as_bytes());
    let _ = browser.shutdown(std::net::Shutdown::Write);
}

pub(crate) fn secret_of_32_bytes() -> Option<String> {
    let mut bytes = Vec::with_capacity(32);
    for _ in 0..8 {
        bytes.extend_from_slice(&random_u32()?.to_ne_bytes());
    }
    Some(url_safe(&bytes))
}

/// Base64 for an address (RFC 4648, section 5), with no `=` after it.
pub(crate) fn url_safe(bytes: &[u8]) -> String {
    base64::encode(bytes).trim_end_matches('=').replace('+', "-").replace('/', "_")
}

/// `text` as a value in an address's query.
fn encoded(text: &str) -> String {
    text.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { char::from(b).to_string() } else { format!("%{b:02X}") }).collect()
}

/// A credential as the site makes them: it goes into a header or back to the site as it is.
fn secret(v: &Value) -> Option<String> {
    pass(v).filter(|s| !s.contains('.'))
}

/// A pass as the site makes them, for a header too: a credential in parts, with a dot between two.
fn pass(v: &Value) -> Option<String> {
    v.as_str().filter(|s| (16..=256).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b))).map(str::to_string)
}

fn token_and_profile(answer: &[u8]) -> Option<(String, Profile)> {
    let v: Value = serde_json::from_slice(answer).ok()?;
    Some((secret(&v["token"])?, profile(&v["account"])?))
}

fn profile(v: &Value) -> Option<Profile> {
    // One line, whatever the person called themselves there.
    let name: String = v["name"].as_str()?.split(|c: char| c.is_whitespace() || c.is_control()).filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" ");
    let picture = match &v["avatar"] {
        Value::Null => None,
        v => Some(v.as_str().filter(|s| s.len() <= 64)?.to_string()),
    };
    Some(Profile { name: name.chars().take(MAX_NAME).collect(), picture })
}

/// This computer's name, which the site shows the person beside the question.
pub fn device() -> String {
    std::env::var("COMPUTERNAME").unwrap_or_default()
}

/// The file the sign-in is kept in.
#[derive(Clone)]
pub struct Store(PathBuf);

impl Store {
    pub fn new(data_dir: &Path) -> Store {
        Store(data_dir.join("account.bin"))
    }

    /// Mixed into the encryption, so another of the program's files does not open as this one.
    const PURPOSE: &'static str = "finaltools:account";

    pub fn load(&self) -> Option<Kept> {
        let sealed = match std::fs::read(&self.0) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return None,
            Err(e) => {
                log(&format!("account: the kept sign-in could not be read ({e})"));
                return None;
            }
        };
        let kept = unseal(&sealed, Store::PURPOSE).ok().as_deref().and_then(decode);
        if kept.is_none() {
            log("account: the kept sign-in does not open: signed out");
        }
        kept
    }

    /// Whole or not at all: written beside, then moved into its place.
    pub fn save(&self, kept: &Kept) -> io::Result<()> {
        let sealed = seal(&encode(kept), Store::PURPOSE).map_err(|e| io::Error::other(e.message()))?;
        let temp = self.temp();
        let done = std::fs::File::create(&temp).and_then(|mut f| f.write_all(&sealed).and_then(|()| f.sync_all())).and_then(|()| move_over(&temp, &self.0));
        if done.is_err() {
            let _ = std::fs::remove_file(&temp);
        }
        done
    }

    pub fn forget(&self) -> io::Result<()> {
        let gone = |file: &Path| match std::fs::remove_file(file) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        };
        gone(&self.temp()).and(gone(&self.0))
    }

    fn temp(&self) -> PathBuf {
        self.0.with_extension("tmp")
    }
}

/// The length of the first part in four bytes, that part (the token, the profile and the plug-ins allowed), the picture.
fn encode(kept: &Kept) -> Vec<u8> {
    let head = json!({ "token": kept.token, "account": { "name": kept.profile.name, "avatar": kept.profile.picture }, "allowed": kept.allowed }).to_string();
    let mut out = (head.len() as u32).to_le_bytes().to_vec();
    out.extend_from_slice(head.as_bytes());
    out.extend_from_slice(&kept.picture);
    out
}

fn decode(plain: &[u8]) -> Option<Kept> {
    let (len, rest) = plain.split_first_chunk::<4>()?;
    let (head, picture) = rest.split_at_checked(u32::from_le_bytes(*len) as usize)?;
    let v: Value = serde_json::from_slice(head).ok()?;
    // None were asked about in a sign-in from before there were any.
    let allowed = serde_json::from_value(v["allowed"].clone()).unwrap_or_default();
    Some(Kept { token: secret(&v["token"])?, profile: profile(&v["account"])?, picture: picture.to_vec(), allowed })
}

#[cfg(test)]
impl Site {
    /// One that answers nothing.
    pub(crate) fn for_tests() -> Option<Site> {
        Some(Site { origin: "http://127.0.0.1:1".into(), user_agent: "test".into() })
    }

    /// One that gives these answers in turn, with the thread that tells what it was asked.
    pub(crate) fn that_answers(all: &[(u16, &str)]) -> (Site, std::thread::JoinHandle<Vec<String>>) {
        tests::site(tests::answers(all))
    }
}

#[cfg(test)]
pub(crate) fn kept_for_tests(name: &str) -> Kept {
    Kept { token: "yat_0123456789abcdef".into(), profile: Profile { name: name.into(), picture: None }, picture: Vec::new(), allowed: BTreeMap::new() }
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader};

    use super::*;

    const TOKEN: &str = "yat_0123456789abcdef";
    const OK: &str = r#"{"token":"yat_0123456789abcdef","account":{"name":"夜羽","avatar":"a1"}}"#;
    const CODE: &str = "yac_0123456789abcdef";

    /// A site that gives `answers` in turn, then goes; what it was asked, each as its first line, its `Authorization`
    /// and its body.
    pub(super) fn site(answers: Vec<(u16, Vec<u8>)>) -> (Site, std::thread::JoinHandle<Vec<String>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let origin = format!("http://{}", listener.local_addr().unwrap());
        let asked = std::thread::spawn(move || {
            let mut asked = Vec::new();
            for (status, body) in answers {
                let (stream, _) = listener.accept().unwrap();
                let mut reader = BufReader::new(stream);
                let (mut first, mut token, mut length) = (String::new(), String::new(), 0);
                reader.read_line(&mut first).unwrap();
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    let Some((name, value)) = line.trim().split_once(": ") else { break };
                    match name.to_ascii_lowercase().as_str() {
                        "authorization" => token = format!(" [{value}]"),
                        "content-length" => length = value.parse().unwrap(),
                        _ => {}
                    }
                }
                let mut sent = vec![0; length];
                reader.read_exact(&mut sent).unwrap();
                asked.push(format!("{}{token} {}", first.trim().trim_end_matches(" HTTP/1.1"), String::from_utf8(sent).unwrap()));
                let mut stream = reader.into_inner();
                stream.write_all(format!("HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).as_bytes()).unwrap();
                stream.write_all(&body).unwrap();
            }
            asked
        });
        (Site { origin, user_agent: "test".into() }, asked)
    }

    pub(super) fn answers(all: &[(u16, &str)]) -> Vec<(u16, Vec<u8>)> {
        all.iter().map(|(s, b)| (*s, b.as_bytes().to_vec())).collect()
    }

    fn value(address: &str, name: &str) -> String {
        address.split(['?', '&']).find_map(|p| p.strip_prefix(name)?.strip_prefix('=')).unwrap().to_string()
    }

    fn connect(door: &Door) -> TcpStream {
        TcpStream::connect(("127.0.0.1", value(&door.page, "port").parse().unwrap())).unwrap()
    }

    /// Ends the wait of a test that failed: its thread would hold the test for as long as a person has.
    struct Ends<'a>(&'a Cancel);

    impl Drop for Ends<'_> {
        fn drop(&mut self) {
            self.0.cancel();
        }
    }

    /// A picture of one dot, a BMP file.
    fn dot(blue: u8) -> Vec<u8> {
        let mut all = b"BM".to_vec();
        for v in [58u32, 0, 54, 40, 1, 1, 1 | 24 << 16, 0, 4, 0, 0, 0, 0] {
            all.extend(v.to_le_bytes());
        }
        all.extend([blue, 0, 0, 0]);
        all
    }

    /// Goes to the port as the browser does; where it is sent from there, or the status.
    fn visit(mut stream: TcpStream, query: &str) -> String {
        stream.set_read_timeout(Some(Duration::from_secs(30))).unwrap();
        stream.write_all(format!("GET /?{query} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n").as_bytes()).unwrap();
        let mut reader = BufReader::new(stream);
        let mut all = String::new();
        while !all.ends_with("\r\n\r\n") {
            assert_ne!(reader.read_line(&mut all).expect("an answer"), 0, "the whole head: {all}");
        }
        all.lines().find_map(|l| l.strip_prefix("Location: ")).unwrap_or_else(|| all.lines().next().unwrap()).to_string()
    }

    #[test]
    fn the_browser_brings_the_sign_in_back() {
        let (site, asked) = site(vec![(200, OK.into()), (200, dot(1))]);
        let door = site.open_door("桌机 1").unwrap();
        assert!(door.page.starts_with(&format!("{}/app-login?app=finaltools&device=%E6%A1%8C%E6%9C%BA%201&port=", site.origin)), "{}", door.page);
        let (challenge, state) = (value(&door.page, "challenge"), value(&door.page, "state"));
        assert_eq!((challenge.len(), state.len(), door.verifier.len()), (43, 43, 43));
        assert_eq!(challenge, url_safe(&sha256(door.verifier.as_bytes()).unwrap()));
        assert!(!door.page.contains(&door.verifier), "the secret stays here");
        let cancel = Cancel::default();
        std::thread::scope(|s| {
            let _ends = Ends(&cancel);
            let signing = s.spawn(|| site.sign_in(&door, &cancel));
            // One that says nothing, as a browser opens them, and ones that are not the answer: none is in its way.
            let _silent = connect(&door);
            assert_eq!(visit(connect(&door), "code=yac_0123456789abcdef&state=another"), "HTTP/1.1 404 Not Found");
            assert_eq!(visit(connect(&door), &format!("state={state}")), "HTTP/1.1 404 Not Found");
            assert_eq!(visit(connect(&door), &format!("code={CODE}&state={state}")), format!("{}/app-login?done=ok", site.origin));
            let Ok(kept) = signing.join().unwrap() else { panic!("not signed in") };
            assert_eq!((kept.token.as_str(), kept.profile.name.as_str(), kept.picture.as_slice()), (TOKEN, "夜羽", &dot(1)[..]));
        });
        let asked = asked.join().unwrap();
        assert_eq!(asked[0], format!(r#"POST /api/app-login/token {{"code":"{CODE}","verifier":"{}"}}"#, door.verifier));
        assert_eq!(asked[1], format!("GET /api/app-login/avatar [Bearer {TOKEN}] "));
    }

    #[test]
    fn every_other_end_gives_no_sign_in_and_the_browser_says_so() {
        for (all, brought, why, done) in [
            (vec![], "error=denied", Why::Denied, "denied"),
            (vec![(400, "{}")], "code=yac_0123456789abcdef", Why::Site, "failed"),
            (vec![(200, "<html>")], "code=yac_0123456789abcdef", Why::Site, "failed"),
        ] {
            let (site, asked) = site(answers(&all));
            let door = site.open_door("").unwrap();
            let cancel = Cancel::default();
            std::thread::scope(|s| {
                let _ends = Ends(&cancel);
                let signing = s.spawn(|| site.sign_in(&door, &cancel));
                assert_eq!(visit(connect(&door), &format!("{brought}&state={}", door.state)), format!("{}/app-login?done={done}", site.origin));
                assert_eq!(signing.join().unwrap().err(), Some(why));
            });
            asked.join().unwrap();
        }
        // Nobody listens there.
        let nobody = Site { origin: "http://127.0.0.1:1".into(), user_agent: "test".into() };
        let door = nobody.open_door("").unwrap();
        let cancel = Cancel::default();
        std::thread::scope(|s| {
            let _ends = Ends(&cancel);
            let signing = s.spawn(|| nobody.sign_in(&door, &cancel));
            visit(connect(&door), &format!("code={CODE}&state={}", door.state));
            assert_eq!(signing.join().unwrap().err(), Some(Why::Offline));
        });
    }

    #[test]
    fn the_wait_ends_by_a_cancel_or_its_time() {
        let nobody = Site { origin: "http://127.0.0.1:1".into(), user_agent: "test".into() };
        let door = nobody.open_door("").unwrap();
        assert_eq!(door.wait(&Cancel::default(), Duration::from_millis(150)).err(), Some(Why::Expired));
        let cancel = Cancel::default();
        std::thread::scope(|s| {
            let signing = s.spawn(|| nobody.sign_in(&door, &cancel));
            cancel.cancel();
            assert_eq!(signing.join().unwrap().err(), Some(Why::Cancelled));
        });
        let port = value(&door.page, "port").parse::<u16>().unwrap();
        drop(door);
        assert!(TcpStream::connect_timeout(&(Ipv4Addr::LOCALHOST, port).into(), Duration::from_millis(500)).is_err(), "nothing waits after");
    }

    #[test]
    fn what_the_site_says_is_checked() {
        assert!(secret(&json!("yat_0123456789\r\nX: y")).is_none() && secret(&json!("short")).is_none());
        let p = profile(&json!({ "name": format!("  a\n\tb {}", "字".repeat(90)), "avatar": null })).unwrap();
        assert!(p.name.starts_with("a b 字") && p.name.chars().count() == MAX_NAME);
        assert!(profile(&json!({ "avatar": null })).is_none());
    }

    #[test]
    fn a_look_again_follows_the_site() {
        let me = |name: &str, avatar: &str| format!(r#"{{"name":"{name}","avatar":{avatar}}}"#);
        let kept = Kept { token: TOKEN.into(), profile: Profile { name: "夜羽".into(), picture: Some("a1".into()) }, picture: b"old".to_vec(), allowed: BTreeMap::new() };
        let (site_, asked) = site(vec![
            (200, me("夜羽", r#""a1""#).into()),
            (200, me("夜羽", r#""a2""#).into()),
            (200, dot(2)),
            (200, me("新名", r#""a2""#).into()),
            (404, vec![]),
            (200, me("夜羽", r#""a2""#).into()),
            (200, b"no picture".to_vec()),
            (200, me("夜羽", "null").into()),
            (503, vec![]),
            (401, vec![]),
        ]);
        assert!(matches!(site_.look_again(&kept), Standing::Same));
        let Standing::Changed(k) = site_.look_again(&kept) else { panic!("another picture") };
        assert_eq!(k.picture, dot(2));
        let Standing::Changed(k) = site_.look_again(&kept) else { panic!("another name") };
        assert_eq!((k.profile.name.as_str(), k.picture.as_slice()), ("新名", &b"old"[..]), "a picture that did not come leaves the old one");
        assert_eq!(k.profile.picture.as_deref(), Some("a1"), "and is asked for again");
        assert!(matches!(site_.look_again(&kept), Standing::Same), "nor does one that cannot be shown take its place");
        let Standing::Changed(k) = site_.look_again(&kept) else { panic!("no picture any more") };
        assert!(k.picture.is_empty());
        assert!(matches!(site_.look_again(&kept), Standing::Unknown), "a busy site signs nobody out");
        assert!(matches!(site_.look_again(&kept), Standing::Gone));
        asked.join().unwrap();
    }

    #[test]
    fn a_sign_out_tells_the_site() {
        let (site, asked) = site(answers(&[(200, "{}"), (401, "{}"), (503, "")]));
        assert_eq!([(); 3].map(|()| site.sign_out(TOKEN)), [true, true, false]);
        assert_eq!(asked.join().unwrap()[0], format!("POST /api/app-login/sign-out [Bearer {TOKEN}] "));
    }

    #[test]
    fn a_pass_is_the_sites_and_every_other_answer_says_why_there_is_none() {
        const PASS: &str = "ysp_0123-abc.1798761600.0123456789_abcdef";
        let given = |pass: &str, seconds: &str| format!(r#"{{"pass":"{pass}","seconds":{seconds}}}"#);
        let (good, long, odd) = (given(PASS, "3600"), given(PASS, "3601"), given("a\r\nb: 0123456789abcdef", "60"));
        let (site, asked) = site(answers(&[
            (200, &good),
            (403, r#"{"error":"signInAgain"}"#),
            (403, "{}"),
            (401, r#"{"error":"signedOut"}"#),
            (404, "<html>"),
            (200, &long),
            (200, &odd),
            (200, "<html>"),
        ]));
        let got: Vec<String> = (0..8)
            .map(|_| match site.pass(TOKEN) {
                Lent::Pass { pass, seconds } => format!("{pass} {seconds}"),
                Lent::Again => "again".into(),
                Lent::Gone => "gone".into(),
                Lent::Unavailable => "-".into(),
                Lent::Unreachable => "unreachable".into(),
            })
            .collect();
        assert_eq!(got, [&format!("{PASS} 3600"), "again", "-", "gone", "-", "-", "-", "-"]);
        assert_eq!(asked.join().unwrap()[0], format!("POST /api/app-login/send [Bearer {TOKEN}] "));
        assert!(matches!(Site::for_tests().unwrap().pass(TOKEN), Lent::Unreachable));
    }

    #[test]
    fn a_sign_in_kept_before_plug_ins_could_use_it_has_none_allowed() {
        let head = format!(r#"{{"token":"{TOKEN}","account":{{"name":"夜羽","avatar":null}}}}"#);
        let mut plain = (head.len() as u32).to_le_bytes().to_vec();
        plain.extend_from_slice(head.as_bytes());
        assert!(decode(&plain) == Some(kept_for_tests("夜羽")));
    }

    #[test]
    fn the_sign_in_is_kept_unreadable_and_goes_whole() {
        let dir = std::env::temp_dir().join(format!("ft-account-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::new(&dir);
        assert!(store.load().is_none());
        let allowed = BTreeMap::from([("echo".to_string(), "Echo".to_string())]);
        let kept = Kept { token: TOKEN.into(), profile: Profile { name: "夜羽".into(), picture: Some("a1".into()) }, picture: vec![7; 5000], allowed };
        store.save(&kept).unwrap();
        assert!(store.load() == Some(kept));
        let raw = std::fs::read(dir.join("account.bin")).unwrap();
        assert!(!raw.windows(TOKEN.len()).any(|w| w == TOKEN.as_bytes()));
        std::fs::write(dir.join("account.bin"), &raw[..raw.len() / 2]).unwrap();
        assert!(store.load().is_none(), "a damaged file is no sign-in");
        store.forget().unwrap();
        store.forget().unwrap();
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
