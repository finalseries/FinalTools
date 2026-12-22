//! A plug-in's request, through WinHTTP's asynchronous mode: every step (sending, each round of the body, the answer's
//! headers, each round of the answer) is started here and waited for on the caller's thread, which looks at its
//! `cancelled` every [`LOOK`] while it waits. So a request that waits minutes for a slow server ends as soon as its
//! panel closes. In the synchronous mode the other requests of this module use, such a wait cannot be ended: closing a
//! handle another thread is inside is not allowed there.
//!
//! What the callback writes is [`Shared`], and WinHTTP reads the request's body and writes the answer's bytes in
//! buffers of this module's. All of them must outlive the last callback, `HANDLE_CLOSING`, which WinHTTP gives after
//! every other callback of the handle: [`Request`]'s drop closes the handle and waits for it, so the buffers, which
//! are made before the request, go only after.

use std::ffi::c_void;
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use ft_plugin_core::protocol::{Header, Method};
use ft_plugin_core::url::Url;
use windows::core::{w, Error, HRESULT, HSTRING, PCWSTR};
use windows::Win32::Networking::WinHttp::{
    WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse,
    WinHttpSendRequest, WinHttpSetOption, WinHttpSetStatusCallback, WinHttpSetTimeouts, WinHttpWriteData,
    WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_ACCESS_TYPE_NO_PROXY, WINHTTP_ASYNC_RESULT, WINHTTP_AUTOLOGON_SECURITY_LEVEL_HIGH,
    WINHTTP_CALLBACK_FLAG_ALL_NOTIFICATIONS, WINHTTP_CALLBACK_STATUS_HANDLE_CLOSING, WINHTTP_CALLBACK_STATUS_HEADERS_AVAILABLE,
    WINHTTP_CALLBACK_STATUS_READ_COMPLETE, WINHTTP_CALLBACK_STATUS_REQUEST_ERROR, WINHTTP_CALLBACK_STATUS_SENDREQUEST_COMPLETE,
    WINHTTP_CALLBACK_STATUS_WRITE_COMPLETE, WINHTTP_DISABLE_AUTHENTICATION, WINHTTP_DISABLE_COOKIES, WINHTTP_DISABLE_REDIRECTS,
    WINHTTP_FLAG_ASYNC, WINHTTP_FLAG_SECURE, WINHTTP_OPEN_REQUEST_FLAGS, WINHTTP_OPTION_AUTOLOGON_POLICY, WINHTTP_OPTION_CONTEXT_VALUE,
    WINHTTP_OPTION_DISABLE_FEATURE, WINHTTP_OPTION_RECEIVE_RESPONSE_TIMEOUT, WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE,
};

use super::{last_error, loopback, parse_raw_headers, raw_headers, FetchError, Handle, PluginResponse, CHUNK, TIMEOUT_MS};

/// How often a wait looks at `cancelled`.
const LOOK: Duration = Duration::from_millis(50);
/// What a step of sending may take, WinHTTP's own timeouts among it: the name, the connection (each address of the
/// name in turn) and the round itself. Past it the request ends whatever WinHTTP is at.
const SENDING: Duration = Duration::from_secs(60);

/// What WinHTTP said of the one step under way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Said {
    Sent,
    Written(u32),
    Headers,
    Read(u32),
    Failed(u32),
}

#[derive(Default)]
struct State {
    said: Option<Said>,
    /// `HANDLE_CLOSING` came: no callback comes after it.
    closed: bool,
}

/// What the callback and the waiting thread share, at an address that stays while the request's handle lives.
#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    changed: Condvar,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Waits for the step under way, at most `patience`, `cancelled` asked before each look; its failure goes through
    /// `error`.
    fn wait(&self, patience: Duration, cancelled: &dyn Fn() -> bool, error: fn(String) -> FetchError) -> Result<Said, FetchError> {
        let began = Instant::now();
        let mut state = self.lock();
        loop {
            if let Some(said) = state.said.take() {
                return match said {
                    Said::Failed(code) => Err(error(message(code))),
                    said => Ok(said),
                };
            }
            drop(state);
            if cancelled() {
                return Err(FetchError::Cancelled);
            }
            if began.elapsed() >= patience {
                return Err(error(format!("nothing within {} s", patience.as_secs_f32())));
            }
            state = self.lock();
            if state.said.is_none() {
                state = self.changed.wait_timeout(state, LOOK).unwrap_or_else(PoisonError::into_inner).0;
            }
        }
    }
}

