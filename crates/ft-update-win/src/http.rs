//! One `GET` through WinHTTP (Microsoft Learn, opened 2026-12-18): `WinHttpOpen` with
//! `WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY` (the page: the older default-proxy type "is deprecated on Windows 8.1 and
//! newer. Use WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY instead"), `WinHttpOpenRequest` with `WINHTTP_FLAG_SECURE` for
//! `https:`, timeouts of [`TIMEOUT_MS`] each (`WinHttpSetTimeouts`; the defaults are "30,000 (30 seconds)"), redirects
//! left at WinHTTP's default policy (`WINHTTP_OPTION_REDIRECT_POLICY_DISALLOW_HTTPS_TO_HTTP`, at most 10), the status
//! from `WinHttpQueryHeaders(WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER)`, and only for a `200` the body,
//! in `WinHttpQueryDataAvailable` and `WinHttpReadData` rounds up to a limit the caller sets; any other answer is
//! decided by its status alone and its body is never read.
//!
//! What is sent: the request line, `Host`, the `User-Agent` the caller gives (`FinalTools/<version>`) and the headers
//! WinHTTP adds for a plain `GET` (none that names the person or the machine). No cookies, no query string, no
//! identifier. A loopback address is reached with no proxy at all, so a test never waits on proxy discovery.
//!
//! [`get_guarded`] is the same `GET` for a caller that must see every hop (the plug-in store): WinHTTP's following
//! is turned off on its requests (`WINHTTP_OPTION_REDIRECT_POLICY` set to `WINHTTP_OPTION_REDIRECT_POLICY_NEVER`, so
//! a 3xx comes back as it is), the address in `Location` (`WINHTTP_QUERY_LOCATION`) is handed to the caller's check
//! before it is requested, and the hops are counted. [`get`] and [`get_to_file`] keep WinHTTP's default policy.
//!
//! A plug-in's request ([`plugin_request`], 08-plugins) is a function of its own beside these, which it leaves as they
//! are: the method, headers and body the plug-in's session checked, automatic redirects, cookies and authentication
//! off, and the answer whole whatever its status (its headers and its body up to a limit). It is the one request here
//! that may wait minutes, so it alone runs in WinHTTP's asynchronous mode, where a wait can be ended.

use std::ffi::c_void;
use std::fs::File;
use std::io::Write as _;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use windows::core::{w, HSTRING, PCWSTR};
use ft_plugin_core::protocol::Header;
use windows::Win32::Networking::WinHttp::{
    WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryDataAvailable, WinHttpQueryHeaders, WinHttpReadData,
    WinHttpReceiveResponse, WinHttpSendRequest, WinHttpSetOption, WinHttpSetTimeouts, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
    WINHTTP_ACCESS_TYPE_NO_PROXY, WINHTTP_FLAG_SECURE, WINHTTP_OPEN_REQUEST_FLAGS, WINHTTP_OPTION_REDIRECT_POLICY, WINHTTP_OPTION_REDIRECT_POLICY_NEVER, WINHTTP_QUERY_FLAG_NUMBER,
    WINHTTP_QUERY_LOCATION, WINHTTP_QUERY_RAW_HEADERS_CRLF, WINHTTP_QUERY_STATUS_CODE,
};

mod plugin;
pub use plugin::plugin_request;

/// Each of the four WinHTTP timeouts: name resolution, connect, send, receive (a plug-in's request may be given a
/// longer one for the last).
pub const TIMEOUT_MS: i32 = 15_000;
/// One read at a time, at most.
const CHUNK: u32 = 64 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FetchError {
    /// Not an `http:` or `https:` address with a host.
    Url,
    /// WinHTTP could not be opened or the connection handle not made.
    Session(String),
    /// The request could not be sent: no network, no name, a refused connection, a TLS failure, a timeout.
    Send(String),
    /// The response did not arrive whole: a timeout or a cut.
    Receive(String),
    /// The status could not be read.
    Status(String),
    /// The body stopped short or could not be read.
    Read(String),
    /// The body is larger than allowed; nothing kept.
    TooLarge,
    /// The file could not be written.
    Write(String),
    /// A download got another status than 200.
    NotOk(u32),
    /// A download's size is not the one announced.
    Size { got: u64, want: u64 },
    /// The caller stopped the transfer (the program is closing); nothing kept.
    Cancelled,
    /// [`get_guarded`]: a redirect that was not followed (an address the caller's check refused, one with no usable
    /// `Location`, or one hop too many), with the address or the reason.
    Redirect(String),
}

