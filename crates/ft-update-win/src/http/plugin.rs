//! A plug-in's request, through WinHTTP's asynchronous mode: every step (sending, each round of the body, the answer's
//! headers, each round of the answer) is started here and waited for on the caller's thread, which looks at its
//! `cancelled` every [`LOOK`] while it waits. So a request that waits minutes for a slow server ends as soon as its
//! panel closes. In the synchronous mode the other requests of this module use, such a wait cannot be ended: closing a
//! handle another thread is inside is not allowed there.
//!
//! What the callback writes is [`Shared`], and WinHTTP reads the request's headers and body from, and writes the
//! answer's bytes to, buffers of this module's ([`Buffers`]). All of them must outlive the last callback,
//! `HANDLE_CLOSING`, which WinHTTP gives after every other callback of the handle. So the [`Request`] owns them: its
//! drop closes the handle, waits for that callback and only then lets them go; should the handle not close, they are
//! never let go.

use std::ffi::c_void;
use std::mem::ManuallyDrop;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use ft_plugin_core::protocol::{Header, Method};
use ft_plugin_core::url::Url;
use windows::core::{w, Error, HRESULT, HSTRING, PCWSTR};
use windows::Win32::Networking::WinHttp::{
    WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryDataAvailable, WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse,
    WinHttpSendRequest, WinHttpSetOption, WinHttpSetStatusCallback, WinHttpSetTimeouts, WinHttpWriteData,
    WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_ACCESS_TYPE_NO_PROXY, WINHTTP_ASYNC_RESULT, WINHTTP_AUTOLOGON_SECURITY_LEVEL_HIGH,
    WINHTTP_CALLBACK_FLAG_ALL_NOTIFICATIONS, WINHTTP_CALLBACK_STATUS_DATA_AVAILABLE, WINHTTP_CALLBACK_STATUS_HANDLE_CLOSING, WINHTTP_CALLBACK_STATUS_HEADERS_AVAILABLE,
    WINHTTP_CALLBACK_STATUS_READ_COMPLETE, WINHTTP_CALLBACK_STATUS_REQUEST_ERROR, WINHTTP_CALLBACK_STATUS_REQUEST_SENT,
    WINHTTP_CALLBACK_STATUS_SENDING_REQUEST, WINHTTP_CALLBACK_STATUS_SENDREQUEST_COMPLETE,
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
    /// Bytes of the answer's body there to be read; none at its end.
    Available(u32),
    Read(u32),
    Failed(u32),
}

#[derive(Default)]
struct State {
    /// And when.
    said: Option<(Said, Instant)>,
    /// When the request went out, or its last part. Of one without a body WinHTTP says [`Said::Sent`] only once the
    /// answer's headers are there, so the server's time is counted from here.
    went: Option<Instant>,
    /// When the last round of the body was written.
    written: Option<Instant>,
    /// `HANDLE_CLOSING` came: no callback comes after it.
    closed: bool,
}

/// The start of a wait, its length, and the error that passing it is.
type Limit = (Instant, Duration, fn(String) -> FetchError);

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

    /// Waits for the step under way, at most `patience` from `began`, when it was asked for (before the call that did:
    /// what holds this thread up after it does not give the server more time), `cancelled` asked before each look; its failure goes through
    /// `error`. A step done only after `patience` is as one not done, whenever it is looked at.
    fn wait(&self, began: Instant, patience: Duration, cancelled: &dyn Fn() -> bool, error: fn(String) -> FetchError) -> Result<Said, FetchError> {
        self.wait_until(&|_| (began, patience, error), cancelled)
    }

    /// [`Shared::wait`] with a limit that may change meanwhile: from when, how long, and what passing it is.
    fn wait_until(&self, limit: &dyn Fn(&State) -> Limit, cancelled: &dyn Fn() -> bool) -> Result<Said, FetchError> {
        let late = |patience: Duration, error: fn(String) -> FetchError| Err(error(format!("nothing within {} s", patience.as_secs_f32())));
        let mut state = self.lock();
        loop {
            let (began, patience, error) = limit(&state);
            if let Some((said, at)) = state.said.take() {
                if at.saturating_duration_since(began) > patience {
                    return late(patience, error);
                }
                return match said {
                    Said::Failed(code) => Err(error(message(code))),
                    said => Ok(said),
                };
            }
            drop(state);
            if cancelled() {
                return Err(FetchError::Cancelled);
            }
            state = self.lock();
            if state.said.is_none() {
                let (began, patience, error) = limit(&state);
                let Some(look) = next_look(patience.saturating_sub(began.elapsed())) else { return late(patience, error) };
                state = self.changed.wait_timeout(state, look).unwrap_or_else(PoisonError::into_inner).0;
            }
        }
    }
}

