//! A plug-in that is a process of its own (`docs/08-plugins/native.md`, sections 3 and 4). [`Host`] starts it, speaks
//! [`ft_plugin_core::process`] with it over its two pipes, and ends it; the `session` module below decides what its
//! messages come to.
//!
//! **Nothing here waits.** The program says what happened ([`Host::open`], [`Host::input`], an answer...), which is queued
//! and handed over one at a time as the plug-in gets done, and takes what came back with [`Host::next`] until there is
//! none. `wake` is called, on a thread of this module's, whenever there may be more; [`Host::due`] says when to look
//! again though nothing came. So a plug-in at work, or hung, holds up nobody, and is ended by dropping its host.
//!
//! **Three threads a plug-in:** one writes, one reads, one waits for the process to end. What was read and not yet taken
//! is bounded; past that the plug-in waits in its own write.

mod session;

use std::collections::VecDeque;
use std::ffi::OsStr;
use std::fs::File;
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use ft_plugin_core::process::{self, FromProcess, ToProcess, API, MAX_FRAME};
use ft_plugin_core::protocol::{self, FileId, FileOutcome, HttpOutcome, PictureId, RequestId, SaveOutcome, WriteOutcome};
use ft_plugin_core::ui::{Event, Tree};
use ft_plugin_core::wire;
use ft_win_common::child::{self, Job, Process, Writer};

use crate::session::{Action, Dropped, Record};
use crate::Limits;
use session::{Outgoing, Session};

/// How long a plug-in has to end after it was told to.
pub const QUIT_GRACE: Duration = Duration::from_secs(2);
/// Requests the program may be at work on for one plug-in.
pub const MAX_REQUESTS: usize = 256;
/// Frames read and not taken yet; their bytes together are bounded by [`MAX_FRAME`].
const MAX_WAITING: usize = 64;
/// How long Windows has for a process that was ended, before the host stops waiting to see it gone.
const LAST_WAIT: Duration = Duration::from_secs(5);

/// What to start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Launch {
    /// The program, an absolute path.
    pub exe: PathBuf,
    /// The plug-in's own folder, there already. The process works in it.
    pub data_dir: PathBuf,
    pub dark: bool,
}

/// What [`Host::next`] gives.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    /// For the program to do, in order. It answers `Read`, `Write`, `Http` and `Save` with the number in the action.
    Action(Action),
    /// The plug-in is done with the last thing it was handed; everything it sent while at it came before this.
    Done,
    /// The last step. The process has ended.
    Ended(End),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum End {
    /// It was told to, with [`Host::quit`].
    Quit,
    /// On its own.
    Exited,
    /// It was ended for this.
    Fault(Fault),
}

/// Why a plug-in was ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fault {
    /// Its output is not frames: a length over the limit.
    Stream,
    /// A frame the host could not read.
    Wire(wire::Error),
    /// It was built against this host API.
    Api(u32),
    /// Something before `Ready`, a second `Ready`, or a `Done` for nothing.
    Order,
    /// No `Ready` in [`Limits::time_to_start`].
    Start,
    /// Longer than [`Limits::time_per_message`] over one message.
    Time,
    /// A message that failed [`protocol::FromPlugin::check`].
    Message(protocol::Fault),
    /// A request number still open, used again.
    Request(RequestId),
    /// More than [`MAX_REQUESTS`] requests open.
    Requests,
    /// Too many pictures, or too many bytes of them.
    Pictures,
    /// A `Reveal` of a number that is not a file this plug-in wrote.
    Reveal(FileId),
    /// More than [`Limits::replies_per_message`] answers waiting to requests that could not be carried out.
    Replies,
}

enum State {
    /// Until `Ready`, and no longer than this.
    Starting(Instant),
    Running,
    /// Told to end, and ended after this.
    Quitting(Instant),
    /// Ended; waiting to see it gone, and no longer than this.
    Ending(End, Instant),
    Over,
}