pub struct Response {
    pub status: u32,
    /// The body of a `200`; empty for every other status, whose body is not read.
    pub body: Vec<u8>,
}

use ft_plugin_core::url::parse;

/// Whether `host` (as the address parser gave it) is this computer, so the request goes without the proxy: only
/// `localhost` and a literal loopback address (`127.0.0.0/8`, `::1`), compared as an address, never by how the name
/// begins (`127.example.com` is a name like any other, and goes through the proxy).
fn loopback(host: &str) -> bool {
    let bare = host.strip_prefix('[').and_then(|h| h.strip_suffix(']')).unwrap_or(host);
    host.eq_ignore_ascii_case("localhost") || bare.parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

/// A WinHTTP handle, closed when dropped.
struct Handle(*mut c_void);

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: a handle WinHTTP gave this module, closed once.
        unsafe {
            let _ = WinHttpCloseHandle(self.0);
        }
    }
}

fn last_error() -> String {
    let e = windows::core::Error::from_thread();
    format!("{} ({})", e.message().trim(), e.code().0)
}

/// Sends the request and reads the status; the handles stay open for the body.
fn send(url: &str, user_agent: &str) -> Result<(Handle, Handle, Handle, u32), FetchError> {
    send_with(url, user_agent, false)
}

/// [`send`], with WinHTTP's following of redirects turned off when `no_redirects`: a 3xx is the status read.
fn send_with(url: &str, user_agent: &str, no_redirects: bool) -> Result<(Handle, Handle, Handle, u32), FetchError> {
    let u = parse(url).ok_or(FetchError::Url)?;
    let agent = HSTRING::from(user_agent);
    let access = if loopback(&u.host) { WINHTTP_ACCESS_TYPE_NO_PROXY } else { WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY };
    // SAFETY: each call gets handles this function made and strings that outlive it; every handle is closed by `Handle`.
    unsafe {
        let session = WinHttpOpen(&agent, access, PCWSTR::null(), PCWSTR::null(), 0);
        if session.is_null() {
            return Err(FetchError::Session(last_error()));
        }
        let session = Handle(session);
        WinHttpSetTimeouts(session.0, TIMEOUT_MS, TIMEOUT_MS, TIMEOUT_MS, TIMEOUT_MS).map_err(|e| FetchError::Session(e.message()))?;
        let host = HSTRING::from(u.host.as_str());
        let connect = WinHttpConnect(session.0, &host, u.port(), 0);
        if connect.is_null() {
            return Err(FetchError::Session(last_error()));
        }
        let connect = Handle(connect);
        let path = HSTRING::from(u.path.as_str());
        let flags = if u.secure { WINHTTP_FLAG_SECURE } else { WINHTTP_OPEN_REQUEST_FLAGS(0) };
        let request = WinHttpOpenRequest(connect.0, w!("GET"), &path, PCWSTR::null(), PCWSTR::null(), std::ptr::null(), flags);
        if request.is_null() {
            return Err(FetchError::Session(last_error()));
        }
        let request = Handle(request);
        if no_redirects {
            WinHttpSetOption(Some(request.0), WINHTTP_OPTION_REDIRECT_POLICY, Some(&WINHTTP_OPTION_REDIRECT_POLICY_NEVER.to_ne_bytes())).map_err(|e| FetchError::Session(e.message()))?;
        }
        WinHttpSendRequest(request.0, None, None, 0, 0, 0).map_err(|e| FetchError::Send(e.message()))?;
        WinHttpReceiveResponse(request.0, std::ptr::null_mut()).map_err(|e| FetchError::Receive(e.message()))?;
        let mut status = 0u32;
        let mut len = std::mem::size_of::<u32>() as u32;
        let mut index = 0u32;
        WinHttpQueryHeaders(request.0, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, PCWSTR::null(), Some((&mut status as *mut u32).cast()), &mut len, &mut index)
            .map_err(|e| FetchError::Status(e.message()))?;
        Ok((session, connect, request, status))
    }
}

