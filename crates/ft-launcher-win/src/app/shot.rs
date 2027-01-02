//! Screenshot supervision. Only the worker owns the process and the monitor.
//! The UI sends commands and handles posted replies, including the decision to
//! resume WM_CLOSE after the child has gone.
use ft_common::tr;
use ft_shot_core::{
    notice::{HostNotice, Notice},
    ocr::Languages,
    watch::{Choice, Effect, Event, EventSource, Monitor, Status},
    wire::{self, body_len, Action, Error, FromHelper, ProgramName, SaveOptions, ToHelper},
};
use ft_win_common::child::{self, Writer};
use std::{
    cell::RefCell,
    fs::File,
    io,
    os::windows::io::AsRawHandle,
    sync::{
        atomic::{AtomicU32, Ordering},
        mpsc::{channel, Receiver, RecvTimeoutError, Sender},
        Arc, Mutex,
    },
    time::Duration,
};
use windows::Win32::{
    Foundation::{HANDLE, HWND, LPARAM, WPARAM},
    UI::WindowsAndMessaging::{PostMessageW, WM_APP},
};

pub use ft_shot_core::wire::TEST_ACTIONS;
pub(super) mod beside;
pub(super) mod launcher;

#[derive(Default)]
struct Options {
    #[cfg(feature = "shot-test-actions")]
    crash_on_start: bool,
}

impl Options {
    /// The absolute path is also passed as lpApplicationName. No shell, PATH
    /// lookup, working-directory search or inherited handle values in argv.
    fn target(&self, host: &std::path::Path) -> (std::path::PathBuf, Vec<u16>) {
        use std::os::windows::ffi::OsStrExt;
        let path = host.with_file_name("ft-screenshot.exe");
        let mut line = vec![b'"' as u16];
        line.extend(path.as_os_str().encode_wide());
        line.push(b'"' as u16);
        #[cfg(feature = "shot-test-actions")]
        if self.crash_on_start {
            line.extend(" --crash-on-start".encode_utf16());
        }
        line.extend(ft_win_common::crash::tells_line().encode_wide());
        line.push(0);
        (path, line)
    }
}

enum Command {
    Launcher {
        ticket: u64,
        run: Option<ToHelper>,
    },
    Run(ToHelper),
    /// The process in use, for the run that comes next. Its name is in its file, which is not for the UI to read.
    InUse(u32),
    Control(Event),
    #[cfg(feature = "shot-test-actions")]
    CrashOnStart(bool),
}

#[derive(Debug, PartialEq, Eq)]
enum Reply {
    Status(Status),
    /// How many pins there are, and how many of them are hidden.
    Pins(u32, u32),
    Dispatched(u64, bool),
    Notice(HostNotice),
    Made(wire::Made),
    Languages(Option<Languages>),
    /// Changed in a result window.
    Recognition(ft_shot_core::ocr::Recognition),
    /// Changed on the bar of a recording.
    RecordSwitches(ft_shot_core::record::Switches),
    /// What the recordings have now: a new helper got it, or it was changed on the sound panel.
    Sounds(ft_shot_core::record::Sounds),
    /// The same for what is chosen beside a recording.
    Choices(ft_shot_core::record::Choices),
    Confirm(EventSource, bool),
    Close,
    #[cfg(feature = "shot-test-actions")]
    Snapshot(u32, ft_shot_core::wire::State),
}

/// Read at most the bytes currently available. A partial frame (including just
/// its length) must never block the timer or the user's End command.
trait Child: Sized {
    #[cfg(feature = "shot-test-actions")]
    fn pid(&self) -> u32;
    fn launch(options: &Options) -> io::Result<Self>;
    fn incoming(&mut self) -> &mut File;
    fn send(&mut self, frame: Vec<u8>, run: bool) -> io::Result<()>;
    fn exited(&self) -> bool;
    fn kill(&mut self);
    fn overlay_hung(&self, window: u64) -> bool;
    fn any_hung(&mut self) -> bool;
}

#[derive(Default)]
struct Input {
    bytes: Vec<u8>,
    done: bool,
}

impl Input {
    fn next(&mut self, child: &mut impl Child) -> Option<Result<FromHelper, Error>> {
        let mut buf = [0; 4096];
        while !self.done {
            let end = if self.bytes.len() < 4 {
                4
            } else {
                match body_len(&self.bytes) {
                    Ok(n) => 4 + n,
                    Err(e) => {
                        self.done = true;
                        return Some(Err(e));
                    }
                }
            };
            let remaining = end - self.bytes.len();
            if remaining == 0 {
                let result = FromHelper::decode(&self.bytes);
                self.bytes.clear();
                self.done = result.is_err();
                return Some(result);
            }
            let size = remaining.min(buf.len());
            match Self::read_available(child.incoming(), &mut buf[..size]) {
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Ok(0) | Err(_) => {
                    self.done = true;
                    // A clean EOF is classified by the process wait, after
                    // any last idle_exit or mismatch has been consumed.
                    return (!self.bytes.is_empty()).then_some(Err(Error::Truncated));
                }
                Ok(n) => self.bytes.extend_from_slice(&buf[..n]),
            }
        }
        None
    }

    fn read_available(pipe: &mut File, dst: &mut [u8]) -> io::Result<usize> {
        use std::io::Read;
        use windows::Win32::System::Pipes::PeekNamedPipe;
        let mut available = 0;
        // SAFETY: this worker is the only reader, so the bytes reported
        // available cannot be consumed by any other thread before read.
        // https://learn.microsoft.com/en-us/windows/win32/api/namedpipeapi/nf-namedpipeapi-peeknamedpipe
        unsafe {
            PeekNamedPipe(
                HANDLE(pipe.as_raw_handle()),
                None,
                0,
                None,
                Some(&mut available),
                None,
            )?;
        }
        if available == 0 {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        let n = dst.len().min(available as usize);
        pipe.read(&mut dst[..n])
    }
}

/// Every press asks for a pin of its own (SC-EDGE-913), as does every picture. A repeat of any other
/// action before the helper has answered is dropped.
fn counts_each(run: &ToHelper) -> bool {
    matches!(
        run,
        ToHelper::Run {
            action: Action::PinClipboard,
            ..
        } | ToHelper::PinPicture { .. }
    )
}

fn invocation(run: &ToHelper) -> Event {
    if counts_each(run) {
        Event::InvokeEach
    } else {
        Event::Invoke
    }
}

/// Runs kept for a helper that is not ready. They are sent in one go, together
/// with up to four other messages, and the writer holds nine.
const PENDING: usize = 5;

struct Supervisor<C> {
    save_options: Arc<Mutex<Option<SaveOptions>>>,
    monitor: Monitor,
    child: Option<C>,
    input: Input,
    pending: Vec<ToHelper>,
    awaiting_state: Vec<Action>,
    program: Option<ProgramName>,
    options: Options,
    reply: Box<dyn Fn(Reply)>,
    log: fn(&'static str),
    closing: Option<u64>,
}

impl<C: Child> Supervisor<C> {
    fn new(reply: impl Fn(Reply) + 'static, log: fn(&'static str)) -> Self {
        Self {
            monitor: Monitor::new(true),
            save_options: Arc::default(),
            child: None,
            input: Input::default(),
            pending: Vec::new(),
            awaiting_state: Vec::new(),
            program: None,
            options: Options::default(),
            reply: Box::new(reply),
            log,
            closing: None,
        }
    }