/// One running plug-in. Dropping it ends the process at once, with everything it started.
pub struct Host {
    process: Arc<Process>,
    job: Arc<Job>,
    out: Writer,
    inbox: Arc<Inbox>,
    session: Session,
    limits: Limits,
    state: State,
    /// When the time is up for what the plug-in is handling.
    handling: Option<Instant>,
}

impl Host {
    /// Starts the program. An error means that nothing runs.
    pub fn start(launch: &Launch, limits: Limits, wake: impl Fn() + Send + Sync + 'static) -> io::Result<Host> {
        let data_dir = launch.data_dir.to_str().ok_or(io::ErrorKind::InvalidInput)?.to_string();
        let job = Arc::new(Job::leavable()?);
        // From here on a return ends the process with the job.
        let started = child::start(&launch.exe, command_line(&launch.exe), Some(&launch.data_dir), Some(&job), "plugin-writer")?;
        let process = Arc::new(started.process);
        let inbox = Arc::new(Inbox { state: Mutex::default(), changed: Condvar::new(), wake: Box::new(wake) });
        let threads = || std::thread::Builder::new();
        let to = inbox.clone();
        threads().name("plugin-reader".into()).spawn(move || read(started.incoming, &to))?;
        let (watched, its_job, to) = (process.clone(), job.clone(), inbox.clone());
        threads().name("plugin-watcher".into()).spawn(move || {
            watched.wait(None);
            // What it started ends with it, and lets go of the pipe if it holds it.
            let _ = its_job.end();
            to.exited();
        })?;
        let host = Host { process, job, out: started.outgoing, inbox, session: Session::new(limits), limits, state: State::Starting(Instant::now() + limits.time_to_start), handling: None };
        host.say(wire::encode(&ToProcess::Hello { api: API, data_dir, dark: launch.dark }, &[]));
        Ok(host)
    }

    /// The process's number, for `AllowSetForegroundWindow` and its memory.
    pub fn pid(&self) -> u32 {
        self.process.id()
    }

    /// Whether the plug-in has something to do or waits for an answer: starting, handling, or with a request open.
    pub fn busy(&self) -> bool {
        matches!(self.state, State::Starting(_)) || self.handling.is_some() || self.session.has_work()
    }

    /// Whether the panel is open, to the program.
    pub fn is_open(&self) -> bool {
        self.session.is_open()
    }

    /// The last tree of the open panel.
    pub fn tree(&self) -> Option<&Tree> {
        self.session.tree()
    }

    /// A picture the plug-in sent, by its number.
    pub fn picture(&self, id: PictureId) -> Option<&[u8]> {
        self.session.picture(id)
    }

    /// The bytes of every picture kept, together.
    pub fn picture_bytes(&self) -> usize {
        self.session.picture_bytes()
    }

    /// A dropped file, by the number the plug-in knows it by.
    pub fn file(&self, id: FileId) -> Option<&Dropped> {
        self.session.file(id)
    }

    /// The panel opens, with what is kept for the plug-in; without a record the program keeps none.
    pub fn open(&mut self, record: Option<Record>) {
        self.tell(|s| s.open(record));
    }

    /// The panel closes, and the process goes on; [`Host::quit`] ends it.
    pub fn close(&mut self) {
        self.tell(Session::close);
    }

    pub fn theme(&mut self, dark: bool) {
        self.tell(|s| s.theme(dark));
    }

    /// What was typed after the keyword, whole.
    pub fn input(&mut self, text: &str) {
        self.tell(|s| s.input(text));
    }

    /// A component was used. Files dropped go through [`Host::drop_files`].
    pub fn event(&mut self, event: Event) {
        self.tell(|s| s.event(event));
    }

    /// Files dropped on the drop zone `zone`; the ones it takes are told to the plug-in.
    pub fn drop_files(&mut self, zone: &str, files: Vec<Dropped>) {
        self.tell(|s| s.drop_files(zone, files));
    }