/// Reads the body in rounds, handing each chunk to `take`, which says whether to go on.
fn read_body(request: &Handle, mut take: impl FnMut(&[u8]) -> Result<(), FetchError>) -> Result<(), FetchError> {
    let mut chunk = vec![0u8; CHUNK as usize];
    loop {
        let mut available = 0u32;
        // SAFETY: the request handle is open; the buffer is as long as the length passed.
        unsafe {
            WinHttpQueryDataAvailable(request.0, &mut available).map_err(|e| FetchError::Read(e.message()))?;
            if available == 0 {
                return Ok(());
            }
            let want = available.min(CHUNK);
            let mut read = 0u32;
            WinHttpReadData(request.0, chunk.as_mut_ptr().cast(), want, &mut read).map_err(|e| FetchError::Read(e.message()))?;
            if read == 0 {
                return Ok(());
            }
            take(&chunk[..read as usize])?;
        }
    }
}

/// `GET url`: the status, and for a `200` at most `limit` bytes of body (more is [`FetchError::TooLarge`], nothing
/// kept). Another status is returned as it is, its body unread: what it says is decided by the number.
pub fn get(url: &str, user_agent: &str, limit: usize) -> Result<Response, FetchError> {
    let (_session, _connect, request, status) = send(url, user_agent)?;
    let mut body = Vec::new();
    if status != 200 {
        return Ok(Response { status, body });
    }
    read_body(&request, |chunk| {
        if body.len() + chunk.len() > limit {
            return Err(FetchError::TooLarge);
        }
        body.extend_from_slice(chunk);
        Ok(())
    })?;
    Ok(Response { status, body })
}

/// The redirect statuses [`get_guarded`] follows.
const REDIRECTS: [u32; 5] = [301, 302, 303, 307, 308];
/// A `Location` longer than this (in UTF-16 units) is not followed; GitHub's signed asset addresses are well under it.
const MAX_LOCATION: usize = 16 * 1024;

/// How [`get_guarded`] takes redirects: every address a redirect names goes to `allow` before it is requested, and
/// at most `max` are followed.
pub struct Redirects<'a> {
    pub allow: &'a dyn Fn(&str) -> bool,
    pub max: u32,
}

/// The `Location` of a response, as sent.
fn location(request: &Handle) -> Option<String> {
    let mut buffer = vec![0u16; 2048];
    for _ in 0..2 {
        let mut len = (buffer.len() * 2) as u32;
        let mut index = 0u32;
        // SAFETY: the request handle is open; the buffer is `len` bytes long.
        let got = unsafe { WinHttpQueryHeaders(request.0, WINHTTP_QUERY_LOCATION, PCWSTR::null(), Some(buffer.as_mut_ptr().cast()), &mut len, &mut index) };
        match got {
            Ok(()) => return String::from_utf16(&buffer[..len as usize / 2]).ok(),
            // Too short: `len` is the length wanted, in bytes; one more try with that.
            Err(_) if (len as usize / 2) > buffer.len() && (len as usize / 2) <= MAX_LOCATION => buffer = vec![0u16; len as usize / 2 + 1],
            Err(_) => return None,
        }
    }
    None
}

/// The address a `Location` names from `base`: an absolute `http:` or `https:` address as it is, a path that starts
/// with one `/` on `base`'s scheme, host and port; anything else (a relative path, `//host`, another scheme) is
/// `None`. Both the base and the result must be addresses [`parse`] takes, as every request's is.
fn resolve(base: &str, location: &str) -> Option<String> {
    let next = if location.starts_with("https://") || location.starts_with("http://") {
        location.to_string()
    } else if location.starts_with('/') && !location.starts_with("//") {
        let b = parse(base)?;
        let port = b.port.map(|p| format!(":{p}")).unwrap_or_default();
        format!("{}://{}{port}{location}", if b.secure { "https" } else { "http" }, b.host)
    } else {
        return None;
    };
    parse(&next).map(|_| next)
}