    fn step(&mut self, now: u64, command: Option<Command>) {
        // Snapshot the wait first. When it is signalled, all the child's
        // writes precede this drain. Otherwise check again next iteration.
        let exited = self.child.as_ref().is_some_and(Child::exited);
        // Before a Ready in the pipe, which passes these settings on and then
        // the pending Run.
        let command = match command {
            Some(Command::Control(
                event @ (Event::Recognition(_) | Event::Interface(_) | Event::Sounds(_) | Event::Choices(_)),
            )) => {
                self.handle(now, event, None);
                None
            }
            other => other,
        };
        while let Some(msg) = self.child.as_mut().and_then(|c| self.input.next(c)) {
            #[cfg(feature = "shot-test-actions")]
            if let Ok(FromHelper::State(state)) = &msg {
                self.snapshot(*state);
            }
            self.handle(now, Event::Message(msg), None);
        }
        if exited {
            #[cfg(feature = "shot-test-actions")]
            if self.child.as_ref().is_some_and(|child| child.pid() != 0) {
                (self.reply)(Reply::Snapshot(0, Default::default()));
            }
            self.handle(now, Event::Exited, None);
        }
        match command {
            Some(Command::InUse(process)) => {
                self.program = ft_clip_win::engine::source_of_process(process).map(ProgramName);
            }
            Some(Command::Launcher { ticket, run }) => {
                let run = run.map(|run| self.named(run));
                let event = run.as_ref().map_or(Event::EndPlugin, invocation);
                let accepted = self.handle(now, event, run);
                (self.reply)(Reply::Dispatched(ticket, accepted));
            }
            Some(Command::Run(run)) => {
                let run = self.named(run);
                self.handle(now, invocation(&run), Some(run));
            }
            Some(Command::Control(event)) => {
                // One snapshot for a manual close, disable or shutdown query.
                // Never enumerate on a timer or in the UI's window procedure.
                if matches!(event, Event::Request(_) | Event::QueryShutdown) {
                    if let Some(child) = &mut self.child {
                        let hung = child.any_hung();
                        self.handle(now, Event::OtherHung(hung), None);
                    }
                }
                let manual = matches!(
                    event,
                    Event::Request(EventSource::HostExit) | Event::Answer(Choice::Confirm)
                );
                self.handle(now, event, None);
                if self.monitor.status() == Status::Exiting && manual {
                    self.closing.get_or_insert(now);
                }
            }
            #[cfg(feature = "shot-test-actions")]
            Some(Command::CrashOnStart(on)) => self.options.crash_on_start = on,
            None => {}
        }
        if self.child.is_some() {
            self.handle(now, Event::Tick, None);
        }
        // A stalled kernel wait cannot strand the host. The first second
        // belongs to cooperative quit, then kill, then the job closes on exit.
        if self.closing.is_some_and(|since| {
            self.child.is_none() || now.saturating_sub(since) >= ft_shot_core::watch::EXIT_WAIT
        }) {
            self.closing = None;
            (self.reply)(Reply::Close);
        }
    }

    fn named(&mut self, mut run: ToHelper) -> ToHelper {
        if let ToHelper::Run { program, .. } = &mut run {
            *program = self.program.take();
        }
        run
    }

    #[cfg(feature = "shot-test-actions")]
    fn snapshot(&self, state: ft_shot_core::wire::State) {
        if let Some(child) = &self.child {
            if child.pid() != 0 {
                (self.reply)(Reply::Snapshot(child.pid(), state));
            }
        }
    }

    fn handle(&mut self, now: u64, event: Event, mut run: Option<ToHelper>) -> bool {
        let mut accepted = false;
        let exited = matches!(event, Event::Exited);
        if matches!(
            event,
            Event::Exited | Event::Message(Ok(FromHelper::State(_)))
        ) {
            self.awaiting_state.clear();
        }
        // Text in pictures is not read meanwhile (15's REQ-1528).
        match &event {
            Event::Message(Ok(FromHelper::State(s))) => {
                crate::shots::capturing(s.overlay, s.recording);
                super::health::shot_works(s.overlay || s.recording || s.recognizing || s.gif);
            }
            Event::Exited => {
                crate::shots::capturing(false, false);
                super::health::shot_works(false);
            }
            _ => {}
        }
        let effects = self.monitor.handle(now, event);
        if exited {
            // Retire the old PID before a deferred StartHelper can publish its replacement.
            self.child = None;
            self.input = Input::default();
        }
        if self.monitor.status() != Status::Enabled {
            self.pending.clear();
        }
        for effect in effects {
            match effect {
                Effect::DeferAction => {
                    self.pending = run.take().into_iter().collect();
                    accepted = true;
                }
                Effect::DeferAnother => {
                    if self.pending.len() < PENDING {
                        self.pending.extend(run.take());
                        accepted = true;
                    }
                }
                Effect::StartHelper | Effect::StartForQuery => {
                    if effect == Effect::StartForQuery || run.is_some() {
                        self.pending = run.take().into_iter().collect();
                    }
                    match C::launch(&self.options) {
                        Ok(child) => {
                            accepted = true;
                            self.child = Some(child);
                            #[cfg(feature = "shot-test-actions")]
                            self.snapshot(Default::default());
                            self.handle(now, Event::Started, None);
                        }
                        Err(_) => {
                            self.pending.clear();
                            (self.log)("shot.launch_failed");
                            (self.reply)(Reply::Notice(HostNotice::StartupFailed));
                            self.handle(now, Event::LaunchFailed, None);
                        }
                    }
                }
                Effect::Send(msg) => {
                    self.send(msg);
                }
                Effect::SaveContext { id, previous } => {
                    let options = self.save_options.lock().unwrap().clone();
                    self.send(ToHelper::SaveContext {
                        id,
                        previous,
                        options,
                    });
                }
                Effect::Ready => {
                    for msg in std::mem::take(&mut self.pending) {
                        self.send(msg);
                    }
                }
                Effect::Allow => {
                    if let Some(msg) = run.take() {
                        accepted = self.send(msg);
                    }
                }
                Effect::PollHung(window) => {
                    if let Some(child) = &self.child {
                        let hung = child.overlay_hung(window);
                        self.handle(now, Event::OverlayHung { window, hung }, None);
                    }
                }
                Effect::Kill => {
                    if let Some(child) = &mut self.child {
                        accepted = true;
                        child.kill();
                    }
                }
                Effect::Log(e) => (self.log)(match e {
                    Error::Oversize => "shot.oversize",
                    Error::Truncated => "shot.truncated",
                    Error::Trailing => "shot.trailing",
                    Error::InvalidMessage => "shot.invalid_message",
                }),
                Effect::Languages(list) => (self.reply)(Reply::Languages(list)),
                Effect::Recognition(prefs) => (self.reply)(Reply::Recognition(prefs)),
                Effect::RecordSwitches(switches) => (self.reply)(Reply::RecordSwitches(switches)),
                Effect::Sounds(sounds) => (self.reply)(Reply::Sounds(sounds)),
                Effect::Choices(choices) => (self.reply)(Reply::Choices(choices)),
                Effect::Notify(notice) => (self.reply)(Reply::Notice(notice)),
                Effect::Made(made) => (self.reply)(Reply::Made(made)),
                Effect::Confirm {
                    source,
                    hung,
                    default,
                } => {
                    debug_assert_eq!(default, Choice::Cancel);
                    (self.reply)(Reply::Confirm(source, hung));
                }
            }
        }
        accepted
    }

    fn send(&mut self, msg: ToHelper) -> bool {
        let action = match &msg {
            ToHelper::Run { action, .. }
                if self.awaiting_state.contains(action) && !counts_each(&msg) =>
            {
                return false
            }
            ToHelper::Run { action, .. } => Some(*action),
            _ => None,
        };
        if let Some(child) = &mut self.child {
            match msg.encode() {
                Ok(bytes) => {
                    if child
                        .send(bytes, matches!(msg, ToHelper::Run { .. }))
                        .is_err()
                    {
                        (self.log)("shot.write_failed");
                    } else {
                        if let Some(action) = action {
                            self.awaiting_state.push(action);
                            #[cfg(feature = "shot-test-actions")]
                            RUN_COUNT.fetch_add(1, Ordering::Relaxed);
                        }
                        return true;
                    }
                }
                Err(_) => (self.log)("shot.invalid_outbound"),
            }
        }
        false
    }
}

// The UI guard needs only the PID. The monitor owns the sole live process slot.
static SHOT_PID: AtomicU32 = AtomicU32::new(0);

/// The process of the screenshot program, 0 while there is none.
pub(crate) fn pid() -> u32 {
    SHOT_PID.load(Ordering::SeqCst)
}

pub(crate) fn is_shot_process(pid: u32) -> bool {
    pid != 0 && SHOT_PID.load(Ordering::SeqCst) == pid
}

/// The helper, with its PID published for the UI guard while it is held.
struct Process(child::Process);

impl Drop for Process {
    fn drop(&mut self) {
        // Clear before Rust drops the handle, including on monitor shutdown.
        SHOT_PID.store(0, Ordering::SeqCst);
    }
}

impl Process {
    fn new(process: child::Process) -> Self {
        SHOT_PID.store(process.id(), Ordering::SeqCst);
        Self(process)
    }