/// A Win32 error as the log says it (`FACILITY_WIN32` is 7).
fn message(code: u32) -> String {
    format!("{} ({code})", Error::from_hresult(HRESULT::from_components(1, 7, code)).message().trim())
}

/// WinHTTP's word on the request, on a thread of its own or inside the call that started the step. `context` is 0
/// for what WinHTTP says before the context is set.
unsafe extern "system" fn said(_: *mut c_void, context: usize, status: u32, info: *mut c_void, len: u32) {
    if context == 0 {
        return;
    }
    // SAFETY: the context is the request's `Shared`, which outlives `HANDLE_CLOSING` ([`Request`]'s drop waits for it).
    let shared = unsafe { &*(context as *const Shared) };
    let said = match status {
        WINHTTP_CALLBACK_STATUS_SENDREQUEST_COMPLETE => Said::Sent,
        // SAFETY: for this status `info` points at the count of bytes written, a DWORD.
        WINHTTP_CALLBACK_STATUS_WRITE_COMPLETE => Said::Written(unsafe { info.cast::<u32>().read_unaligned() }),
        WINHTTP_CALLBACK_STATUS_HEADERS_AVAILABLE => Said::Headers,
        // `len` is the count of bytes read into the buffer `WinHttpReadData` was given.
        WINHTTP_CALLBACK_STATUS_READ_COMPLETE => Said::Read(len),
        // SAFETY: for this status `info` points at a `WINHTTP_ASYNC_RESULT`.
        WINHTTP_CALLBACK_STATUS_REQUEST_ERROR => Said::Failed(unsafe { info.cast::<WINHTTP_ASYNC_RESULT>().read_unaligned() }.dwError),
        WINHTTP_CALLBACK_STATUS_HANDLE_CLOSING => {
            // Told under the lock: the waiting thread lets `Shared` go only once it has the lock back, after this
            // guard, the last thing here that touches it, is gone.
            let mut state = shared.lock();
            state.closed = true;
            shared.changed.notify_all();
            return;
        }
        _ => return,
    };
    let mut state = shared.lock();
    state.said = Some(said);
    shared.changed.notify_all();
}

/// The request's handle with its callback set. Dropped, it is closed (which ends a step under way) and the last
/// callback waited for.
struct Request<'a> {
    handle: *mut c_void,
    shared: &'a Shared,
}

impl<'a> Request<'a> {
    /// Takes the handle over: the context first, then the callback, so every callback finds its `Shared`. When either
    /// cannot be set no callback will come, and the handle is closed as any other.
    fn new(handle: Handle, shared: &'a Shared) -> Result<Request<'a>, FetchError> {
        let context = shared as *const Shared as usize;
        // SAFETY: an open request handle; `shared` outlives the `Request` this makes, whose drop waits for the last callback.
        unsafe {
            WinHttpSetOption(Some(handle.0), WINHTTP_OPTION_CONTEXT_VALUE, Some(&context.to_ne_bytes())).map_err(|e| FetchError::Session(e.message()))?;
            let before = WinHttpSetStatusCallback(handle.0, Some(said), WINHTTP_CALLBACK_FLAG_ALL_NOTIFICATIONS, 0);
            // WINHTTP_INVALID_STATUS_CALLBACK, all bits set; none was set before on a new handle.
            if before.is_some() {
                return Err(FetchError::Session(last_error()));
            }
        }
        let raw = handle.0;
        std::mem::forget(handle);
        Ok(Request { handle: raw, shared })
    }
}

impl Drop for Request<'_> {
    fn drop(&mut self) {
        // SAFETY: the handle is this value's alone and closed once.
        if unsafe { WinHttpCloseHandle(self.handle) }.is_err() {
            return;
        }
        let mut state = self.shared.lock();
        while !state.closed {
            state = self.shared.changed.wait(state).unwrap_or_else(PoisonError::into_inner);
        }
    }
}