/// `GET url` as [`get`] does, following redirects only as `redirects` allows: each hop's address is checked before
/// it is requested, and a refused address, a 3xx without a usable `Location` or more than `redirects.max` hops end
/// the request with [`FetchError::Redirect`]. `cancel` is looked at before every hop is sent, as soon as each answer
/// comes, and before every chunk: set, the request stops with [`FetchError::Cancelled`], and no further hop is sent.
pub fn get_guarded(url: &str, user_agent: &str, limit: usize, redirects: &Redirects<'_>, cancel: &AtomicBool) -> Result<Response, FetchError> {
    get_counted(url, user_agent, limit, redirects, cancel, &|_| ())
}

/// [`get_guarded`], with `came` told how many bytes of the body each piece adds. They are not checked yet.
pub fn get_counted(url: &str, user_agent: &str, limit: usize, redirects: &Redirects<'_>, cancel: &AtomicBool, came: &dyn Fn(usize)) -> Result<Response, FetchError> {
    let mut url = url.to_string();
    let mut hops = 0u32;
    loop {
        if cancel.load(Ordering::SeqCst) {
            return Err(FetchError::Cancelled);
        }
        let (_session, _connect, request, status) = send_with(&url, user_agent, true)?;
        // A stop that came while this hop was under way: nothing of its answer is followed or read.
        if cancel.load(Ordering::SeqCst) {
            return Err(FetchError::Cancelled);
        }
        if REDIRECTS.contains(&status) {
            let next = location(&request).and_then(|l| resolve(&url, &l)).ok_or_else(|| FetchError::Redirect(format!("{status} without a usable Location")))?;
            if hops >= redirects.max {
                return Err(FetchError::Redirect(format!("more than {} redirects", redirects.max)));
            }
            if !(redirects.allow)(&next) {
                return Err(FetchError::Redirect(next));
            }
            hops += 1;
            url = next;
            continue;
        }
        let mut body = Vec::new();
        if status != 200 {
            return Ok(Response { status, body });
        }
        read_body(&request, |chunk| {
            if cancel.load(Ordering::SeqCst) {
                return Err(FetchError::Cancelled);
            }
            let needed = body.len() + chunk.len();
            if needed > limit {
                return Err(FetchError::TooLarge);
            }
            // Only when this chunk needs more space and doubling would overshoot the caller's limit.
            // If the reservation fails, let the usual append try its own growth policy.
            if needed > body.capacity() && body.capacity() > limit / 2 {
                let _ = body.try_reserve_exact(limit - body.len());
            }
            body.extend_from_slice(chunk);
            came(chunk.len());
            Ok(())
        })?;
        return Ok(Response { status, body });
    }
}

/// `GET url` into `path`, which must come to exactly `size` bytes; anything else leaves no file behind. `cancel` is
/// looked at before every chunk: set, the transfer stops with [`FetchError::Cancelled`] and the file is removed.
pub fn get_to_file(url: &str, user_agent: &str, size: u64, path: &Path, cancel: &AtomicBool) -> Result<(), FetchError> {
    let result = (|| {
        if cancel.load(Ordering::SeqCst) {
            return Err(FetchError::Cancelled);
        }
        let (_session, _connect, request, status) = send(url, user_agent)?;
        if status != 200 {
            return Err(FetchError::NotOk(status));
        }
        let mut file = File::create(path).map_err(|e| FetchError::Write(e.to_string()))?;
        let mut total = 0u64;
        read_body(&request, |chunk| {
            if cancel.load(Ordering::SeqCst) {
                return Err(FetchError::Cancelled);
            }
            total += chunk.len() as u64;
            if total > size {
                return Err(FetchError::TooLarge);
            }
            file.write_all(chunk).map_err(|e| FetchError::Write(e.to_string()))
        })?;
        file.flush().map_err(|e| FetchError::Write(e.to_string()))?;
        drop(file);
        if total != size {
            return Err(FetchError::Size { got: total, want: size });
        }
        Ok(())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(path);
    }
    result
}

/// What a server answered a plug-in's request: the status, the response's headers as received, and the body,
/// whatever the status.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginResponse {
    pub status: u16,
    pub headers: Vec<Header>,
    pub body: Vec<u8>,
}