    /// The answer to an [`Action::Read`]: `bytes` with `Data`. One to a request that is not open any more is passed over,
    /// here and in the three below.
    pub fn file_read(&mut self, request: RequestId, outcome: FileOutcome, bytes: Vec<u8>) {
        self.tell(|s| s.file_read(request, outcome, bytes));
    }

    /// The answer to an [`Action::Write`]: the file as written, or why not.
    pub fn written(&mut self, request: RequestId, outcome: Result<PathBuf, WriteOutcome>) {
        self.tell(|s| s.written(request, outcome));
    }

    /// The answer to an [`Action::Http`]: `body` with `Response`.
    pub fn http(&mut self, request: RequestId, outcome: HttpOutcome, body: Vec<u8>) {
        self.tell(|s| s.http(request, outcome, body));
    }

    /// The answer to an [`Action::Save`].
    pub fn saved(&mut self, request: RequestId, outcome: SaveOutcome) {
        self.tell(|s| s.saved(request, outcome));
    }

    /// Tells the plug-in to end, and ends it when it has not after [`QUIT_GRACE`]. Nothing it sends from now on counts;
    /// what is left is [`Step::Ended`]. A `Close` it has not been handed goes before.
    pub fn quit(&mut self) {
        if !matches!(self.state, State::Starting(_) | State::Running) {
            return;
        }
        let ready = matches!(self.state, State::Running);
        self.session.close();
        // At most three frames of two pieces each are on their way here, which the writer's queue holds.
        if let Some(close) = self.session.last_words().filter(|_| ready) {
            self.say(wire::to_plugin(&close, &[]));
        }
        self.say(wire::encode(&ToProcess::Quit, &[]));
        (self.state, self.handling) = (State::Quitting(Instant::now() + QUIT_GRACE), None);
    }

    /// Ends the process now and waits for it to be gone, up to `limit`: whether it is.
    pub fn end(self, limit: Duration) -> bool {
        let _ = self.job.end();
        self.process.wait(Some(limit))
    }

    /// When [`Host::next`] is to be called though nothing came.
    pub fn due(&self) -> Option<Instant> {
        match self.state {
            State::Starting(at) | State::Quitting(at) | State::Ending(_, at) => Some(at),
            State::Running => self.handling,
            State::Over => None,
        }
    }

