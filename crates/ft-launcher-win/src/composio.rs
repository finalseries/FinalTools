//! Composio (<https://docs.composio.dev>), through which the apps of 应用 reach the person's services
//! (`docs/08-plugins/apps.md`): signing in to it in the browser, connecting a service, and calling a plug-in's tools.
//!
//! The program never sees a password, and no plug-in sees the key. The person signs in on Composio's page; the program asks
//! until it is told the key, which is given once, to the one that has the secret this sign-in began with (RFC 7636's
//! proof). The key and what belongs to it are kept in one file of the data folder, encrypted for the person's Windows
//! account; neither the key nor the secret is ever logged, nor what a tool is asked or gives.
//!
//! Everything here that asks Composio waits for it, and is not for the thread of the windows; [`Apps::state`] and the others
//! that only look are.

use std::collections::BTreeMap;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use ft_plugin_core::manifest::{self, App};
use ft_plugin_core::protocol::{AppState, Header, Method, ToolOutcome};
use ft_plugin_core::url;
use ft_update_win::crypto::sha256;
use ft_update_win::http::{plugin_request, FetchError};
use serde_json::{json, Value};

use crate::account::{secret_of_32_bytes, url_safe, Cancel};
use crate::backup_disk::move_over;
use crate::sealed::{seal, unseal};
use crate::util::log;

#[cfg(not(feature = "desktop-tests"))]
const API: &str = "https://backend.composio.dev/api/v3.1";
/// Where the person signs in and agrees that this program gets a key.
const SIGN_IN: &str = "https://dashboard.composio.dev/?cliKey=";
/// A test build's stand-in for Composio: `url`, a tab and a loopback address. Without it a test build reaches nothing.
#[cfg(feature = "desktop-tests")]
pub const TEST_FILE: &str = "composio-test.txt";

const MAX_ANSWER: usize = 1 << 20;
const PATIENCE: Duration = Duration::from_secs(20);
/// How long a tool may take: it waits for the service behind it.
const TOOL_PATIENCE: Duration = Duration::from_secs(90);
/// How long the person has in the browser, and how often it is asked meanwhile whether they are done.
const OPEN_FOR: Duration = Duration::from_secs(10 * 60);
const LOOK: Duration = Duration::from_secs(3);
/// So many looks in a row without an answer end the wait: the network is gone, not slow.
const MOST_MISSES: u32 = 10;
/// The longest project name and the longest words of a service that are shown, in characters.
const MAX_NAME: usize = 64;
const MAX_SAID: usize = 300;

/// Why something did not come about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// No answer.
    Offline,
    /// Composio answered something else than it should.
    Site,
    /// It takes no more calls for now, or this month.
    Busy,
    /// Not signed in, or not any more.
    Out,
    /// The service was not allowed.
    Denied,
    /// Not done in time.
    Expired,
    Cancelled,
}

/// What a sign-out left behind.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignedOut {
    /// False: the sign-in is still in the file.
    pub forgotten: bool,
    /// The services Composio may still have access to: it knew the key no more when they were to be disconnected.
    pub unsure: Vec<String>,
}

/// The page the person goes on with in the browser.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Page {
    pub url: String,
    /// Stands on the page too, so that the person can tell it is theirs; none on a service's.
    pub code: Option<String>,
}

/// What is kept. No `Debug`: the key is a credential.
#[derive(Clone, Default, PartialEq)]
struct Kept {
    key: Option<String>,
    /// The project the key is for, as the person sees it on Composio's page. It stays after a sign-out: the next time that
    /// page asks for one, the person is told which it was.
    project: Option<String>,
    /// By the service's name.
    connections: BTreeMap<String, Connection>,
}

#[derive(Clone, Default, PartialEq)]
struct Connection {
    /// Composio's name for it.
    account: String,
    /// The session tools are called in, and the tools it has.
    session: Option<(String, Vec<String>)>,
}

/// Where Composio is, and how the program names itself to it.
#[derive(Clone)]
struct Site {
    api: String,
    user_agent: String,
    look: Duration,
}

/// The status and what came with it.
type Answer = Result<(u16, Value), Why>;