/// The response's headers as WinHTTP received them, its status line first (`WINHTTP_QUERY_RAW_HEADERS_CRLF`): asked
/// once for the length, then read. WinHTTP bounds them (64 KiB by default).
fn raw_headers(request: *mut c_void) -> Result<String, FetchError> {
    let mut len = 0u32;
    let mut index = 0u32;
    // SAFETY: the request handle is open; the first call writes only the length, the second at most `len` bytes into
    // a buffer that long.
    unsafe {
        let _ = WinHttpQueryHeaders(request, WINHTTP_QUERY_RAW_HEADERS_CRLF, PCWSTR::null(), None, &mut len, &mut index);
        if len == 0 {
            return Ok(String::new());
        }
        let mut buf = vec![0u16; (len as usize).div_ceil(2)];
        let mut index = 0u32;
        WinHttpQueryHeaders(request, WINHTTP_QUERY_RAW_HEADERS_CRLF, PCWSTR::null(), Some(buf.as_mut_ptr().cast()), &mut len, &mut index)
            .map_err(|e| FetchError::Status(e.message()))?;
        buf.truncate(len as usize / 2);
        Ok(String::from_utf16_lossy(&buf))
    }
}

/// `Name: value` lines after the status line, each split at its first colon with the blanks around the value
/// trimmed; a line without a colon or with an empty name is left out.
fn parse_raw_headers(raw: &str) -> Vec<Header> {
    raw.split("\r\n")
        .skip(1)
        .filter_map(|line| {
            let (name, value) = line.split_once(':')?;
            let name = name.trim();
            (!name.is_empty()).then(|| Header { name: name.to_string(), value: value.trim().to_string() })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loopback_is_localhost_or_127() {
        assert!(loopback("127.0.0.1") && loopback("127.8.9.10") && loopback("LocalHost") && !loopback("github.com"));
        assert!(loopback("::1") && loopback("[::1]"));
        // A name that begins like a loopback address is not one: it goes through the proxy.
        assert!(!loopback("127.evil.com") && !loopback("127.0.0.1.example.com") && !loopback("localhost.example.com"));
        assert!(!loopback("128.0.0.1") && !loopback("[::2]") && !loopback("127.0.0.256"));
    }

    #[test]
    fn an_address_that_is_not_one_is_refused_before_any_call() {
        assert_eq!(get("not a url", "FinalTools/0.0.0", 10).err(), Some(FetchError::Url));
        let any = Redirects { allow: &|_| true, max: 5 };
        assert_eq!(get_guarded("not a url", "FinalTools/0.0.0", 10, &any, &AtomicBool::new(false)).err(), Some(FetchError::Url));
    }

    #[test]
    fn a_location_resolves_absolute_or_from_the_root_only() {
        let base = "https://github.com/o/r/releases/download/t/f.zip";
        assert_eq!(resolve(base, "https://objects.githubusercontent.com/x?y=1").as_deref(), Some("https://objects.githubusercontent.com/x?y=1"));
        assert_eq!(resolve(base, "/o/r/x").as_deref(), Some("https://github.com/o/r/x"));
        assert_eq!(resolve("http://127.0.0.1:8/a/b", "/c?d").as_deref(), Some("http://127.0.0.1:8/c?d"));
        assert_eq!(resolve("http://127.0.0.1:8", "/c").as_deref(), Some("http://127.0.0.1:8/c"));
        for bad in ["x/y", "../y", "//evil.example/y", "ftp://h/y", "", "javascript:x", "https://user@evil.example/y", "https://h/y#f", "/a b", "/a\\b","https://h:0/y"] {
            assert_eq!(resolve(base, bad), None, "{bad:?}");
        }
        assert_eq!(resolve("not an address", "/c"), None, "a base the parser refuses gives nothing");
    }

    /// A server on a loopback port of the test's own: each request's path is answered from `routes` (status, extra
    /// headers, body), anything else with 404; the paths asked are recorded in order.
    fn serve(routes: Vec<(&'static str, u32, String, &'static [u8])>) -> (String, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let base = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
        let asked = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let log = asked.clone();
        let routes: Vec<(String, u32, String, Vec<u8>)> = routes.into_iter().map(|(p, s, h, b)| (p.to_string(), s, h.replace("{base}", &base), b.to_vec())).collect();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                let mut buf = [0u8; 4096];
                let n = stream.read(&mut buf).unwrap_or(0);
                let request = String::from_utf8_lossy(&buf[..n]).to_string();
                let path = request.split_whitespace().nth(1).unwrap_or("/").to_string();
                log.lock().unwrap().push(path.clone());
                let (status, headers, body) = routes.iter().find(|r| r.0 == path).map(|r| (r.1, r.2.clone(), r.3.clone())).unwrap_or((404, String::new(), Vec::new()));
                let mut out = format!("HTTP/1.1 {status} X\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n", body.len()).into_bytes();
                out.extend_from_slice(&body);
                let _ = stream.write_all(&out);
            }
        });
        (base, asked)
    }

    #[test]
    fn guarded_redirects_are_checked_hop_by_hop_and_counted() {
        let (base, asked) = serve(vec![
            ("/a", 302, "Location: {base}/b\r\n".into(), b""),
            ("/b", 301, "Location: /c\r\n".into(), b""),
            ("/c", 200, String::new(), b"body"),
            ("/out", 302, "Location: https://evil.example/x\r\n".into(), b""),
            ("/loop", 307, "Location: /loop\r\n".into(), b""),
            ("/bare", 302, String::new(), b""),
        ]);
        let agent = "FinalTools/0.0.0";
        let no = AtomicBool::new(false);
        let same_server = |u: &str| u.starts_with(&format!("{base}/"));
        let local = Redirects { allow: &same_server, max: 3 };
        // Two hops on the same server, both allowed: the body of the last.
        let r = get_guarded(&format!("{base}/a"), agent, 10, &local, &no).unwrap();
        assert_eq!((r.status, r.body.as_slice()), (200, &b"body"[..]));
        assert_eq!(std::mem::take(&mut *asked.lock().unwrap()), ["/a", "/b", "/c"]);
        // A hop elsewhere is refused before it is requested.
        assert_eq!(get_guarded(&format!("{base}/out"), agent, 10, &local, &no).err(), Some(FetchError::Redirect("https://evil.example/x".into())));
        assert_eq!(std::mem::take(&mut *asked.lock().unwrap()), ["/out"]);
        // A loop ends at the limit: the first request and three hops.
        assert!(matches!(get_guarded(&format!("{base}/loop"), agent, 10, &local, &no), Err(FetchError::Redirect(_))));
        assert_eq!(std::mem::take(&mut *asked.lock().unwrap()).len(), 4);
        // No hops allowed: the first redirect is the end.
        let none = Redirects { allow: &same_server, max: 0 };
        assert!(matches!(get_guarded(&format!("{base}/a"), agent, 10, &none, &no), Err(FetchError::Redirect(_))));
        assert_eq!(std::mem::take(&mut *asked.lock().unwrap()), ["/a"]);
        // A redirect without a Location.
        assert!(matches!(get_guarded(&format!("{base}/bare"), agent, 10, &local, &no), Err(FetchError::Redirect(_))));
        // A status that is not a redirect is returned as it is; the limit holds on the last hop.
        assert_eq!(get_guarded(&format!("{base}/nothing"), agent, 10, &local, &no).unwrap().status, 404);
        assert_eq!(get_guarded(&format!("{base}/a"), agent, 3, &local, &no).err(), Some(FetchError::TooLarge));
        // The bytes are told as they come, those of the answer and not of a hop.
        let count = std::cell::Cell::new(0);
        let r = get_counted(&format!("{base}/a"), agent, 10, &local, &no, &|n| count.set(count.get() + n)).unwrap();
        assert!(count.get() > 0 && count.get() == r.body.len());
        // Cancelled first: no request at all.
        asked.lock().unwrap().clear();
        assert_eq!(get_guarded(&format!("{base}/a"), agent, 10, &local, &AtomicBool::new(true)).err(), Some(FetchError::Cancelled));
        assert_eq!(*asked.lock().unwrap(), Vec::<String>::new());
        // `get` keeps WinHTTP's own following.
        assert_eq!(get(&format!("{base}/a"), agent, 10).unwrap().body, b"body");
    }

    #[test]
    fn counted_body_grows_only_as_needed_up_to_the_limit() {
        // More than two reads, with a final size that doubling would overshoot.
        const BODY: &[u8] = &[0x5a; 2 * CHUNK as usize + 1];
        let (base, _) = serve(vec![("/body", 200, String::new(), BODY)]);
        let url = format!("{base}/body");
        let direct = Redirects { allow: &|_| false, max: 0 };
        let stop = AtomicBool::new(false);
        let count = std::cell::Cell::new(0);
        let fetch = |limit| get_counted(&url, "FinalTools/0.0.0", limit, &direct, &stop, &|n| count.set(count.get() + n));

        let body = fetch(BODY.len()).unwrap().body;
        assert_eq!(body, BODY);
        assert_eq!(count.get(), BODY.len());
        assert_eq!(body.capacity(), BODY.len());

        // A generous upper bound alone must not cause a large allocation.
        let limit = 3 * BODY.len();
        let short = fetch(limit).unwrap().body;
        assert_eq!(short, BODY);
        assert!(short.capacity() < limit);
    }

    /// A stop that comes while a hop is under way (here the server sets it as it answers the first request with a
    /// redirect, or with an empty 200): the next hop is never sent, and the answer is not taken.
    #[test]
    fn a_stop_during_a_hop_sends_no_further_hop() {
        use std::io::{Read, Write};
        use std::sync::atomic::AtomicBool;
        use std::sync::{Arc, Mutex};
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let base = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
        let stop = Arc::new(AtomicBool::new(false));
        let asked = Arc::new(Mutex::new(Vec::<String>::new()));
        let (server_stop, log, location) = (stop.clone(), asked.clone(), format!("{base}/b"));
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                let mut buf = [0u8; 4096];
                let n = stream.read(&mut buf).unwrap_or(0);
                let path = String::from_utf8_lossy(&buf[..n]).split_whitespace().nth(1).unwrap_or("/").to_string();
                log.lock().unwrap().push(path.clone());
                server_stop.store(true, Ordering::SeqCst);
                let out = match path.as_str() {
                    "/a" => format!("HTTP/1.1 302 X\r\nLocation: {location}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"),
                    _ => "HTTP/1.1 200 X\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_string(),
                };
                let _ = stream.write_all(out.as_bytes());
            }
        });
        let anywhere = |_: &str| true;
        let follow = Redirects { allow: &anywhere, max: 5 };
        assert_eq!(get_guarded(&format!("{base}/a"), "FinalTools/0.0.0", 10, &follow, &stop).err(), Some(FetchError::Cancelled));
        assert_eq!(*asked.lock().unwrap(), ["/a"], "the redirect's target was never asked for");
        // An empty answer under a stop is not taken as a result.
        stop.store(false, Ordering::SeqCst);
        asked.lock().unwrap().clear();
        assert_eq!(get_guarded(&format!("{base}/empty"), "FinalTools/0.0.0", 10, &follow, &stop).err(), Some(FetchError::Cancelled));
        assert_eq!(*asked.lock().unwrap(), ["/empty"]);
    }
}