/// A plug-in's request (08-plugins, design.md section 3), apart from the update's own requests, which it leaves as they
/// are. The address, the method and the headers come checked by `ft-plugin-host`'s session: `https`, a host the
/// plug-in's manifest lists, `ft_plugin_core::url`'s parse, headers of printable ASCII and none of
/// `protocol::BLOCKED_HEADERS`. This sends exactly that, with WinHTTP's automatic redirects, cookies and
/// authentication off (`WINHTTP_OPTION_DISABLE_FEATURE`) and the automatic sign-in at its highest level
/// (`WINHTTP_AUTOLOGON_SECURITY_LEVEL_HIGH`), so nothing of the person's (a cookie, a Windows sign-in) goes with
/// it and a `3xx` comes back as it is for the plug-in to ask again. The body goes in rounds of [`CHUNK`], and the
/// response's body, whatever its status, is read in rounds; `keep` is asked before each is kept, with the bytes the
/// body would have then: `false`, the request ends with [`FetchError::TooLarge`], nothing kept.
///
/// `patience` is how long the server may take over its answer, and over each round of it, before the request ends
/// with [`FetchError::Receive`] or [`FetchError::Read`]; the name, the connection and each round sent have [`TIMEOUT_MS`]. `cancelled` is
/// asked before the connection and every [`LOOK`] during every wait: true, the request ends with
/// [`FetchError::Cancelled`] and its connection is closed.
#[allow(clippy::too_many_arguments)]
pub fn plugin_request(
    url: &Url,
    method: Method,
    headers: &[Header],
    body: &[u8],
    user_agent: &str,
    patience: Duration,
    keep: &dyn Fn(usize) -> bool,
    cancelled: &dyn Fn() -> bool,
) -> Result<PluginResponse, FetchError> {
    if cancelled() {
        return Err(FetchError::Cancelled);
    }
    let agent = HSTRING::from(user_agent);
    let access = if loopback(&url.host) { WINHTTP_ACCESS_TYPE_NO_PROXY } else { WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY };
    let verb = match method {
        Method::Get => w!("GET"),
        Method::Post => w!("POST"),
        Method::Put => w!("PUT"),
    };
    let total = u32::try_from(body.len()).map_err(|_| FetchError::TooLarge)?;
    // WinHTTP's own limits on the answer stand a little past `patience`, which is kept here ([`Shared::wait`]): the
    // one on the headers is an option of its own (90 seconds unless set), apart from the four of `WinHttpSetTimeouts`.
    let past = i32::try_from((patience + Duration::from_secs(5)).as_millis()).unwrap_or(i32::MAX);
    let lines: String = headers.iter().map(|h| format!("{}: {}\r\n", h.name, h.value)).collect();
    let wide: Vec<u16> = lines.encode_utf16().collect();
    // Made before the request, so they go after its last callback.
    let shared = Shared::default();
    let mut chunk = vec![0u8; CHUNK as usize];
    // SAFETY: each call gets handles this function made and strings and buffers that outlive the request: `Request`'s
    // drop, which runs before theirs, waits until WinHTTP is done with them.
    unsafe {
        let session = WinHttpOpen(&agent, access, PCWSTR::null(), PCWSTR::null(), WINHTTP_FLAG_ASYNC);
        if session.is_null() {
            return Err(FetchError::Session(last_error()));
        }
        let session = Handle(session);
        WinHttpSetTimeouts(session.0, TIMEOUT_MS, TIMEOUT_MS, TIMEOUT_MS, past).map_err(|e| FetchError::Session(e.message()))?;
        let host = HSTRING::from(url.host.as_str());
        let connect = WinHttpConnect(session.0, &host, url.port(), 0);
        if connect.is_null() {
            return Err(FetchError::Session(last_error()));
        }
        let connect = Handle(connect);
        let path = HSTRING::from(url.path.as_str());
        let flags = if url.secure { WINHTTP_FLAG_SECURE } else { WINHTTP_OPEN_REQUEST_FLAGS(0) };
        let request = WinHttpOpenRequest(connect.0, verb, &path, PCWSTR::null(), PCWSTR::null(), std::ptr::null(), flags);
        if request.is_null() {
            return Err(FetchError::Session(last_error()));
        }
        let request = Request::new(Handle(request), &shared)?;
        let off = WINHTTP_DISABLE_COOKIES | WINHTTP_DISABLE_REDIRECTS | WINHTTP_DISABLE_AUTHENTICATION;
        WinHttpSetOption(Some(request.handle), WINHTTP_OPTION_DISABLE_FEATURE, Some(&off.to_ne_bytes())).map_err(|e| FetchError::Session(e.message()))?;
        WinHttpSetOption(Some(request.handle), WINHTTP_OPTION_AUTOLOGON_POLICY, Some(&WINHTTP_AUTOLOGON_SECURITY_LEVEL_HIGH.to_ne_bytes()))
            .map_err(|e| FetchError::Session(e.message()))?;
        WinHttpSetOption(Some(request.handle), WINHTTP_OPTION_RECEIVE_RESPONSE_TIMEOUT, Some(&past.to_ne_bytes())).map_err(|e| FetchError::Session(e.message()))?;
        let context = &shared as *const Shared as usize;
        WinHttpSendRequest(request.handle, (!wide.is_empty()).then_some(&wide[..]), None, 0, total, context).map_err(|e| FetchError::Send(e.message()))?;
        shared.wait(SENDING, cancelled, FetchError::Send)?;
        for part in body.chunks(CHUNK as usize) {
            // A round already done is taken without a look at `cancelled` ([`Shared::wait`]).
            if cancelled() {
                return Err(FetchError::Cancelled);
            }
            WinHttpWriteData(request.handle, Some(part.as_ptr().cast()), part.len() as u32, std::ptr::null_mut()).map_err(|e| FetchError::Send(e.message()))?;
            if shared.wait(SENDING, cancelled, FetchError::Send)? != Said::Written(part.len() as u32) {
                return Err(FetchError::Send("the body was not sent whole".into()));
            }
        }
        WinHttpReceiveResponse(request.handle, std::ptr::null_mut()).map_err(|e| FetchError::Receive(e.message()))?;
        shared.wait(patience, cancelled, FetchError::Receive)?;
        let mut status = 0u32;
        let mut len = std::mem::size_of::<u32>() as u32;
        let mut index = 0u32;
        WinHttpQueryHeaders(request.handle, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, PCWSTR::null(), Some((&mut status as *mut u32).cast()), &mut len, &mut index)
            .map_err(|e| FetchError::Status(e.message()))?;
        let status = u16::try_from(status).map_err(|_| FetchError::Status(format!("status {status}")))?;
        let headers = parse_raw_headers(&raw_headers(request.handle)?);
        let mut got = Vec::new();
        loop {
            if cancelled() {
                return Err(FetchError::Cancelled);
            }
            WinHttpReadData(request.handle, chunk.as_mut_ptr().cast(), CHUNK, std::ptr::null_mut()).map_err(|e| FetchError::Read(e.message()))?;
            let n = match shared.wait(patience, cancelled, FetchError::Read)? {
                Said::Read(n) => n as usize,
                other => return Err(FetchError::Read(format!("an answer out of turn: {other:?}"))),
            };
            if n == 0 {
                return Ok(PluginResponse { status, headers, body: got });
            }
            if !keep(got.len() + n) {
                return Err(FetchError::TooLarge);
            }
            got.extend_from_slice(&chunk[..n]);
        }
    }
}