impl Site {
    #[cfg(not(feature = "desktop-tests"))]
    fn new(_data_dir: &Path, user_agent: String) -> Option<Site> {
        Some(Site { api: API.to_string(), user_agent, look: LOOK })
    }

    #[cfg(feature = "desktop-tests")]
    fn new(data_dir: &Path, user_agent: String) -> Option<Site> {
        let text = std::fs::read_to_string(data_dir.join(TEST_FILE)).ok()?;
        let api = text.trim().strip_prefix("url\t")?.to_string();
        let host = url::parse(&api)?.host;
        (host == "localhost" || host == "127.0.0.1").then_some(Site { api, user_agent, look: LOOK })
    }

    /// `path` is not logged with what may be secret in it: `what` is.
    #[allow(clippy::too_many_arguments)]
    fn send(&self, what: &str, path: &str, proof: Option<Header>, body: Option<Vec<u8>>, patience: Duration, keep: &dyn Fn(usize) -> bool, cancelled: &dyn Fn() -> bool) -> Result<(u16, Vec<u8>), FetchError> {
        let target = url::parse(&format!("{}{path}", self.api)).ok_or(FetchError::Url)?;
        let mut headers = vec![Header { name: "Accept".into(), value: "application/json".into() }];
        headers.extend(proof);
        let method = if body.is_some() { Method::Post } else { Method::Get };
        if body.is_some() {
            headers.push(Header { name: "Content-Type".into(), value: "application/json".into() });
        }
        plugin_request(&target, method, &headers, &body.unwrap_or_default(), &self.user_agent, patience, keep, cancelled).map(|r| (r.status, r.body)).inspect_err(|e| {
            if *e != FetchError::Cancelled {
                log(&format!("apps: no answer from Composio to {what} ({e:?})"));
            }
        })
    }

    /// One that is not a tool's. What is no JSON is `null`.
    fn ask(&self, what: &str, path: &str, proof: Option<Header>, body: Option<Value>, cancelled: &dyn Fn() -> bool) -> Answer {
        let body = body.map(|b| b.to_string().into_bytes());
        match self.send(what, path, proof, body, PATIENCE, &|size| size <= MAX_ANSWER, cancelled) {
            Ok((status, body)) => {
                if !(200..300).contains(&status) {
                    log(&format!("apps: Composio answered {what} with {status}"));
                }
                Ok((status, serde_json::from_slice(&body).unwrap_or(Value::Null)))
            }
            Err(FetchError::Cancelled) => Err(Why::Cancelled),
            Err(FetchError::TooLarge) => Err(Why::Site),
            Err(_) => Err(Why::Offline),
        }
    }

    fn ask_with(&self, key: &str, what: &str, path: &str, body: Option<Value>, cancelled: &dyn Fn() -> bool) -> Result<Value, Refused> {
        let (status, value) = self.ask(what, path, Some(key_header(key)), body, cancelled).map_err(Refused::NoAnswer)?;
        if (200..300).contains(&status) && value.is_object() {
            Ok(value)
        } else {
            Err(Refused::Status(status))
        }
    }

    /// A key for the person, once they signed in on the page `show` is given.
    fn sign_in(&self, show: &dyn Fn(Page), cancel: &Cancel) -> Result<String, Why> {
        let cancelled = || cancel.cancelled();
        let verifier = secret_of_32_bytes().ok_or(Why::Site)?;
        let challenge = url_safe(&sha256(verifier.as_bytes()).ok_or(Why::Site)?);
        let body = json!({ "scope": "project", "source": "FinalTools", "code_challenge": challenge, "code_challenge_method": "S256" });
        let (_, begun) = self.ask("a sign-in", "/cli/create-session", None, Some(body), &cancelled)?;
        // Without the proof the key would be given to anybody who knows the sign-in's name, which goes through the browser.
        let bound = begun["code_challenge_method"] == "S256";
        let (Some(login), Some(code), true) = (name(&begun["id"]), name(&begun["code"]), bound) else { return Err(Why::Site) };
        show(Page { url: format!("{SIGN_IN}{login}"), code: Some(code) });
        let proof = || Header { name: "x-cli-session-secret".into(), value: verifier.clone() };
        self.wait_for(cancel, || {
            let (status, value) = self.ask("the state of a sign-in", &format!("/cli/get-session?id={login}"), Some(proof()), None, &cancelled)?;
            match status {
                200..=299 if value["status"] == "linked" => key_of(&value["api_key"]).map(Some).ok_or(Why::Site),
                200..=299 | 408 | 429 | 500.. => Ok(None),
                404 | 410 => Err(Why::Expired),
                _ => Err(Why::Site),
            }
        })
    }