    /// The next thing the plug-in did, or none until `wake` or [`Host::due`].
    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self) -> Option<Step> {
        loop {
            match &self.state {
                State::Over => return None,
                State::Ending(end, at) => {
                    if !self.process.exited() && Instant::now() < *at {
                        return None;
                    }
                    let end = end.clone();
                    self.state = State::Over;
                    return Some(Step::Ended(end));
                }
                State::Starting(_) | State::Running | State::Quitting(_) => {}
            }
            match self.inbox.take() {
                Taken::Frame(_, _) if matches!(self.state, State::Quitting(_)) => {}
                Taken::Frame(frame, came) => match self.receive(&frame, came) {
                    Ok(Some(step)) => return Some(step),
                    Ok(None) => {}
                    Err(fault) => self.finish(End::Fault(fault)),
                },
                Taken::Over { broken } => self.finish(match self.state {
                    State::Quitting(_) => End::Quit,
                    _ if broken => End::Fault(Fault::Stream),
                    _ => End::Exited,
                }),
                Taken::Nothing => {
                    if self.due().is_none_or(|at| Instant::now() < at) {
                        return None;
                    }
                    self.finish(match self.state {
                        State::Quitting(_) => End::Quit,
                        State::Starting(_) => End::Fault(Fault::Start),
                        _ => End::Fault(Fault::Time),
                    });
                }
            }
        }
    }

    /// One frame. `came` is when it was read, so that a program late to look does not count against the plug-in.
    fn receive(&mut self, frame: &[u8], came: Instant) -> Result<Option<Step>, Fault> {
        match wire::from_plugin(frame) {
            Ok((message, payload)) => {
                if let State::Starting(_) = self.state {
                    return Err(Fault::Order);
                }
                // A plug-in that never gets done while it goes on sending is one that hangs all the same.
                if self.handling.is_some_and(|until| came >= until) {
                    return Err(Fault::Time);
                }
                let action = self.session.receive(message, payload)?;
                // It may have closed the panel, or left an answer to hand over.
                self.hand_over();
                Ok(action.map(Step::Action))
            }
            Err(wire::Error::Json) => match (wire::decode(frame).map_err(Fault::Wire)?.0, &self.state) {
                (FromProcess::Ready { api: API }, State::Starting(_)) => {
                    self.state = State::Running;
                    self.hand_over();
                    Ok(None)
                }
                (FromProcess::Ready { api }, State::Starting(_)) => Err(Fault::Api(api)),
                (FromProcess::Done, State::Running) if self.handling.take().is_some() => {
                    self.session.done();
                    self.hand_over();
                    Ok(Some(Step::Done))
                }
                _ => Err(Fault::Order),
            },
            Err(other) => Err(Fault::Wire(other)),
        }
    }

    fn tell(&mut self, what: impl FnOnce(&mut Session)) {
        if let State::Starting(_) | State::Running = self.state {
            what(&mut self.session);
            self.hand_over();
        }
    }

    /// The next thing that waits, once the plug-in is done with the last.
    fn hand_over(&mut self) {
        if self.handling.is_some() || !matches!(self.state, State::Running) {
            return;
        }
        let frame = match self.session.hand_over() {
            Some(Outgoing::Message(message, payload)) => wire::to_plugin(&message, &payload),
            Some(Outgoing::Own(message)) => wire::to_plugin(&message, &[]),
            Some(Outgoing::Theme(dark)) => wire::encode(&ToProcess::Theme { dark }, &[]),
            None => return,
        };
        self.handling = Some(Instant::now() + self.limits.time_per_message);
        self.say(frame);
    }

    /// In two pieces, so that a large frame is not copied once more. A pipe nobody reads any more is the reader's to tell.
    fn say(&self, frame: Vec<u8>) {
        if let Ok(length) = process::prefix(&frame) {
            let _ = self.out.enqueue(length.to_vec());
            let _ = self.out.enqueue(frame);
        }
    }

    fn finish(&mut self, end: End) {
        let _ = self.job.end();
        self.inbox.forget();
        (self.state, self.handling) = (State::Ending(end, Instant::now() + LAST_WAIT), None);
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        let _ = self.job.end();
        self.inbox.forget();
    }
}

/// The program's path in quotes, which no path holds, and nothing after it.
fn command_line(exe: &Path) -> Vec<u16> {
    let quote = OsStr::new("\"");
    [quote, exe.as_os_str(), quote].into_iter().flat_map(OsStr::encode_wide).chain([0]).collect()
}

/// What was read and not taken yet.
struct Inbox {
    state: Mutex<Waiting>,
    changed: Condvar,
    wake: Box<dyn Fn() + Send + Sync>,
}

#[derive(Default)]
struct Waiting {
    frames: VecDeque<(Vec<u8>, Instant)>,
    bytes: usize,
    /// The reader has one more frame than there is room for.
    full: bool,
    /// Nothing more will be read.
    over: bool,
    /// Because what came is not frames.
    broken: bool,
    /// Nobody will take what comes.
    forgotten: bool,
}

enum Taken {
    Frame(Vec<u8>, Instant),
    Nothing,
    Over { broken: bool },
}