    fn kill(&self) {
        // The monitor continues to poll exited() through EXIT_WAIT and retains
        // the slot even after a timeout, until the process is actually signalled.
        if self.0.kill().is_err() && !self.0.exited() {
            super::log("shot.terminate_failed");
        }
    }

    fn hung(&self, hwnd: HWND) -> bool {
        use windows::Win32::UI::WindowsAndMessaging::{GetWindowThreadProcessId, IsHungAppWindow};
        // https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-getwindowthreadprocessid
        // https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-ishungappwindow
        let mut pid = 0;
        // SAFETY: check ownership even for an overlay ID from the pipe. No
        // window messages, control inspection, text reads or modifications.
        unsafe {
            GetWindowThreadProcessId(hwnd, Some(&mut pid)) != 0
                && pid == self.0.id()
                && IsHungAppWindow(hwnd).as_bool()
        }
    }

    fn any_hung(&self) -> bool {
        use windows::{core::BOOL, Win32::UI::WindowsAndMessaging::EnumWindows};
        struct Scan<'a> {
            child: &'a Process,
            found: bool,
        }
        unsafe extern "system" fn visit(hwnd: HWND, data: LPARAM) -> BOOL {
            // SAFETY: the synchronous enumeration below supplies this context.
            let scan = unsafe { &mut *(data.0 as *mut Scan<'_>) };
            scan.found = scan.child.hung(hwnd);
            BOOL::from(!scan.found)
        }
        // https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-enumwindows
        let mut scan = Scan {
            child: self,
            found: false,
        };
        // SAFETY: stack context and the child's owned handle outlive all callbacks.
        unsafe {
            let _ = EnumWindows(Some(visit), LPARAM(std::ptr::from_mut(&mut scan) as isize));
        }
        scan.found
    }
}

struct Helper {
    process: Process,
    incoming: File,
    outgoing: Writer,
    _job: Option<child::Job>,
}

impl Child for Helper {
    #[cfg(feature = "shot-test-actions")]
    fn pid(&self) -> u32 {
        self.process.0.id()
    }

    fn launch(options: &Options) -> io::Result<Self> {
        let (path, line) = options.target(&std::env::current_exe()?);
        let job = child::Job::new()
            .map_err(|_| super::log("shot.job_unavailable"))
            .ok();
        let started = child::start(&path, line, None, job.as_ref(), "shot-writer")?;
        Ok(Self {
            process: Process::new(started.process),
            incoming: started.incoming,
            outgoing: started.outgoing,
            _job: job,
        })
    }

    fn incoming(&mut self) -> &mut File {
        &mut self.incoming
    }

    fn send(&mut self, frame: Vec<u8>, run: bool) -> io::Result<()> {
        if run {
            // SAFETY: only the child we created, whose handle is still held.
            // https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-allowsetforegroundwindow
            unsafe {
                let _ = windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(
                    self.process.0.id(),
                );
            }
        }
        self.outgoing.enqueue(frame)
    }