    /// Asks `done` until it says something, the person cancels or their time is up.
    fn wait_for<T>(&self, cancel: &Cancel, mut done: impl FnMut() -> Result<Option<T>, Why>) -> Result<T, Why> {
        let end = Instant::now() + OPEN_FOR;
        let mut misses = 0;
        loop {
            if cancel.wait(self.look) {
                return Err(Why::Cancelled);
            }
            if Instant::now() >= end {
                return Err(Why::Expired);
            }
            match done() {
                Ok(Some(got)) => return Ok(got),
                Ok(None) => misses = 0,
                Err(Why::Offline) if misses < MOST_MISSES => misses += 1,
                Err(why) => return Err(why),
            }
        }
    }

    /// The name of the project `key` is for; none when Composio does not say.
    fn project(&self, key: &str) -> Option<String> {
        let v = self.ask_with(key, "the project", "/auth/session/info", None, &|| false).ok()?;
        Some(one_line(v["project"]["name"].as_str()?, MAX_NAME)).filter(|n| !n.is_empty())
    }

    /// The person's connection to `service`, if there is one that works.
    fn connected(&self, key: &str, service: &str, cancelled: &dyn Fn() -> bool) -> Result<Option<String>, Refused> {
        let path = format!("/connected_accounts?toolkit_slugs={service}&statuses=ACTIVE&user_ids={}", user(service));
        let v = self.ask_with(key, "the connections", &path, None, cancelled)?;
        let items = v["items"].as_array().map(Vec::as_slice).unwrap_or_default();
        Ok(items.iter().filter(|a| a["status"] == "ACTIVE" && a["is_disabled"] != true).find_map(|a| name(&a["id"])))
    }

    /// A session that has the app's tools and no others.
    fn session(&self, key: &str, app: &App, cancelled: &dyn Fn() -> bool) -> Result<String, Refused> {
        let service = app.service.as_str();
        let body = json!({
            "user_id": user(service),
            "toolkits": { "enable": [service] },
            "tools": { service: { "enable": app.tools } },
            // Neither its sandbox, nor tools that cost, nor a tool that connects more.
            "workbench": { "enable": false },
            "instant": false,
            "manage_connections": { "enable": false },
        });
        let v = self.ask_with(key, "a session", "/tool_router/session", Some(body), cancelled)?;
        name(&v["session_id"]).ok_or(Refused::NoAnswer(Why::Site))
    }

    /// Whether the connection works, once Composio says; `None` while the person is still at it.
    fn stands(&self, key: &str, account: &str, cancelled: &dyn Fn() -> bool) -> Result<Option<bool>, Refused> {
        match self.ask_with(key, "a connection", &format!("/connected_accounts/{account}"), None, cancelled) {
            Ok(v) if v["is_disabled"] == true => Ok(Some(false)),
            Ok(v) => Ok(match v["status"].as_str() {
                Some("ACTIVE") => Some(true),
                Some("FAILED" | "EXPIRED" | "INACTIVE" | "REVOKED") => Some(false),
                _ => None,
            }),
            Err(Refused::Status(404 | 410)) => Ok(Some(false)),
            Err(e) => Err(e),
        }
    }