impl Inbox {
    fn state(&self) -> MutexGuard<'_, Waiting> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Waits for room; false when nobody is there to take it.
    fn put(&self, frame: Vec<u8>) -> bool {
        let came = Instant::now();
        let mut state = self.state();
        while !state.forgotten && !state.frames.is_empty() && (state.frames.len() >= MAX_WAITING || state.bytes + frame.len() > MAX_FRAME) {
            state.full = true;
            state = self.changed.wait(state).unwrap_or_else(PoisonError::into_inner);
        }
        state.full = false;
        if state.forgotten {
            return false;
        }
        state.bytes += frame.len();
        state.frames.push_back((frame, came));
        drop(state);
        (self.wake)();
        true
    }

    fn over(&self, broken: bool) {
        let mut state = self.state();
        (state.over, state.broken) = (true, state.broken || broken);
        drop(state);
        self.changed.notify_all();
        (self.wake)();
    }

    /// The process is gone. The reader has what it wrote last in a moment; it gets no longer than that, for the pipe may
    /// be held by a program that was started outside the job.
    fn exited(&self) {
        (self.wake)();
        let state = self.state();
        let wait = |s: &mut Waiting| !s.over && !s.forgotten;
        let (state, _) = self.changed.wait_timeout_while(state, Duration::from_secs(1), wait).unwrap_or_else(PoisonError::into_inner);
        let over = state.over;
        drop(state);
        if !over {
            self.over(false);
        }
    }

    fn take(&self) -> Taken {
        let mut state = self.state();
        if let Some((frame, came)) = state.frames.pop_front() {
            state.bytes -= frame.len();
            drop(state);
            self.changed.notify_all();
            return Taken::Frame(frame, came);
        }
        if state.over && !state.full {
            Taken::Over { broken: state.broken }
        } else {
            Taken::Nothing
        }
    }

    fn forget(&self) {
        let mut state = self.state();
        state.forgotten = true;
        state.frames = VecDeque::new();
        state.bytes = 0;
        drop(state);
        self.changed.notify_all();
    }
}

fn read(mut from: File, to: &Inbox) {
    loop {
        match process::read_frame(&mut from) {
            Ok(Some(frame)) => {
                if !to.put(frame) {
                    return;
                }
            }
            Ok(None) => return to.over(false),
            // A process that is ended while it writes leaves half a frame.
            Err(e) => return to.over(e.kind() == io::ErrorKind::InvalidData),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inbox() -> Arc<Inbox> {
        Arc::new(Inbox { state: Mutex::default(), changed: Condvar::new(), wake: Box::new(|| {}) })
    }

    #[test]
    fn the_reader_waits_for_room_and_the_end_comes_after_every_frame() {
        let to = inbox();
        let reader = {
            let to = to.clone();
            std::thread::spawn(move || {
                for i in 0..3 * MAX_WAITING {
                    assert!(to.put(vec![0; i]));
                }
                to.over(true);
            })
        };
        let mut seen = 0;
        loop {
            assert!(to.state().frames.len() <= MAX_WAITING);
            match to.take() {
                Taken::Frame(frame, _) => {
                    assert_eq!(frame.len(), seen);
                    seen += 1;
                }
                Taken::Nothing => std::thread::sleep(Duration::from_millis(1)),
                Taken::Over { broken } => break assert!(broken),
            }
        }
        reader.join().unwrap();
        assert_eq!(seen, 3 * MAX_WAITING);
    }

    #[test]
    fn a_reader_waiting_for_room_is_let_go_when_the_host_is_dropped() {
        let to = inbox();
        for _ in 0..MAX_WAITING {
            assert!(to.put(vec![1]));
        }
        let reader = {
            let to = to.clone();
            std::thread::spawn(move || to.put(vec![1]))
        };
        std::thread::sleep(Duration::from_millis(10));
        to.forget();
        assert!(!reader.join().unwrap());
    }

    #[test]
    fn the_command_line_is_the_quoted_program() {
        let line = command_line(Path::new(r"C:\插件 x\a.exe"));
        assert_eq!(String::from_utf16(&line).unwrap(), "\"C:\\插件 x\\a.exe\"\0");
    }
}