    fn exited(&self) -> bool {
        self.process.0.exited()
    }
    fn kill(&mut self) {
        self.process.kill();
    }
    fn overlay_hung(&self, window: u64) -> bool {
        self.process.hung(HWND(window as *mut _))
    }
    fn any_hung(&mut self) -> bool {
        self.process.any_hung()
    }
}

fn now_ms() -> u64 {
    use windows::Win32::System::WindowsProgramming::QueryUnbiasedInterruptTime;
    // https://learn.microsoft.com/en-us/windows/win32/api/realtimeapiset/nf-realtimeapiset-queryunbiasedinterrupttime
    let mut ticks = 0;
    // SAFETY: valid output for the count of awake 100 ns intervals.
    unsafe {
        let _ = QueryUnbiasedInterruptTime(&mut ticks);
    }
    ticks / 10_000
}

pub(super) fn start(hwnd: HWND) {
    start_worker::<Helper>(hwnd, now_ms);
}

pub(super) const WM_SHOT: u32 = WM_APP + 0x3F;

struct Mailbox {
    save_options: Arc<Mutex<Option<SaveOptions>>>,
    commands: Sender<Command>,
    replies: Receiver<Reply>,
}

thread_local! {
    static MAIL: RefCell<Option<Mailbox>> = const { RefCell::new(None) };
    #[cfg(feature = "shot-test-actions")]
    static SNAPSHOT: std::cell::Cell<(u32, ft_shot_core::wire::State)> = Default::default();
    #[cfg(feature = "shot-test-actions")]
    static EXITS: std::cell::Cell<isize> = const { std::cell::Cell::new(0) };
}

fn start_worker<C: Child>(hwnd: HWND, clock: fn() -> u64) {
    let save_options = Arc::default();
    let shared = Arc::clone(&save_options);
    let (commands, rx) = channel();
    let (tx, replies) = channel();
    let enabled = launcher::status().actions_and_hotkeys();
    let target = hwnd.0 as usize;
    let worker = move || {
        let post = move |reply| {
            if tx.send(reply).is_ok() {
                // SAFETY: only wake our own window. No pointer or data rides in the message.
                let hwnd = HWND(target as *mut _);
                if unsafe { PostMessageW(Some(hwnd), WM_SHOT, WPARAM(0), LPARAM(0)) }.is_err() {
                    super::log("shot.post_failed");
                }
            }
        };
        let mut s = Supervisor::<C>::new(post, super::log);
        s.save_options = shared;
        s.monitor = Monitor::new(enabled);
        loop {
            let command = if s.child.is_none() {
                match rx.recv() {
                    Ok(c) => Some(c),
                    Err(_) => break,
                }
            } else {
                match rx.recv_timeout(Duration::from_millis(10)) {
                    Ok(c) => Some(c),
                    Err(RecvTimeoutError::Timeout) => None,
                    Err(RecvTimeoutError::Disconnected) => break,
                }
            };
            let (status, pins) = (s.monitor.status(), s.monitor.pins());
            s.step(clock(), command);
            if s.monitor.status() != status {
                (s.reply)(Reply::Status(s.monitor.status()));
            }
            let (all, hidden) = s.monitor.pins();
            if (all, hidden) != pins {
                (s.reply)(Reply::Pins(all, hidden));
            }
        }
    };
    let started = std::thread::Builder::new()
        .name("shot-monitor".into())
        .spawn(worker);
    if started.is_ok() {
        MAIL.with(|m| {
            m.replace(Some(Mailbox {
                commands,
                replies,
                save_options,
            }))
        });
    } else {
        super::log("shot.worker_failed");
    }
}

pub(super) fn update_save_options(settings: &ft_shot_core::settings::Settings) {
    // The folders among them are searched.
    super::shots::follow_soon();
    MAIL.with(|m| {
        if let Some(mail) = m.borrow().as_ref() {
            *mail.save_options.lock().unwrap() = Some(settings.into());
        }
    });
}

/// Not part of `update_save_options`: the helper cannot ask for these.
pub(super) fn update_recognition(settings: &ft_shot_core::settings::Settings) {
    submit(Command::Control(Event::Recognition(settings.recognition())));
}

/// The language of the interface, for the helper's windows (04's REQ-442).
pub(super) fn update_language(language: ft_common::lang::Lang) {
    submit(Command::Control(Event::Interface(language)));
}

pub(super) fn stop() {
    MAIL.with(|m| m.take());
}

fn submit(command: Command) -> bool {
    MAIL.with(|m| {
        m.borrow()
            .as_ref()
            .is_some_and(|mail| mail.commands.send(command).is_ok())
    })
}

/// The program in use for the next run (15's REQ-1505): that of the window in front, or of the one before it when that is
/// FinalTools' own input window. A pin in front hides which one it is.
fn tell_in_use(window: u64) {
    use windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId;
    let front = HWND(window as *mut _);
    let window = if crate::dialogs::counts_as_ours(front) {
        super::with(|a| a.surface.origin()).flatten().unwrap_or_default()
    } else {
        front
    };
    let mut process = 0;
    // SAFETY: a plain query. It leaves the 0 for a window that is gone.
    unsafe { GetWindowThreadProcessId(window, Some(&mut process)) };
    submit(Command::InUse(if is_shot_process(process) { 0 } else { process }));
}

pub(super) fn invoke(
    action: ft_shot_core::wire::Action,
    trigger_window: u64,
    settings: ft_shot_core::settings::Settings,
) {
    tell_in_use(trigger_window);
    submit(Command::Run(ToHelper::Run {
        action,
        trigger_window,
        settings: Box::new(settings),
        ends: super::with(launcher::ends).unwrap_or_default(),
        program: None,
    }));
}

/// Pins a picture that is already known (15's REQ-1523). `own` is the record of it, if it is a screenshot of ours, and `window`
/// the one in front at the summon. False if nothing comes of it; the extension tells itself of a picture it cannot use.
pub(crate) fn pin(source: ft_shots_core::wire::Source, own: Option<&ft_shots_core::record::Own>, window: u64) -> bool {
    if !launcher::status().actions_and_hotkeys() {
        return false;
    }
    let Some(topmost) = super::with(|a| a.screenshot.values.topmost) else { return false };
    submit(Command::Run(ToHelper::PinPicture {
        picture: wire::Picture(source),
        trigger_window: window,
        topmost,
        taken: own.and_then(taken),
    }))
}

fn taken(own: &ft_shots_core::record::Own) -> Option<wire::Taken> {
    use ft_shots_core::Class;
    let kind = match own.class {
        Class::Shot => wire::Kind::Shot,
        Class::LongShot => wire::Kind::LongShot,
        Class::Film | Class::Picture => return None,
    };
    Some(wire::Taken { kind, program: own.program.clone().map(ProgramName) })
}

impl From<wire::Made> for super::shots::Made {
    fn from(made: wire::Made) -> Self {
        use super::shots::Out;
        use ft_shots_core::Class;
        Self {
            class: match made.kind {
                wire::Kind::Shot => Class::Shot,
                wire::Kind::LongShot => Class::LongShot,
                wire::Kind::Film => Class::Film,
            },
            at: made.at,
            program: made.program.map(|name| name.0),
            length_ms: made.length_ms,
            out: match made.out {
                wire::Out::Saved(file) => Out::Saved(file),
                wire::Out::Copied(seq) => Out::Copied { seq },
            },
        }
    }
}

/// The answer arrives as a reply, also when the helper cannot be started.
pub(super) fn query_languages() -> bool {
    submit(Command::Control(Event::QueryLanguages))
}

pub(super) fn request_close() -> bool {
    submit(Command::Control(Event::Request(EventSource::HostExit)))
}

pub(super) fn session(ending: bool) {
    submit(Command::Control(if ending {
        Event::Shutdown
    } else {
        Event::QueryShutdown
    }));
}

pub(super) fn on_reply() {
    // Do not hold the mailbox borrow across the nested confirmation loop.
    while let Some(reply) = MAIL.with(|m| m.borrow().as_ref()?.replies.try_recv().ok()) {
        match reply {
            Reply::Status(status) => {
                launcher::changed(status);
                crate::centre::screenshot::ask_languages();
            }
            Reply::Pins(all, hidden) => launcher::pins_changed((all, hidden)),
            Reply::Made(made) => super::shots::made(made.into()),
            Reply::Languages(list) => crate::centre::screenshot::answer_languages(list),
            Reply::Recognition(prefs) => super::shot_settings::from_result(prefs),
            Reply::RecordSwitches(switches) => super::shot_settings::from_bar(switches),
            Reply::Sounds(sounds) => beside::changed(&sounds),
            Reply::Choices(choices) => beside::changed(&choices),
            Reply::Dispatched(ticket, accepted) => {
                use ft_launcher_core::session::ActionOutcome;
                super::action_finished(
                    ticket,
                    if accepted {
                        ActionOutcome::Done
                    } else {
                        ActionOutcome::Cancelled
                    },
                );
            }
            #[cfg(feature = "shot-test-actions")]
            Reply::Snapshot(pid, state) => {
                SNAPSHOT.with(|s| s.set((pid, state)));
                if pid == 0 {
                    EXITS.with(|n| n.set(n.get() + 1));
                }
            }
            Reply::Notice(HostNotice::Helper(Notice::OcrLanguageInvalid))
                if !super::shot_settings::tell_language_invalid() => {}
            Reply::Notice(notice) => {
                // show_notice would log the complete string, including a saved file name.
                super::place_notice(&notice.text());
            }
            Reply::Confirm(source, hung) => {
                let owner = crate::centre::open_window().unwrap_or_else(|| super::handles().hwnd);
                let (dpi, font) =
                    super::with(|a| (a.font_dpi, a.font)).unwrap_or((96, Default::default()));
                let (title, ok) = match source {
                    EventSource::Disable => (tr!("停用截图与贴图", "Turn Off Screenshots & Pins"), tr!("停用", "Turn Off")),
                    EventSource::HostExit => (tr!("退出 FinalTools", "Quit FinalTools"), tr!("退出", "Quit")),
                };
                let body = if hung {
                    tr!("截图扩展没有响应，继续可能会丢失贴图和未保存的修改。确定继续吗？", "The screenshot extension isn’t responding. If you continue, pins and unsaved changes may be lost. Continue?")
                } else {
                    tr!("继续会关闭所有贴图，丢失未输出的标注、未完成的长截图和未复制的修改。正在进行的录屏会停止，已录的部分会保留。确定继续吗？", "If you continue, all pins will be closed. Annotations you haven’t exported, any scrolling screenshot in progress, and changes you haven’t copied will be lost. A screen recording in progress will stop, and what was recorded is kept. Continue?")
                };
                #[cfg(feature = "desktop-tests")]
                {
                    super::with(|a| a.dialog_open = Some(title.to_owned()));
                    super::write_test_state();
                }
                let yes = crate::dialogs::ask_confirm(owner, title, body, ok, dpi, font);
                #[cfg(feature = "desktop-tests")]
                {
                    super::with(|a| a.dialog_open = None);
                    super::write_test_state();
                }
                let choice = if yes { Choice::Confirm } else { Choice::Cancel };
                submit(Command::Control(Event::Answer(choice)));
            }
            Reply::Close => {
                super::close_all();
                return;
            }
        }
    }
}

#[cfg(feature = "shot-test-actions")]
pub const WM_TEST_SHOT: u32 = WM_APP + 0x51;

#[cfg(feature = "shot-test-actions")]
static RUN_COUNT: AtomicU32 = AtomicU32::new(0);

/// Acceptance only. WPARAM 1..=5 indexes the shared wire table, 6 ends
/// the helper, 7 toggles crash-on-start (LPARAM), 8 disables, 9 enables.
/// 10..=13 read the latest PID, overlay, pins and hidden pins, 14 counts exits, 15 reports marks.
#[cfg(feature = "shot-test-actions")]
pub(super) fn test_action(id: usize, value: isize) -> isize {
    use ft_shot_core::settings::{Context, Settings};
    use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
    let (pid, state) = SNAPSHOT.with(std::cell::Cell::get);
    match id {
        10 => return pid as isize,
        11 => return state.overlay_window.unwrap_or(0) as isize,
        12 => return state.pins as isize,
        13 => return state.hidden_pins as isize,
        14 => return EXITS.with(std::cell::Cell::get),
        15 => return isize::from(state.unexported_marks),
        #[cfg(feature = "desktop-tests")]
        500..=509 => return super::shot_settings::test_command(id),
        510 => return RUN_COUNT.load(Ordering::Relaxed) as isize,
        _ => {}
    }
    super::log("FT-SHOT-TEST-ACTIONS");
    let command = match id {
        6 => Command::Control(Event::EndPlugin),
        7 => Command::CrashOnStart(value != 0),
        8 => Command::Control(Event::Request(EventSource::Disable)),
        9 => Command::Control(Event::Enable),
        _ => {
            let Some(&action) = TEST_ACTIONS.get(id.wrapping_sub(1)) else {
                return 0;
            };
            // Pure test images. No output is saved and no user settings are read.
            let folder = std::env::temp_dir();
            let settings = Settings::defaults(&Context {
                pictures: &folder.to_string_lossy(),
                videos: r"C:\Videos",
                installed: &|_| false,
            });
            // SAFETY: query only, the foreground window need not survive this call.
            let trigger_window = unsafe { GetForegroundWindow() }.0 as u64;
            Command::Run(ToHelper::Run {
                action,
                trigger_window,
                settings: Box::new(settings),
                ends: Vec::new(),
                program: None,
            })
        }
    };
    submit(command) as isize
}

#[cfg(test)]
mod tests {
    use super::*;
    use ft_shot_core::{
        settings::{Context, Settings},
        watch::{HEARTBEAT_TIMEOUT, POLL, QUIT_GRACE},
        wire::{QuitReason, State, VERSION},
    };
    use std::io::{Read, Write};
    use std::sync::mpsc::{channel, Receiver};
    use std::time::Duration;