    /// A connection the person agreed to on the page `show` is given.
    fn link(&self, key: &str, app: &App, session: &str, show: &dyn Fn(Page), cancel: &Cancel) -> Result<String, Refused> {
        let cancelled = || cancel.cancelled();
        let v = self.ask_with(key, "a new connection", &format!("/tool_router/session/{session}/link"), Some(json!({ "toolkit": app.service })), &cancelled)?;
        // The service's own page may be the first, so any host is good; it is opened in the browser, never here.
        let page = v["redirect_url"].as_str().filter(|u| manifest::plugin_url(u).is_some());
        let (Some(page), Some(account)) = (page, name(&v["connected_account_id"])) else { return Err(Refused::NoAnswer(Why::Site)) };
        show(Page { url: page.to_string(), code: None });
        let mut refused = None;
        let stands = self.wait_for(cancel, || match self.stands(key, &account, &cancelled) {
            Ok(stands) => Ok(stands),
            Err(Refused::NoAnswer(why)) => Err(why),
            Err(Refused::Status(408 | 429 | 500..)) => Ok(None),
            Err(e) => {
                refused = Some(e);
                Err(Why::Site)
            }
        });
        match stands {
            Ok(true) => Ok(account),
            Ok(false) => Err(Refused::NoAnswer(Why::Denied)),
            Err(why) => Err(refused.unwrap_or(Refused::NoAnswer(why))),
        }
    }
}

/// Why an asking with the key came to nothing.
#[derive(Debug)]
enum Refused {
    NoAnswer(Why),
    Status(u16),
}

/// Whose services they are in the person's own project: the same on each of their computers, so that a service is
/// connected once.
fn user(service: &str) -> String {
    format!("finaltools-{service}")
}

/// A sign-in gives a key for a project or one for the person, which are sent as different things.
fn key_header(key: &str) -> Header {
    let name = if key.starts_with("uak_") { "x-user-api-key" } else { "x-api-key" };
    Header { name: name.into(), value: key.into() }
}

fn key_of(v: &Value) -> Option<String> {
    v.as_str().filter(|k| (8..=512).contains(&k.len()) && k.bytes().all(|b| b.is_ascii_graphic())).map(str::to_string)
}

/// A name Composio gave something, fit to be part of an address.
fn name(v: &Value) -> Option<String> {
    v.as_str().filter(|n| (1..=128).contains(&n.len()) && n.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')).map(str::to_string)
}

/// Words that are not the program's own, as one line of at most `most` characters.
fn one_line(text: &str, most: usize) -> String {
    let line = text.split(|c: char| c.is_whitespace() || c.is_control()).filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" ");
    if line.chars().count() <= most {
        return line;
    }
    line.chars().take(most - 1).chain(['…']).collect()
}

/// The person's services, for the whole program: every clone is the same.
#[derive(Clone)]
pub struct Apps(Arc<Shared>);

struct Shared {
    /// `None` in a test build with no Composio of the test's own.
    site: Option<Site>,
    store: Store,
    /// Read from the file when it is first looked at.
    kept: Mutex<Option<Kept>>,
    /// The file does not have it: it is written with the next change, though that be none.
    unsaved: AtomicBool,
    changed: Mutex<Vec<Box<dyn Fn() + Send + Sync>>>,
}

impl Apps {
    pub fn new(data_dir: &Path, user_agent: String) -> Apps {
        Apps::with(Site::new(data_dir, user_agent), Store::new(data_dir))
    }

    fn with(site: Option<Site>, store: Store) -> Apps {
        Apps(Arc::new(Shared { site, store, kept: Mutex::new(None), unsaved: AtomicBool::new(false), changed: Mutex::default() }))
    }

    /// `f` is called on whichever thread changed how a service stands, after it did.
    pub fn on_change(&self, f: impl Fn() + Send + Sync + 'static) {
        self.0.changed.lock().unwrap_or_else(PoisonError::into_inner).push(Box::new(f));
    }