/// How long to wait before the next look, with `left` of the time: no longer than that, and none when it is over.
fn next_look(left: Duration) -> Option<Duration> {
    (!left.is_zero()).then(|| LOOK.min(left))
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
    // SAFETY: the context is the request's `Shared`, which the [`Request`] lets go only after `HANDLE_CLOSING`.
    let shared = unsafe { &*(context as *const Shared) };
    let said = match status {
        WINHTTP_CALLBACK_STATUS_SENDREQUEST_COMPLETE => Said::Sent,
        // SAFETY: for this status `info` points at the count of bytes written, a DWORD.
        WINHTTP_CALLBACK_STATUS_WRITE_COMPLETE => Said::Written(unsafe { info.cast::<u32>().read_unaligned() }),
        WINHTTP_CALLBACK_STATUS_HEADERS_AVAILABLE => Said::Headers,
        // SAFETY: for this status `info` points at the count of bytes there, a DWORD.
        WINHTTP_CALLBACK_STATUS_DATA_AVAILABLE => Said::Available(unsafe { info.cast::<u32>().read_unaligned() }),
        // Told for each part sent, a proxy's among them: the last one counts.
        WINHTTP_CALLBACK_STATUS_SENDING_REQUEST | WINHTTP_CALLBACK_STATUS_REQUEST_SENT => {
            shared.lock().went = (status == WINHTTP_CALLBACK_STATUS_REQUEST_SENT).then(Instant::now);
            return;
        }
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
    let at = Instant::now();
    if matches!(said, Said::Written(_)) {
        state.written = Some(at);
    }
    state.said = Some((said, at));
    shared.changed.notify_all();
}

/// What WinHTTP and the callback may touch until the last callback.
struct Buffers {
    shared: Arc<Shared>,
    /// The headers sent.
    headers: Vec<u16>,
    /// The round of the body being sent.
    out: Vec<u8>,
    /// The round of the answer being read.
    got: Vec<u8>,
}

/// The request's handle with its callback set. Dropped, it is closed (which ends a step under way), the last callback
/// waited for and the buffers let go.
struct Request {
    handle: *mut c_void,
    buffers: ManuallyDrop<Buffers>,
}

impl Request {
    /// Takes the handle over: the context first, then the callback, so every callback finds its `Shared`. When either
    /// cannot be set no callback will come, and the handle is closed as any other.
    fn new(handle: Handle, headers: Vec<u16>) -> Result<Request, FetchError> {
        let shared = Arc::new(Shared::default());
        let context = Arc::as_ptr(&shared) as usize;
        // SAFETY: an open request handle; the `Request` this makes keeps `shared` until the last callback.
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
        let buffers = Buffers { shared, headers, out: Vec::new(), got: vec![0; CHUNK as usize] };
        Ok(Request { handle: raw, buffers: ManuallyDrop::new(buffers) })
    }

    fn context(&self) -> usize {
        Arc::as_ptr(&self.buffers.shared) as usize
    }

    fn wait(&self, began: Instant, patience: Duration, cancelled: &dyn Fn() -> bool, error: fn(String) -> FetchError) -> Result<Said, FetchError> {
        self.buffers.shared.wait(began, patience, cancelled, error)
    }
}

impl Drop for Request {
    fn drop(&mut self) {
        // SAFETY: the handle is this value's alone and closed once.
        if unsafe { WinHttpCloseHandle(self.handle) }.is_err() {
            // Still open, so WinHTTP may still use the buffers: they stay for as long as the program runs.
            return;
        }
        let mut state = self.buffers.shared.lock();
        while !state.closed {
            state = self.buffers.shared.changed.wait(state).unwrap_or_else(PoisonError::into_inner);
        }
        drop(state);
        // SAFETY: dropped once, here, and used no more; the last callback has come.
        unsafe { ManuallyDrop::drop(&mut self.buffers) };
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
/// `patience` is how long the server may take over its answer's headers, whole, and over each round of its body, before the request ends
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
    // SAFETY: each call gets handles this function made, strings it only reads during the call, and the buffers of the
    // `Request`, which keeps them until WinHTTP is done with them; one is changed only with no step under way.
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
        let mut request = Request::new(Handle(request), lines.encode_utf16().collect())?;
        let off = WINHTTP_DISABLE_COOKIES | WINHTTP_DISABLE_REDIRECTS | WINHTTP_DISABLE_AUTHENTICATION;
        WinHttpSetOption(Some(request.handle), WINHTTP_OPTION_DISABLE_FEATURE, Some(&off.to_ne_bytes())).map_err(|e| FetchError::Session(e.message()))?;
        WinHttpSetOption(Some(request.handle), WINHTTP_OPTION_AUTOLOGON_POLICY, Some(&WINHTTP_AUTOLOGON_SECURITY_LEVEL_HIGH.to_ne_bytes()))
            .map_err(|e| FetchError::Session(e.message()))?;
        WinHttpSetOption(Some(request.handle), WINHTTP_OPTION_RECEIVE_RESPONSE_TIMEOUT, Some(&past.to_ne_bytes())).map_err(|e| FetchError::Session(e.message()))?;
        let lines = &request.buffers.headers;
        let began = Instant::now();
        WinHttpSendRequest(request.handle, (!lines.is_empty()).then_some(&lines[..]), None, 0, total, request.context()).map_err(|e| FetchError::Send(e.message()))?;
        let shared = request.buffers.shared.clone();
        let answering = |s: &State| s.went.filter(|_| body.is_empty()).map(|at| (at, patience, FetchError::Receive as fn(String) -> FetchError));
        shared.wait_until(&|s| answering(s).unwrap_or((began, SENDING, FetchError::Send)), cancelled)?;
        for part in body.chunks(CHUNK as usize) {
            // A round already done is taken without a look at `cancelled` ([`Shared::wait`]).
            if cancelled() {
                return Err(FetchError::Cancelled);
            }
            let out = &mut request.buffers.out;
            out.clear();
            out.extend_from_slice(part);
            let from = out.as_ptr().cast();
            let began = Instant::now();
            WinHttpWriteData(request.handle, Some(from), part.len() as u32, std::ptr::null_mut()).map_err(|e| FetchError::Send(e.message()))?;
            if request.wait(began, SENDING, cancelled, FetchError::Send)? != Said::Written(part.len() as u32) {
                return Err(FetchError::Send("the body was not sent whole".into()));
            }
        }
        // From when the body was sent, not from when this thread got to it.
        let began = shared.lock().written.unwrap_or_else(Instant::now);
        WinHttpReceiveResponse(request.handle, std::ptr::null_mut()).map_err(|e| FetchError::Receive(e.message()))?;
        shared.wait_until(&|s| answering(s).unwrap_or((began, patience, FetchError::Receive)), cancelled)?;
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
            // Asked first how much is there: a read alone is done only once its buffer is full, however long that takes.
            let began = Instant::now();
            WinHttpQueryDataAvailable(request.handle, std::ptr::null_mut()).map_err(|e| FetchError::Read(e.message()))?;
            let there = match request.wait(began, patience, cancelled, FetchError::Read)? {
                Said::Available(n) => n.min(CHUNK),
                other => return Err(FetchError::Read(format!("an answer out of turn: {other:?}"))),
            };
            if there == 0 {
                return Ok(PluginResponse { status, headers, body: got });
            }
            let to = request.buffers.got.as_mut_ptr().cast();
            let began = Instant::now();
            WinHttpReadData(request.handle, to, there, std::ptr::null_mut()).map_err(|e| FetchError::Read(e.message()))?;
            let n = match request.wait(began, patience, cancelled, FetchError::Read)? {
                Said::Read(n) => n as usize,
                other => return Err(FetchError::Read(format!("an answer out of turn: {other:?}"))),
            };
            if n == 0 {
                return Ok(PluginResponse { status, headers, body: got });
            }
            if !keep(got.len() + n) {
                return Err(FetchError::TooLarge);
            }
            got.extend_from_slice(&request.buffers.got[..n]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn never() -> bool {
        false
    }

    #[test]
    fn a_step_done_after_the_wait_is_as_one_not_done() {
        let patience = Duration::from_millis(20);
        let shared = Shared::default();
        let began = Instant::now();
        for (after, ends) in [(30, false), (20, true), (0, true)] {
            // Looked at only later, as by a thread that was held up: what counts is when it was asked for and done.
            shared.lock().said = Some((Said::Headers, began + Duration::from_millis(after)));
            let r = shared.wait(began, patience, &never, FetchError::Receive);
            assert!(if ends { r == Ok(Said::Headers) } else { matches!(r, Err(FetchError::Receive(_))) }, "{after} ms: {r:?}");
        }
    }

    /// The answer's time starts when the last round went out: a thread held up between that and asking for the answer
    /// gives the server no more.
    #[test]
    fn the_moment_a_round_was_written_outlives_the_look_at_it() {
        let shared = Shared::default();
        let context = std::ptr::from_ref(&shared) as usize;
        let mut n = 5u32;
        // SAFETY: the context is a `Shared` that lives through the call, and `info` points at the count of bytes.
        unsafe { said(std::ptr::null_mut(), context, WINHTTP_CALLBACK_STATUS_WRITE_COMPLETE, (&raw mut n).cast(), 4) };
        let told = shared.lock().said.map(|(_, at)| at);
        assert_eq!(shared.wait(Instant::now(), LOOK, &never, FetchError::Send), Ok(Said::Written(5)));
        let state = shared.lock();
        assert!(state.said.is_none() && state.written.is_some() && state.written == told);
    }

    #[test]
    fn a_look_does_not_go_past_the_end_of_the_wait() {
        assert_eq!(next_look(Duration::from_secs(1)), Some(LOOK));
        assert_eq!(next_look(Duration::from_millis(5)), Some(Duration::from_millis(5)));
        assert_eq!(next_look(Duration::ZERO), None);
        let shared = Shared::default();
        assert!(matches!(shared.wait(Instant::now(), Duration::from_millis(5), &never, FetchError::Read), Err(FetchError::Read(_))));
    }

    /// A handle that does not close may still be used by WinHTTP, and so may the buffers.
    #[test]
    fn the_buffers_of_a_handle_that_does_not_close_are_never_let_go() {
        let shared = Arc::new(Shared::default());
        let held = Arc::downgrade(&shared);
        let buffers = Buffers { shared, headers: Vec::new(), out: Vec::new(), got: Vec::new() };
        drop(Request { handle: std::ptr::null_mut(), buffers: ManuallyDrop::new(buffers) });
        assert!(held.upgrade().is_some());
    }
}