    #[test]
    fn fullscreen_helper_is_ours_only_while_its_process_is_held() {
        use crate::guard::{Desk, RULE};
        use ft_prefs_core::dnd::{block, Front, Geometry, Platform, Quiet, Rect, Seen};

        // Exercise Desk's real PID check without opening a window. For Other,
        // supply the full-screen geometry a headless HWND cannot provide.
        let fullscreen = |pid| {
            let mut front = Desk.front(Seen { window: 0, pid });
            if let Front::Other { geometry, .. } = &mut front {
                let monitor = Rect {
                    left: 0,
                    top: 0,
                    right: 1920,
                    bottom: 1080,
                };
                *geometry = Some(Geometry {
                    client: monitor,
                    frame: monitor,
                    monitor,
                    caption: false,
                    sizing_border: false,
                    maximized: false,
                    minimized: false,
                    cloaked: false,
                });
            }
            front
        };
        let quiet = Quiet {
            dnd: true,
            list: &Default::default(),
        };
        let helper = u32::MAX;
        let other = helper - 1;
        // Only ownership and Drop are exercised, so a pipe stands in for the handle.
        let process = Process::new(child::Process::new(child::pipe().unwrap().0.into(), helper));
        assert_eq!(fullscreen(helper), Front::Ours);
        assert!(matches!(fullscreen(other), Front::Other { .. }));
        assert!(block(&fullscreen(other), &quiet, RULE).fullscreen);
        drop(process);
        assert!(!is_shot_process(0));
        assert!(matches!(fullscreen(helper), Front::Other { .. }));
        assert!(block(&fullscreen(helper), &quiet, RULE).fullscreen);
        assert!(block(&fullscreen(other), &quiet, RULE).fullscreen);
    }

    // The peer reads real frames on a separate thread. The test controls when
    // its replies, pipe fragments and process signal become visible.
    struct Fake {
        input: File,
        peer: File,
        output: File,
        received: Receiver<ToHelper>,
        exited: bool,
        killed: bool,
        hung: Option<u64>,
        scans: usize,
    }

    impl Child for Fake {
        #[cfg(feature = "shot-test-actions")]
        fn pid(&self) -> u32 {
            0
        }

        fn launch(_: &Options) -> io::Result<Self> {
            let (input, peer) = child::pipe()?;
            let (mut reader, output) = child::pipe()?;
            let (tx, received) = channel();
            std::thread::spawn(move || {
                let mut header = [0; 4];
                while reader.read_exact(&mut header).is_ok() {
                    let mut frame = header.to_vec();
                    frame.resize(4 + body_len(&header).unwrap(), 0);
                    reader.read_exact(&mut frame[4..]).unwrap();
                    if tx.send(ToHelper::decode(&frame).unwrap()).is_err() {
                        break;
                    }
                }
            });
            Ok(Self {
                input,
                peer,
                output,
                received,
                exited: false,
                killed: false,
                hung: None,
                scans: 0,
            })
        }

        fn incoming(&mut self) -> &mut File {
            &mut self.input
        }

        fn send(&mut self, frame: Vec<u8>, run: bool) -> io::Result<()> {
            assert_eq!(
                run,
                matches!(ToHelper::decode(&frame), Ok(ToHelper::Run { .. }))
            );
            self.output.write_all(&frame)
        }

        fn exited(&self) -> bool {
            self.exited
        }
        fn kill(&mut self) {
            self.killed = true;
        }
        fn overlay_hung(&self, window: u64) -> bool {
            self.hung == Some(window)
        }
        fn any_hung(&mut self) -> bool {
            self.scans += 1;
            self.hung.is_some()
        }
    }

    impl Fake {
        fn bytes(&mut self, data: &[u8]) {
            self.peer.write_all(data).unwrap();
        }
        fn say(&mut self, msg: FromHelper) {
            self.bytes(&msg.encode().unwrap());
        }
        fn recv(&self) -> ToHelper {
            self.received.recv_timeout(Duration::from_secs(2)).unwrap()
        }
    }

    fn run(window: u64) -> ToHelper {
        ToHelper::Run {
            action: Action::Capture,
            trigger_window: window,
            settings: Box::new(Settings::defaults(&Context {
                pictures: r"C:\Pictures",
                videos: r"C:\Videos",
                installed: &|_| false,
            })),
            ends: Vec::new(),
            program: None,
        }
    }

    fn host() -> (Supervisor<Fake>, Receiver<Reply>) {
        let (tx, rx) = channel();
        (Supervisor::new(move |r| tx.send(r).unwrap(), |_| {}), rx)
    }

    impl Supervisor<Fake> {
        fn peer(&mut self) -> &mut Fake {
            self.child.as_mut().unwrap()
        }
        fn ready(&mut self, now: u64) {
            self.step(now, Some(Command::Run(run(1))));
            assert_eq!(self.peer().recv(), ToHelper::Hello { version: VERSION });
            self.peer().say(FromHelper::Ready {});
            self.step(now, None);
            assert_eq!(self.peer().recv(), run(1));
        }
        fn finish(&mut self, now: u64) {
            self.peer().exited = true;
            self.step(now, None);
        }
    }

    #[test]
    fn annotation_preferences_precede_the_first_run_after_idle_exit() {
        use ft_shot_core::annotate::{AnnotatePrefs, Color, Thickness};
        let (mut s, replies) = host();
        s.ready(0);
        let prefs = AnnotatePrefs {
            color: Color::BLUE,
            thickness: Thickness::THICK,
            mask: Thickness::MIN,
        };
        s.peer().say(FromHelper::AnnotatePrefs(prefs));
        s.peer().say(FromHelper::IdleExit {});
        s.finish(30_000);
        s.step(30_001, Some(Command::Run(run(2))));
        assert_eq!(s.peer().recv(), ToHelper::Hello { version: VERSION });
        s.peer().say(FromHelper::Ready {});
        s.step(30_002, None);
        assert_eq!(s.peer().recv(), ToHelper::AnnotatePrefs(prefs));
        assert_eq!(s.peer().recv(), run(2));
        assert!(replies.try_recv().is_err());
        host().0.ready(0);
    }

    fn prefs(tag: Option<&str>) -> ft_shot_core::ocr::Recognition {
        ft_shot_core::ocr::Recognition {
            language: tag.map(str::to_owned),
            ..Default::default()
        }
    }

    /// 15's REQ-1505.
    #[test]
    fn what_was_made_reaches_the_records_as_it_was_told() {
        use crate::app::shots::{Made, Out};
        use ft_shots_core::Class;
        let file: Vec<u16> = r"C:\圖\a.png".encode_utf16().chain([0xd800]).collect();
        let (mut s, replies) = host();
        s.ready(0);
        for (kind, class, length_ms, out) in [
            (wire::Kind::Shot, Class::Shot, None, wire::Out::Copied(7)),
            (wire::Kind::LongShot, Class::LongShot, None, wire::Out::Saved(file.clone())),
            (wire::Kind::Film, Class::Film, Some(9_800), wire::Out::Saved(file.clone())),
        ] {
            let name = Some("Browser".to_owned());
            let copied = matches!(out, wire::Out::Copied(_));
            s.peer().say(FromHelper::Made(wire::Made { kind, at: 5, program: name.clone().map(ProgramName), length_ms, out }));
            s.step(1, None);
            let Ok(Reply::Made(told)) = replies.try_recv() else { panic!("not passed on") };
            let made = Made::from(told);
            assert_eq!((made.class, made.at, made.program, made.length_ms), (class, 5, name, length_ms));
            match made.out {
                Out::Copied { seq } => assert!(copied && seq == 7),
                Out::Saved(path) => assert!(!copied && path == file),
            }
        }
    }

    #[test]
    fn a_run_has_the_name_of_the_program_that_was_in_use_for_it() {
        let (mut s, _replies) = host();
        s.ready(0);
        s.peer().say(FromHelper::State(State::default()));
        let me = std::process::id();
        let name = ft_clip_win::engine::source_of_process(me).map(ProgramName);
        assert!(name.is_some());
        s.step(1, Some(Command::InUse(me)));
        s.step(2, Some(Command::Run(run(2))));
        let ToHelper::Run { program, .. } = s.peer().recv() else { panic!("no run") };
        assert_eq!(program, name);
        // The next one has its own, or none.
        s.peer().say(FromHelper::State(State::default()));
        s.step(3, Some(Command::InUse(0)));
        s.step(4, Some(Command::Launcher { ticket: 1, run: Some(run(3)) }));
        assert_eq!(s.peer().recv(), run(3));
    }