    fn kept(&self) -> MutexGuard<'_, Option<Kept>> {
        let mut kept = self.0.kept.lock().unwrap_or_else(PoisonError::into_inner);
        kept.get_or_insert_with(|| self.0.store.load().unwrap_or_default());
        kept
    }

    fn look<T>(&self, f: impl FnOnce(&Kept) -> T) -> T {
        f(self.kept().get_or_insert_default())
    }

    /// Changes what is kept, and keeps it. False when it could not be: it is good until the program ends.
    fn change(&self, f: impl FnOnce(&mut Kept)) -> bool {
        let mut guard = self.kept();
        let kept = guard.get_or_insert_default();
        let before = kept.clone();
        f(kept);
        if *kept == before && !self.0.unsaved.load(Ordering::SeqCst) {
            return true;
        }
        let saved = self.0.store.save(kept).inspect_err(|e| log(&format!("apps: what is kept could not be saved ({e})"))).is_ok();
        self.0.unsaved.store(!saved, Ordering::SeqCst);
        let stand = |k: &Kept| (k.key.is_some(), k.connections.keys().cloned().collect::<Vec<_>>());
        let told = stand(kept) != stand(&before);
        drop(guard);
        if told {
            self.0.changed.lock().unwrap_or_else(PoisonError::into_inner).iter().for_each(|f| f());
        }
        saved
    }

    /// As [`Apps::change`], unless the person signed out or in again since `key` was good.
    fn change_of(&self, key: &str, f: impl FnOnce(&mut Kept)) -> bool {
        self.change(|kept| {
            if kept.key.as_deref() == Some(key) {
                f(kept);
            }
        })
    }

    /// Composio does not know the key any more.
    fn lost(&self, key: &str) {
        log("apps: Composio no longer knows the sign-in: signed out");
        self.change_of(key, |kept| (kept.key, kept.connections) = (None, BTreeMap::new()));
    }

    /// Whether there is a Composio to sign in to.
    pub fn there(&self) -> bool {
        self.0.site.is_some()
    }

    pub fn signed_in(&self) -> bool {
        self.look(|k| k.key.is_some())
    }

    /// The project of the sign-in, or of the last one.
    pub fn project(&self) -> Option<String> {
        self.look(|k| k.project.clone())
    }

    pub fn state(&self, service: &str) -> AppState {
        self.look(|k| match (&k.key, k.connections.contains_key(service)) {
            (None, _) => AppState::Out,
            (Some(_), false) => AppState::Apart,
            (Some(_), true) => AppState::Ready,
        })
    }

    /// The services connected here.
    pub fn connected(&self) -> Vec<String> {
        self.look(|k| k.connections.keys().cloned().collect())
    }

    fn site_and_key(&self) -> Result<(&Site, String), Why> {
        let site = self.0.site.as_ref().ok_or(Why::Offline)?;
        Ok((site, self.look(|k| k.key.clone()).ok_or(Why::Out)?))
    }

    /// Why, for the person; a key that is none any more is let go with it.
    fn why(&self, key: &str, refused: Refused) -> Why {
        match refused {
            Refused::NoAnswer(why) => why,
            Refused::Status(401) => {
                self.lost(key);
                Why::Out
            }
            Refused::Status(402 | 429) => Why::Busy,
            Refused::Status(_) => Why::Site,
        }
    }

    /// Signs in on the page `show` is given. Nothing when signed in already. `Ok(false)`: signed in, and it could not be
    /// kept for the next start.
    pub fn sign_in(&self, show: &dyn Fn(Page), cancel: &Cancel) -> Result<bool, Why> {
        if self.signed_in() {
            return Ok(true);
        }
        let site = self.0.site.as_ref().ok_or(Why::Offline)?;
        let key = site.sign_in(show, cancel)?;
        let project = site.project(&key);
        if cancel.cancelled() {
            return Err(Why::Cancelled);
        }
        Ok(self.change(|kept| *kept = Kept { key: Some(key), project, connections: BTreeMap::new() }))
    }

    /// Connects the app's service, on the page `show` is given unless it is connected already, here or on another computer of
    /// the person's. `Ok(false)`: connected, and it could not be kept for the next start.
    pub fn connect(&self, app: &App, show: &dyn Fn(Page), cancel: &Cancel) -> Result<bool, Why> {
        let (site, key) = self.site_and_key()?;
        let cancelled = || cancel.cancelled();
        let made = || {
            if let Some(account) = site.connected(&key, &app.service, &cancelled)? {
                return Ok(Connection { account, session: None });
            }
            let session = site.session(&key, app, &cancelled)?;
            let account = site.link(&key, app, &session, show, cancel)?;
            Ok(Connection { account, session: Some((session, app.tools.clone())) })
        };
        let connection = made().map_err(|refused| self.why(&key, refused))?;
        let mut there = false;
        let saved = self.change_of(&key, |kept| {
            kept.connections.insert(app.service.clone(), connection);
            there = true;
        });
        // The sign-in was lost meanwhile, by a plug-in's call.
        there.then_some(saved).ok_or(Why::Out)
    }

    /// Has Composio give up its access to `service`. One that is gone there already is gone.
    pub fn disconnect(&self, service: &str) -> Result<(), Why> {
        let (site, key) = self.site_and_key()?;
        let Some(account) = self.look(|k| k.connections.get(service).map(|c| c.account.clone())) else { return Ok(()) };
        match site.ask_with(&key, "a disconnection", &format!("/connected_accounts/{account}/revoke"), Some(json!({})), &|| false) {
            Ok(_) | Err(Refused::Status(404 | 409 | 410)) => {
                self.change_of(&key, |kept| {
                    kept.connections.remove(service);
                });
                Ok(())
            }
            Err(refused) => Err(self.why(&key, refused)),
        }
    }

    /// Disconnects every service, then forgets the key. When one cannot be, the person is still signed in and the ones
    /// before it are disconnected; [`Apps::forget`] is left.
    pub fn sign_out(&self) -> Result<SignedOut, Why> {
        let mut services = self.connected();
        while let Some(service) = services.first() {
            match self.disconnect(service) {
                Ok(()) => drop(services.remove(0)),
                // Nothing is left to disconnect the others with.
                Err(Why::Out) => break,
                Err(why) => return Err(why),
            }
        }
        Ok(SignedOut { forgotten: self.forget(), unsure: services })
    }

    /// Forgets the key on this computer only: what was connected still is, at Composio. The project's name stays. False when
    /// it is still in the file.
    pub fn forget(&self) -> bool {
        self.change(|kept| (kept.key, kept.connections) = (None, BTreeMap::new()))
    }

    /// Calls `tool` for a plug-in that is an app of `app`, with `arguments`, the text of a JSON object. What the tool gave
    /// comes with `Done`, as JSON. `keep` is asked before so many bytes of an answer are held. `None` when `cancelled` said so.
    pub fn call(&self, app: &App, tool: &str, arguments: &str, keep: &dyn Fn(usize) -> bool, cancelled: &dyn Fn() -> bool) -> Option<(ToolOutcome, Vec<u8>)> {
        let no = |outcome| Some((outcome, Vec::new()));
        if !app.tools.iter().any(|t| t == tool) {
            return no(ToolOutcome::Refused);
        }
        let Ok((site, key)) = self.site_and_key() else { return no(ToolOutcome::Out) };
        let Some(connection) = self.look(|k| k.connections.get(&app.service).cloned()) else { return no(ToolOutcome::Apart) };
        // A session has the tools it was opened with: another version of the plug-in may name others.
        let mut session = connection.session.filter(|(_, tools)| *tools == app.tools).map(|(session, _)| session);
        // The arguments are the text of one object (`ft_plugin_core::protocol::object`), and the name needs no escape.
        let body = format!(r#"{{"tool_slug":"{tool}","arguments":{arguments}}}"#).into_bytes();
        for last in [false, true] {
            let opened = session.is_none();
            let name = match session.take().map_or_else(|| site.session(&key, app, cancelled), Ok) {
                Ok(name) => name,
                Err(Refused::NoAnswer(Why::Cancelled)) => return None,
                Err(refused) => {
                    return no(match self.why(&key, refused) {
                        Why::Out => ToolOutcome::Out,
                        Why::Busy => ToolOutcome::Busy,
                        _ => ToolOutcome::Unreachable,
                    })
                }
            };
            if opened {
                self.change_of(&key, |kept| {
                    if let Some(c) = kept.connections.get_mut(&app.service) {
                        c.session = Some((name.clone(), app.tools.clone()));
                    }
                });
            }
            let path = format!("/tool_router/session/{name}/execute");
            let (status, answer) = match site.send("a tool", &path, Some(key_header(&key)), Some(body.clone()), TOOL_PATIENCE, keep, cancelled) {
                Ok(got) => got,
                Err(FetchError::Cancelled) => return None,
                Err(FetchError::TooLarge) => return no(ToolOutcome::TooLarge),
                Err(_) => return no(ToolOutcome::Unreachable),
            };
            let mut answer: Value = serde_json::from_slice(&answer).unwrap_or(Value::Null);
            let said = [&answer["error"]["message"], &answer["error"]].iter().find_map(|v| v.as_str()).map(|s| one_line(s, MAX_SAID)).unwrap_or_default();
            match status {
                200..=299 if answer["result_type"] == "completed" => return Some((ToolOutcome::Done, answer["data"].take().to_string().into_bytes())),
                401 => {
                    self.lost(&key);
                    return no(ToolOutcome::Out);
                }
                402 | 429 => return no(ToolOutcome::Busy),
                // The session is not known any more, so no tool was reached: once more in a new one.
                404 | 410 if !last && !opened => continue,
                408 | 500.. => return no(ToolOutcome::Unreachable),
                413 => return no(ToolOutcome::TooLarge),
                _ => {}
            }
            log(&format!("apps: {tool} came to nothing ({status})"));
            // Nothing in the answer says that the connection is the reason, so it is looked at.
            if let Ok(Some(false)) = site.stands(&key, &connection.account, cancelled) {
                self.change_of(&key, |kept| {
                    if kept.connections.get(&app.service).is_some_and(|c| c.account == connection.account) {
                        kept.connections.remove(&app.service);
                    }
                });
                return no(ToolOutcome::Apart);
            }
            return no(ToolOutcome::Failed { text: said });
        }
        no(ToolOutcome::Unreachable)
    }
}

