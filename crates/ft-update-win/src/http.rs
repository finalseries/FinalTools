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

use std::ffi::c_void;
use std::fs::File;
use std::io::Write as _;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Networking::WinHttp::{
    WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryDataAvailable, WinHttpQueryHeaders, WinHttpReadData,
    WinHttpReceiveResponse, WinHttpSendRequest, WinHttpSetTimeouts, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_ACCESS_TYPE_NO_PROXY,
    WINHTTP_FLAG_SECURE, WINHTTP_OPEN_REQUEST_FLAGS, WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE,
};

/// Each of the four WinHTTP timeouts: name resolution, connect, send, receive.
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
}

pub struct Response {
    pub status: u32,
    /// The body of a `200`; empty for every other status, whose body is not read.
    pub body: Vec<u8>,
}

struct Url {
    secure: bool,
    host: String,
    port: u16,
    path: String,
}

/// `http://host[:port][/path]` or `https://...`; the path keeps its query. Nothing else is accepted.
fn parse(url: &str) -> Option<Url> {
    let (secure, rest) = match url.strip_prefix("https://") {
        Some(r) => (true, r),
        None => (false, url.strip_prefix("http://")?),
    };
    let end = rest.find(['/', '?']).unwrap_or(rest.len());
    let (authority, path) = rest.split_at(end);
    let (host, port) = match authority.rsplit_once(':') {
        Some((h, p)) => (h, p.parse::<u16>().ok()?),
        None => (authority, if secure { 443 } else { 80 }),
    };
    if host.is_empty() || host.contains(['@', '/', '\\', ' ']) {
        return None;
    }
    let path = if path.is_empty() { "/".to_string() } else if path.starts_with('?') { format!("/{path}") } else { path.to_string() };
    Some(Url { secure, host: host.to_string(), port, path })
}

fn loopback(host: &str) -> bool {
    host.eq_ignore_ascii_case("localhost") || host.starts_with("127.")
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
        let connect = WinHttpConnect(session.0, &host, u.port, 0);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_takes_the_two_schemes_with_host_port_and_path() {
        let u = parse("https://github.com/finalseries/FinalTools/releases/latest/download/FinalTools-update.json").unwrap();
        assert!(u.secure);
        assert_eq!((u.host.as_str(), u.port, u.path.as_str()), ("github.com", 443, "/finalseries/FinalTools/releases/latest/download/FinalTools-update.json"));
        let u = parse("http://127.0.0.1:8080").unwrap();
        assert!(!u.secure);
        assert_eq!((u.host.as_str(), u.port, u.path.as_str()), ("127.0.0.1", 8080, "/"));
        assert_eq!(parse("http://localhost?x=1").unwrap().path, "/?x=1");
        assert_eq!(parse("http://h/a?b=c").unwrap().path, "/a?b=c");
        for bad in ["ftp://x/", "github.com/x", "https://", "https:///x", "http://user@host/", "http://host:port/", "http://ho st/"] {
            assert!(parse(bad).is_none(), "{bad}");
        }
        assert!(loopback("127.0.0.1") && loopback("LocalHost") && !loopback("github.com"));
    }

    #[test]
    fn an_address_that_is_not_one_is_refused_before_any_call() {
        assert_eq!(get("not a url", "FinalTools/0.0.0", 10).err(), Some(FetchError::Url));
    }
}