    /// SC-REQ-1102.
    #[test]
    fn the_switches_on_the_bar_of_a_recording_reach_the_settings() {
        let (mut s, replies) = host();
        s.ready(0);
        let switches = ft_shot_core::record::Switches { microphone: true, keys: true, ..Default::default() };
        s.peer().say(FromHelper::RecordSwitches(switches));
        s.step(1, None);
        assert_eq!(replies.try_recv(), Ok(Reply::RecordSwitches(switches)));
    }

    #[test]
    fn what_the_sound_panel_kept_is_stored_and_is_there_for_the_next_helper() {
        use ft_shot_core::record::{Sounds, Volume};
        let (mut s, replies) = host();
        let stored = Sounds { system_volume: Volume::MOST, ..Sounds::default() };
        s.step(0, Some(Command::Control(Event::Sounds(stored.clone()))));
        s.step(1, Some(Command::Run(run(1))));
        assert_eq!(s.peer().recv(), ToHelper::Hello { version: VERSION });
        s.peer().say(FromHelper::Ready {});
        s.step(2, None);
        assert_eq!(s.peer().recv(), ToHelper::Sounds(stored.clone()));
        assert!(replies.try_iter().any(|reply| reply == Reply::Sounds(stored.clone())));
        assert_eq!(s.peer().recv(), run(1));
        let chosen = Sounds { microphone_volume: Volume::at(0.25), ..Sounds::default() };
        s.peer().say(FromHelper::Sounds(chosen.clone()));
        s.step(3, None);
        assert!(replies.try_iter().any(|reply| reply == Reply::Sounds(chosen.clone())));
    }

    #[test]
    fn what_was_chosen_beside_a_recording_is_stored_and_is_there_for_the_next_helper() {
        use ft_shot_core::record::{Choices, Format, GifSize};
        let (mut s, replies) = host();
        let stored = Choices { format: Format::Gif, ..Choices::default() };
        s.step(0, Some(Command::Control(Event::Choices(stored))));
        s.step(1, Some(Command::Run(run(1))));
        assert_eq!(s.peer().recv(), ToHelper::Hello { version: VERSION });
        s.peer().say(FromHelper::Ready {});
        s.step(2, None);
        assert_eq!(s.peer().recv(), ToHelper::Choices(stored));
        assert!(replies.try_iter().any(|reply| reply == Reply::Choices(stored)));
        assert_eq!(s.peer().recv(), run(1));
        let chosen = Choices { size: GifSize::Half, ..stored };
        s.peer().say(FromHelper::Choices(chosen));
        s.step(3, None);
        assert!(replies.try_iter().any(|reply| reply == Reply::Choices(chosen)));
    }

    #[test]
    fn a_change_in_a_result_window_reaches_the_settings_and_does_not_come_back() {
        let (mut s, replies) = host();
        s.ready(0);
        s.peer().say(FromHelper::Recognition(prefs(Some("ja"))));
        s.step(1, None);
        assert!(matches!(replies.try_recv(), Ok(Reply::Recognition(p)) if p == prefs(Some("ja"))));
        s.step(2, Some(Command::Control(Event::Recognition(prefs(Some("ja"))))));
        s.step(3, Some(Command::Control(Event::Recognition(prefs(None)))));
        assert_eq!(s.peer().recv(), ToHelper::Recognition(prefs(None)));
    }

    #[test]
    fn a_language_changed_during_startup_arrives_before_the_first_run() {
        let (mut s, _replies) = host();
        let set = |tag| Command::Control(Event::Recognition(prefs(tag)));
        let told = |tag| ToHelper::Recognition(prefs(tag));
        s.step(0, Some(set(None)));
        assert!(s.child.is_none());
        s.step(1, Some(Command::Run(run(1))));
        assert_eq!(s.peer().recv(), ToHelper::Hello { version: VERSION });
        s.step(2, Some(set(Some("ja"))));
        s.peer().say(FromHelper::Ready {});
        s.step(3, None);
        assert_eq!(s.peer().recv(), told(Some("ja")));
        assert_eq!(s.peer().recv(), run(1));
        // An unrelated setting was saved in between.
        s.step(4, Some(set(Some("ja"))));
        s.step(5, Some(set(None)));
        assert_eq!(s.peer().recv(), told(None));
    }

    #[test]
    fn a_language_changed_as_the_helper_gets_ready_is_the_only_one_sent() {
        let (mut s, _replies) = host();
        let set = |tag| Command::Control(Event::Recognition(prefs(Some(tag))));
        s.step(0, Some(set("en-US")));
        s.step(1, Some(Command::Run(run(1))));
        assert_eq!(s.peer().recv(), ToHelper::Hello { version: VERSION });
        // Both wait for the same turn of the worker.
        s.peer().say(FromHelper::Ready {});
        s.step(2, Some(set("ja")));
        assert_eq!(s.peer().recv(), ToHelper::Recognition(prefs(Some("ja"))));
        assert_eq!(s.peer().recv(), run(1));
    }

    #[test]
    fn save_context_uses_current_preferences_and_only_notifies_the_leaf() {
        let (mut s, replies) = host();
        s.ready(0);
        let ToHelper::Run { settings, .. } = run(1) else {
            unreachable!()
        };
        let mut options = SaveOptions::from(&*settings);
        *s.save_options.lock().unwrap() = Some(options.clone());
        s.peer().say(FromHelper::RequestSaveContext { id: 8 });
        s.step(1, None);
        assert_eq!(
            s.peer().recv(),
            ToHelper::SaveContext {
                id: 8,
                previous: None,
                options: Some(options.clone()),
            }
        );
        let folder = ft_shot_core::wire::SaveFolder::try_from(r"D:\private".to_owned()).unwrap();
        s.peer().say(FromHelper::Saved {
            folder: folder.clone(),
            file_name: "shot (2).png".to_owned().try_into().unwrap(),
        });
        s.step(2, None);
        let Reply::Notice(notice) = replies.try_recv().unwrap() else {
            panic!()
        };
        assert_eq!(notice.text(), "已保存 shot (2).png");
        s.peer().say(FromHelper::IdleExit {});
        s.finish(3);
        options.quality = 99;
        *s.save_options.lock().unwrap() = Some(options.clone());
        s.ready(4);
        s.peer().say(FromHelper::RequestSaveContext { id: 9 });
        s.step(5, None);
        assert_eq!(
            s.peer().recv(),
            ToHelper::SaveContext {
                id: 9,
                previous: Some(folder),
                options: Some(options),
            }
        );
    }

    #[test]
    fn helper_is_the_host_sibling_and_only_acceptance_can_request_startup_crashes() {
        use std::path::Path;
        let host = Path::new(r"C:\应用 目录\finaltools.exe");
        let helper = Path::new(r"C:\应用 目录\ft-screenshot.exe");
        let options = Options::default();
        let (path, line) = options.target(host);
        assert_eq!(path, helper);
        assert_eq!(
            String::from_utf16(&line).unwrap(),
            format!("\"{}\"\0", helper.display())
        );
        #[cfg(feature = "shot-test-actions")]
        {
            let options = Options {
                crash_on_start: true,
            };
            assert_eq!(
                String::from_utf16(&options.target(host).1).unwrap(),
                format!("\"{}\" --crash-on-start\0", helper.display())
            );
        }
    }

    #[test]
    fn non_overlay_hang_is_checked_once_per_request_and_never_polled() {
        for source in [EventSource::Disable, EventSource::HostExit] {
            let (mut s, replies) = host();
            s.ready(0);
            s.peer().hung = Some(8);
            s.step(POLL, None);
            assert_eq!(s.peer().scans, 0);
            s.step(POLL + 1, Some(Command::Control(Event::Request(source))));
            assert_eq!(replies.try_recv(), Ok(Reply::Confirm(source, true)));
            s.step(
                POLL + 2,
                Some(Command::Control(Event::Answer(Choice::Cancel))),
            );
            assert_eq!(s.peer().scans, 1);
            assert!(!s.peer().killed);
            s.peer().hung = None;
            s.step(POLL + 3, Some(Command::Control(Event::QueryShutdown)));
            assert_eq!(s.peer().scans, 2);
            assert!(!s.peer().killed);
            s.peer().hung = Some(8);
            s.step(POLL + 4, Some(Command::Control(Event::QueryShutdown)));
            assert_eq!(s.peer().scans, 3);
            assert!(s.peer().killed);
            s.step(POLL + 5, Some(Command::Control(Event::Shutdown)));
            assert_eq!(s.peer().scans, 3);
            assert!(replies.try_recv().is_err());
        }
    }