/// The file what is kept is in.
struct Store(PathBuf);

impl Store {
    /// Mixed into the encryption, so another of the program's files does not open as this one.
    const PURPOSE: &'static str = "finaltools:apps";

    fn new(data_dir: &Path) -> Store {
        Store(data_dir.join("apps.bin"))
    }

    fn load(&self) -> Option<Kept> {
        let sealed = match std::fs::read(&self.0) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return None,
            Err(e) => {
                log(&format!("apps: what is kept could not be read ({e})"));
                return None;
            }
        };
        let kept = unseal(&sealed, Store::PURPOSE).ok().as_deref().and_then(decode);
        if kept.is_none() {
            log("apps: what is kept does not open: signed out");
        }
        kept
    }

    /// Whole or not at all: written beside, then moved into its place.
    fn save(&self, kept: &Kept) -> io::Result<()> {
        let sealed = seal(&encode(kept), Store::PURPOSE).map_err(|e| io::Error::other(e.message()))?;
        let temp = self.0.with_extension("tmp");
        let done = std::fs::File::create(&temp).and_then(|mut f| f.write_all(&sealed).and_then(|()| f.sync_all())).and_then(|()| move_over(&temp, &self.0));
        if done.is_err() {
            let _ = std::fs::remove_file(&temp);
        }
        done
    }
}