    #[test]
    fn close_without_data_never_prompts_or_waits_forever() {
        let (mut s, replies) = host();
        s.ready(0);
        s.peer().say(FromHelper::State(State {
            overlay: true,
            overlay_window: Some(7),
            ..State::default()
        }));
        s.step(
            1,
            Some(Command::Control(Event::Request(EventSource::HostExit))),
        );
        assert_eq!(
            s.peer().recv(),
            ToHelper::Quit {
                reason: QuitReason::HostExit
            }
        );
        s.step(1 + QUIT_GRACE, None);
        assert!(s.peer().killed);
        s.step(1 + ft_shot_core::watch::EXIT_WAIT, None);
        assert_eq!(replies.try_recv(), Ok(Reply::Close));
        s.finish(2000);
        assert!(replies.try_recv().is_err());
    }

    #[test]
    fn launcher_end_reports_absence_or_kills_and_paused_run_does_not_start() {
        let (mut s, replies) = host();
        let end = || {
            Some(Command::Launcher {
                ticket: 2,
                run: None,
            })
        };
        s.step(0, end());
        assert_eq!(
            replies.try_recv(),
            Ok(Reply::Notice(HostNotice::NotRunning))
        );
        assert_eq!(HostNotice::NotRunning.text(), "截图扩展未在运行");
        assert_eq!(replies.try_recv(), Ok(Reply::Dispatched(2, false)));
        s.step(
            1,
            Some(Command::Launcher {
                ticket: 1,
                run: Some(run(37)),
            }),
        );
        assert_eq!(s.peer().recv(), ToHelper::Hello { version: VERSION });
        s.peer().say(FromHelper::Ready {});
        s.step(2, None);
        assert_eq!(s.peer().recv(), run(37));
        assert_eq!(replies.try_recv(), Ok(Reply::Dispatched(1, true)));
        s.step(3, end());
        assert!(s.peer().killed);
        assert_eq!(replies.try_recv(), Ok(Reply::Dispatched(2, true)));
        s.finish(4);
        assert_eq!(replies.try_recv(), Ok(Reply::Notice(HostNotice::Ended)));
        assert_eq!(HostNotice::Ended.text(), "已结束截图扩展");
        for now in 5..8 {
            s.ready(now);
            s.finish(now);
            assert_eq!(replies.try_recv(), Ok(Reply::Notice(HostNotice::Crashed)));
        }
        assert_eq!(replies.try_recv(), Ok(Reply::Notice(HostNotice::Paused)));
        s.step(
            8,
            Some(Command::Launcher {
                ticket: 3,
                run: Some(run(42)),
            }),
        );
        assert_eq!(replies.try_recv(), Ok(Reply::Notice(HostNotice::Paused)));
        assert_eq!(replies.try_recv(), Ok(Reply::Dispatched(3, false)));
        assert!(s.child.is_none());
    }

    #[test]
    fn repeats_wait_for_state_even_after_ready() {
        let (mut s, _replies) = host();
        s.ready(0);
        for i in 2..=10 {
            s.step(i, Some(Command::Run(run(i))));
        }
        s.peer().say(FromHelper::State(State::default()));
        s.step(11, Some(Command::Run(run(11))));
        assert_eq!(s.peer().recv(), run(11));
    }

    fn clipboard(window: u64) -> ToHelper {
        let mut msg = run(window);
        if let ToHelper::Run { action, .. } = &mut msg {
            *action = Action::PinClipboard;
        }
        msg
    }

    #[test]
    fn every_clipboard_press_reaches_the_helper_in_order() {
        let (mut s, replies) = host();
        // While it starts.
        for i in 1..=3 {
            s.step(i, Some(Command::Run(clipboard(i))));
        }
        s.step(4, Some(Command::Run(run(4))));
        assert_eq!(s.peer().recv(), ToHelper::Hello { version: VERSION });
        s.peer().say(FromHelper::Ready {});
        s.step(5, None);
        for i in 1..=3 {
            assert_eq!(s.peer().recv(), clipboard(i));
        }
        // Before it has answered.
        for i in 6..=7 {
            s.step(i, Some(Command::Run(clipboard(i))));
            assert_eq!(s.peer().recv(), clipboard(i));
        }
        // While it goes away.
        s.peer().say(FromHelper::IdleExit {});
        for i in 8..=9 {
            s.step(i, Some(Command::Run(clipboard(i))));
        }
        s.finish(10);
        assert_eq!(s.peer().recv(), ToHelper::Hello { version: VERSION });
        s.peer().say(FromHelper::Ready {});
        s.step(11, None);
        for i in 8..=9 {
            assert_eq!(s.peer().recv(), clipboard(i));
        }
        assert!(replies.try_recv().is_err());
    }

    /// 15's REQ-1523.
    #[test]
    fn every_given_picture_reaches_the_helper_with_what_it_is() {
        use ft_shots_core::{record::Own, wire::Source, Class};
        let own = |class| Own { class, at: 5, program: Some("Browser".into()), length_ms: None, file: None };
        let of = |kind| Some(wire::Taken { kind, program: Some(ProgramName("Browser".into())) });
        assert_eq!(taken(&own(Class::Shot)), of(wire::Kind::Shot));
        assert_eq!(taken(&own(Class::LongShot)), of(wire::Kind::LongShot));
        assert_eq!((taken(&own(Class::Film)), taken(&own(Class::Picture))), (None, None));
        let pin = |n: u16| ToHelper::PinPicture {
            picture: wire::Picture(Source::File { path: vec![n, 0xd800] }),
            trigger_window: 9,
            topmost: false,
            taken: of(wire::Kind::Shot),
        };
        let (mut s, _replies) = host();
        for n in 1..=2 {
            s.step(n.into(), Some(Command::Run(pin(n))));
        }
        assert_eq!(s.peer().recv(), ToHelper::Hello { version: VERSION });
        s.peer().say(FromHelper::Ready {});
        s.step(3, None);
        s.step(4, Some(Command::Run(pin(3))));
        for n in 1..=3 {
            assert_eq!(s.peer().recv(), pin(n));
        }
    }

    #[test]
    fn presses_kept_during_startup_fit_the_writer_and_end_with_the_plugin() {
        let (mut s, replies) = host();
        let press = |ticket| {
            Some(Command::Launcher {
                ticket,
                run: Some(clipboard(ticket)),
            })
        };
        for ticket in 0..8 {
            s.step(ticket, press(ticket));
            let kept = ticket < PENDING as u64;
            assert_eq!(replies.try_recv(), Ok(Reply::Dispatched(ticket, kept)));
        }
        s.step(9, Some(Command::Control(Event::EndPlugin)));
        s.finish(10);
        assert_eq!(replies.try_recv(), Ok(Reply::Notice(HostNotice::Ended)));
        // Nothing left over runs in the next helper.
        s.ready(11);
        s.peer().say(FromHelper::State(State::default()));
        s.step(12, Some(Command::Run(run(12))));
        assert_eq!(s.peer().recv(), run(12));
    }

    #[test]
    fn fragmented_handshake_keeps_first_snapshot_and_drains_before_timeout() {
        let (mut s, replies) = host();
        s.step(0, Some(Command::Run(run(1))));
        assert_eq!(s.peer().recv(), ToHelper::Hello { version: VERSION });
        let ready = FromHelper::Ready {}.encode().unwrap();
        s.peer().bytes(&ready[..5]);
        for i in 2..=10 {
            s.step(i, Some(Command::Run(run(i))));
        }
        s.peer().bytes(&ready[5..]);
        s.step(10, None);
        assert_eq!(s.peer().recv(), run(1));
        s.step(10 + POLL, None);
        assert_eq!(s.peer().recv(), ToHelper::Ping {});
        s.peer().say(FromHelper::Pong {});
        s.step(10_000, None);
        assert!(!s.peer().killed);
        assert!(replies.try_recv().is_err());
    }