fn encode(kept: &Kept) -> Vec<u8> {
    let connections: serde_json::Map<String, Value> = kept
        .connections
        .iter()
        .map(|(service, c)| {
            let session = c.session.as_ref().map(|(session, tools)| json!({ "id": session, "tools": tools }));
            (service.clone(), json!({ "account": c.account, "session": session }))
        })
        .collect();
    json!({ "key": kept.key, "project": kept.project, "connections": connections }).to_string().into_bytes()
}

fn decode(plain: &[u8]) -> Option<Kept> {
    let v: Value = serde_json::from_slice(plain).ok()?;
    let connection = |(service, c): (&String, &Value)| {
        let tools = c["session"]["tools"].as_array().into_iter().flatten().filter_map(|t| t.as_str().map(str::to_string)).collect();
        let session = name(&c["session"]["id"]).map(|id| (id, tools));
        manifest::is_service(service).then_some((service.clone(), Connection { account: name(&c["account"])?, session }))
    };
    let key = key_of(&v["key"]);
    let connections = if key.is_some() { v["connections"].as_object()?.iter().filter_map(connection).collect() } else { BTreeMap::new() };
    Some(Kept { key, project: v["project"].as_str().map(str::to_string), connections })
}

#[cfg(test)]
pub(crate) mod tests;