    #[test]
    fn exit_crashing_and_heartbeat_loss_trip_one_breaker() {
        let (mut s, replies) = host();
        for i in 0..3 {
            let now = i * 2000;
            s.ready(now);
            if i == 1 {
                s.peer().say(FromHelper::Crashing {});
                s.step(now, None);
            } else if i == 2 {
                s.step(now + POLL, None);
                assert_eq!(s.peer().recv(), ToHelper::Ping {});
                s.step(now + POLL + HEARTBEAT_TIMEOUT, None);
            }
            assert_eq!(s.peer().killed, i != 0);
            assert!(replies.try_recv().is_err());
            s.finish(now + 1500);
            assert_eq!(replies.try_recv(), Ok(Reply::Notice(HostNotice::Crashed)));
        }
        assert_eq!(replies.try_recv(), Ok(Reply::Notice(HostNotice::Paused)));
        s.step(6000, Some(Command::Run(run(2))));
        assert!(s.child.is_none());
        s.step(6001, Some(Command::Control(Event::Enable)));
        s.ready(6002);
    }

    #[test]
    fn idle_exit_defers_only_one_run_and_drains_last_frame_before_exit() {
        let (mut s, replies) = host();
        s.ready(0);
        s.peer().say(FromHelper::IdleExit {});
        s.step(5, Some(Command::Run(run(2))));
        s.step(6, Some(Command::Run(run(3))));
        s.finish(7);
        assert_eq!(s.peer().recv(), ToHelper::Hello { version: VERSION });
        s.peer().say(FromHelper::Ready {});
        s.step(8, None);
        assert_eq!(s.peer().recv(), run(2));
        s.peer().say(FromHelper::IdleExit {});
        s.finish(9);
        assert!(s.child.is_none());
        assert!(replies.try_recv().is_err());
    }

    #[test]
    fn mismatch_and_bad_protocol_are_distinct_and_do_not_count_as_crashes() {
        let (mut s, replies) = host();
        s.step(0, Some(Command::Run(run(1))));
        s.peer().say(FromHelper::Mismatch {});
        s.finish(1);
        assert_eq!(replies.try_recv(), Ok(Reply::Notice(HostNotice::Mismatch)));
        s.ready(2);
        s.peer().bytes(&u32::MAX.to_le_bytes());
        s.step(3, None);
        assert!(s.peer().killed);
        s.finish(4);
        assert_eq!(
            replies.try_recv(),
            Ok(Reply::Notice(HostNotice::ProtocolError))
        );
        assert_eq!(s.monitor.crashes(), 0);
    }

    #[test]
    fn overlay_blocks_run_but_not_manual_or_automatic_end() {
        for manual in [true, false] {
            let (mut s, replies) = host();
            s.ready(0);
            s.peer().hung = Some(7);
            s.peer().say(FromHelper::State(State {
                overlay: true,
                overlay_window: Some(7),
                ..State::default()
            }));
            s.step(1, Some(Command::Run(run(2))));
            s.step(POLL, None);
            assert_eq!(s.peer().recv(), ToHelper::Ping {});
            assert!(!s.peer().killed);
            s.step(
                POLL + 1,
                manual.then_some(Command::Control(Event::EndPlugin)),
            );
            assert!(s.peer().killed);
            s.finish(POLL + 2);
            let expected = if manual {
                HostNotice::Ended
            } else {
                HostNotice::Hung
            };
            assert_eq!(replies.try_recv(), Ok(Reply::Notice(expected)));
        }
    }

    #[test]
    fn close_and_disable_cancel_then_confirm_and_allow_grace() {
        for source in [EventSource::HostExit, EventSource::Disable] {
            let (mut s, replies) = host();
            s.ready(0);
            s.peer().say(FromHelper::State(State {
                hidden_pins: 1,
                ..State::default()
            }));
            for answer in [Choice::Cancel, Choice::Confirm] {
                s.step(1, Some(Command::Control(Event::Request(source))));
                assert_eq!(replies.try_recv(), Ok(Reply::Confirm(source, false)));
                s.step(2, Some(Command::Control(Event::Answer(answer))));
                if answer == Choice::Cancel {
                    assert_eq!(s.monitor.status(), Status::Enabled);
                    assert!(!s.peer().killed);
                }
            }
            let exit = source == EventSource::HostExit;
            let reason = if exit {
                QuitReason::HostExit
            } else {
                QuitReason::Disable
            };
            assert_eq!(s.peer().recv(), ToHelper::Quit { reason });
            s.step(1 + QUIT_GRACE, None);
            assert!(!s.peer().killed);
            s.step(2 + QUIT_GRACE, None);
            assert!(s.peer().killed);
            assert!(replies.try_recv().is_err());
            s.finish(3 + QUIT_GRACE);
            assert_eq!(replies.try_recv().ok(), exit.then_some(Reply::Close));
        }
    }

    #[test]
    fn allocation_notice_preserves_overlay_and_protected_state() {
        use ft_shot_core::notice::Notice;
        let (mut s, replies) = host();
        s.ready(0);
        s.peer().say(FromHelper::State(State {
            overlay: true,
            overlay_window: Some(7),
            pins: 1,
            ..Default::default()
        }));
        s.peer().say(FromHelper::Notice(Notice::OutOfMemory));
        s.step(1, Some(Command::Run(run(2))));
        assert_eq!(
            replies.try_recv(),
            Ok(Reply::Notice(HostNotice::Helper(Notice::OutOfMemory)))
        );
        let disable = EventSource::Disable;
        s.step(2, Some(Command::Control(Event::Request(disable))));
        assert_eq!(replies.try_recv(), Ok(Reply::Confirm(disable, false)));
        s.step(3, Some(Command::Control(Event::Answer(Choice::Cancel))));
        s.peer().say(FromHelper::State(State {
            overlay: true,
            overlay_window: Some(7),
            ..Default::default()
        }));
        s.step(4, Some(Command::Control(Event::Request(disable))));
        assert_eq!(
            s.peer().recv(),
            ToHelper::Quit {
                reason: QuitReason::Disable
            }
        );
        assert!(replies.try_recv().is_err());
    }

    #[test]
    fn shutdown_never_prompts_and_query_only_kills_a_hung_helper() {
        for hung in [false, true] {
            let (mut s, replies) = host();
            s.ready(0);
            s.peer().say(FromHelper::State(State {
                unexported_marks: true,
                ..State::default()
            }));
            s.step(POLL, None);
            let now = POLL + HEARTBEAT_TIMEOUT;
            if !hung {
                s.peer().say(FromHelper::Pong {});
            }
            s.step(now, Some(Command::Control(Event::QueryShutdown)));
            assert_eq!(s.peer().killed, hung);
            s.step(now, Some(Command::Control(Event::Shutdown)));
            assert!(s.peer().killed);
            s.finish(now + 1);
            assert!(replies.try_recv().is_err());
        }
    }

    #[test]
    fn opening_the_settings_page_keeps_an_action_pressed_meanwhile() {
        let (mut s, replies) = host();
        s.step(0, Some(Command::Control(Event::QueryLanguages)));
        assert_eq!(s.peer().recv(), ToHelper::Hello { version: VERSION });
        s.step(1, Some(Command::Run(run(7))));
        s.peer().say(FromHelper::Ready {});
        s.step(2, None);
        assert_eq!(s.peer().recv(), run(7));
        assert_eq!(s.peer().recv(), ToHelper::Languages {});
        s.peer().say(FromHelper::Languages { list: None });
        s.step(3, None);
        assert_eq!(replies.try_recv(), Ok(Reply::Languages(None)));
        assert!(replies.try_recv().is_err());
    }

    #[test]
    fn a_query_never_runs_an_action_left_from_a_failed_start() {
        let (mut s, replies) = host();
        s.step(0, Some(Command::Run(run(1))));
        s.finish(1);
        assert_eq!(replies.try_recv(), Ok(Reply::Notice(HostNotice::Crashed)));
        s.step(2, Some(Command::Control(Event::QueryLanguages)));
        assert_eq!(s.peer().recv(), ToHelper::Hello { version: VERSION });
        s.peer().say(FromHelper::Ready {});
        s.step(3, None);
        assert_eq!(s.peer().recv(), ToHelper::Languages {});
    }
}
