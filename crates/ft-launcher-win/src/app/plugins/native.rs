//! An installed plug-in as the panel's loop runs it ([`Running`]): its own process, through [`ft_plugin_host::Host`]
//! (`docs/08-plugins/native.md`). What the loop tells it is queued there and answered later: a call gives what came in
//! the meantime, [`Running::at_work`] says whether the plug-in is still at it, and [`Running::more`] gives the rest
//! once the wake came. So the loop never waits for a plug-in, and [`Stop`] ends one from the window's thread at once.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use ft_common::health::Has;
use ft_common::lang::{self, Lang};
use ft_plugin_core::protocol::{AccountState, AppState, FileId, FileOutcome, HttpOutcome, PassOutcome, PictureId, RequestId, SaveOutcome, ToolOutcome, WriteOutcome};
use ft_plugin_core::process::AskFrom;
use ft_plugin_core::settings::Value;
use ft_plugin_core::strip::Act;
use ft_plugin_core::ui::Event;
use ft_plugin_host::{Action, Dropped, End, Ender, Host, Launch, Limits, Record, Step};
use ft_win_common::usage::Member;
use windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow;

use super::{preview, Hosted, Running, Wake};
use crate::app::hosted;

/// Why a plug-in stopped.
#[derive(Clone, Debug, PartialEq)]
pub enum Fault {
    /// Longer over one message than the host allows.
    Time,
    /// The program stopped it.
    Cancelled,
    /// It ended on its own.
    Exited,
    /// It could not be started, or ended before it gave anything.
    Launch(String),
    /// It was ended for what it sent.
    Host(ft_plugin_host::Fault),
}

/// Stops one opening of a plug-in, from any thread and for good: its process ends at once, and one not started yet is
/// not started.
#[derive(Clone, Default)]
pub struct Stop(Arc<Shared>);

#[derive(Default)]
struct Shared {
    stopped: AtomicBool,
    process: Mutex<Process>,
    changed: Condvar,
}

#[derive(Default)]
enum Process {
    /// Not started, or it has none (the mocks).
    #[default]
    None,
    Starting,
    Started(Ender),
}

impl Stop {
    fn process(&self) -> MutexGuard<'_, Process> {
        self.0.process.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn stop(&self) {
        // Before the process is looked at: one that is starting now is ended by whoever starts it.
        self.0.stopped.store(true, Ordering::SeqCst);
        if let Process::Started(ender) = &*self.process() {
            ender.end();
        }
    }

    pub fn is_stopped(&self) -> bool {
        self.0.stopped.load(Ordering::SeqCst)
    }

    /// Whether no process of it runs, waiting for that up to `limit`. Until it was stopped one may still be started.
    pub fn is_gone(&self, limit: Duration) -> bool {
        let until = Instant::now() + limit;
        let starting = |p: &mut Process| matches!(p, Process::Starting);
        let process = self.0.changed.wait_timeout_while(self.process(), limit, starting).unwrap_or_else(PoisonError::into_inner).0;
        let ender = match &*process {
            Process::None => return true,
            Process::Starting => return false,
            Process::Started(ender) => ender.clone(),
        };
        drop(process);
        ender.gone(until.saturating_duration_since(Instant::now()))
    }

    fn started<R>(&self, f: impl FnOnce(&Ender) -> Option<R>) -> Option<R> {
        match &*self.process() {
            Process::Started(ender) => f(ender),
            _ => None,
        }
    }

    /// What its process ended with, once it has.
    pub fn exit_code(&self) -> Option<u32> {
        self.started(Ender::exit_code)
    }

    /// The number of its process, also once that ended.
    pub fn pid(&self) -> Option<u32> {
        self.started(|ender| Some(ender.pid()))
    }

    /// What its processes have in memory for themselves, while it runs.
    pub fn memory(&self) -> Option<u64> {
        self.started(Ender::memory)
    }

    /// What they have for themselves at all.
    pub fn has(&self) -> Option<Has> {
        self.started(Ender::has)
    }

    /// The processor time of every process it has or had.
    pub fn cpu(&self) -> Option<Duration> {
        self.started(Ender::cpu)
    }

    /// Its processes, its own first.
    pub fn members(&self) -> Vec<Member> {
        self.started(|e| Some(e.members())).unwrap_or_default()
    }

    /// One whose process never comes as far as to be ended, for the tests.
    #[cfg(test)]
    pub fn stuck() -> Stop {
        let stop = Stop::default();
        *stop.process() = Process::Starting;
        stop
    }

    /// Starts the process, unless stopped before or meanwhile: then none runs.
    fn start(&self, start: impl FnOnce() -> io::Result<Host>) -> Result<Host, Fault> {
        {
            let mut process = self.process();
            if self.is_stopped() {
                return Err(Fault::Cancelled);
            }
            *process = Process::Starting;
        }
        let host = start();
        *self.process() = host.as_ref().map_or(Process::None, |h| Process::Started(h.ender()));
        self.0.changed.notify_all();
        let host = host.map_err(|e| Fault::Launch(e.to_string()))?;
        if self.is_stopped() {
            // The host goes, and the process with it.
            return Err(Fault::Cancelled);
        }
        Ok(host)
    }
}

/// How much one look takes: the window draws in between, however fast a plug-in sends.
const MAX_STEPS: usize = 64;

pub struct Native {
    host: Host,
    stop: Stop,
    /// It got as far as an answer.
    answered: bool,
    /// How it ended, until [`Running::more`] said so.
    ended: Option<End>,
    /// Told to end.
    quitting: bool,
    over: bool,
    /// The last look stopped at [`MAX_STEPS`].
    unfinished: bool,
}

impl Native {
    /// Starts the plug-in's program, working in `data_dir`, which is made if it is not there. The panel is opened with
    /// [`Running::open`]. It is told the language this thread is in; a change of it meanwhile comes as a call, as any later one does.
    pub fn start(exe: &Path, data_dir: &Path, dark: bool, stays: Option<bool>, limits: Limits, stop: Stop, wake: Wake) -> Result<Native, Fault> {
        std::fs::create_dir_all(data_dir).map_err(|e| Fault::Launch(format!("its folder could not be made: {e}")))?;
        let launch = Launch { exe: exe.to_path_buf(), data_dir: data_dir.to_path_buf(), dark, language: lang::current().tag(), settings: true, stays };
        let host = stop.start(|| Host::start(&launch, limits, move || wake()))?;
        Ok(Native { host, stop, answered: false, ended: None, quitting: false, over: false, unfinished: false })
    }

    /// The person did something with the plug-in: a window it opens for that may come to the front.
    fn may_come_forward(&self) {
        // SAFETY: a call by value. It is refused when this program is not in front, and nothing depends on it.
        let _ = unsafe { AllowSetForegroundWindow(self.host.pid()) };
    }

    /// The person is about to remove it: what came until now, and [`Action::Removal`] once it has its answer.
    pub fn removing(&mut self) -> Result<Vec<Action>, Fault> {
        self.may_come_forward();
        self.host.removing();
        self.more()
    }

    /// What came until now. The end comes in a look of its own, after everything the plug-in sent before it.
    fn look(&mut self) -> Vec<Action> {
        let mut actions = Vec::new();
        self.unfinished = false;
        for _ in 0..MAX_STEPS {
            match self.host.next() {
                None => return actions,
                Some(Step::Action(action)) => actions.push(action),
                Some(Step::Done) => {}
                // One that Windows does not get rid of is over for the panel all the same. Its [`Stop`] knows that it
                // is still there, and neither the store nor its next opening goes on while it is.
                Some(Step::NotGone(end) | Step::Ended(end)) => {
                    self.ended = Some(end);
                    return actions;
                }
            }
            self.answered = true;
        }
        self.unfinished = true;
        actions
    }

    fn fault(&self, end: End) -> Option<Fault> {
        match end {
            End::Quit if self.quitting => None,
            _ if self.stop.is_stopped() => Some(Fault::Cancelled),
            End::Fault(ft_plugin_host::Fault::Time) => Some(Fault::Time),
            end if !self.answered => Some(Fault::Launch(format!("{end:?}"))),
            End::Fault(fault) => Some(Fault::Host(fault)),
            End::Exited | End::Quit => Some(Fault::Exited),
        }
    }
}

impl Running for Native {
    /// One that is open, as a plug-in with windows of its own is until it ends, is told that it closed first.
    fn open(&mut self, answer: Option<u32>, record: Option<Record>) -> Result<Vec<Action>, Fault> {
        self.may_come_forward();
        self.host.close();
        self.host.open_from(answer, record);
        self.more()
    }
    fn leave(&mut self) -> Result<Vec<Action>, Fault> {
        self.host.close();
        self.more()
    }
    fn input(&mut self, text: &str) -> Result<Vec<Action>, Fault> {
        self.host.input(text);
        self.more()
    }
    fn ask(&mut self, text: &str, from: AskFrom) -> Result<(Option<u32>, Vec<Action>), Fault> {
        let ask = self.host.ask(text, from);
        Ok((ask, self.more()?))
    }
    fn event(&mut self, event: Event) -> Result<Vec<Action>, Fault> {
        self.may_come_forward();
        self.host.event(event);
        self.more()
    }
    fn drop_files(&mut self, zone: &str, files: Vec<Dropped>) -> Result<Vec<Action>, Fault> {
        self.may_come_forward();
        self.host.drop_files(zone, files);
        self.more()
    }
    fn file_read(&mut self, request: RequestId, outcome: FileOutcome, bytes: Vec<u8>) -> Result<Vec<Action>, Fault> {
        self.host.file_read(request, outcome, bytes);
        self.more()
    }
    fn written(&mut self, request: RequestId, outcome: Result<PathBuf, WriteOutcome>) -> Result<Vec<Action>, Fault> {
        self.host.written(request, outcome);
        self.more()
    }
    fn http(&mut self, request: RequestId, outcome: HttpOutcome, body: Vec<u8>) -> Result<Vec<Action>, Fault> {
        self.host.http(request, outcome, body);
        self.more()
    }
    fn saved(&mut self, request: RequestId, outcome: SaveOutcome) -> Result<Vec<Action>, Fault> {
        self.host.saved(request, outcome);
        self.more()
    }
    fn theme(&mut self, dark: bool) -> Result<Vec<Action>, Fault> {
        self.host.theme(dark);
        self.more()
    }
    fn language(&mut self, language: Lang) -> Result<Vec<Action>, Fault> {
        self.host.language(language.tag());
        self.more()
    }
    fn stays(&mut self, on: bool) -> Result<Vec<Action>, Fault> {
        self.host.stays(on);
        self.more()
    }
    fn shown(&mut self) -> Result<Vec<Action>, Fault> {
        self.host.shown();
        self.more()
    }
    fn strip(&mut self, act: Act) -> Result<Vec<Action>, Fault> {
        self.host.strip(act);
        self.more()
    }
    /// It does not come forward for that: the person types on.
    fn preview(&mut self, file: Option<preview::File>) -> Result<Vec<Action>, Fault> {
        match file {
            Some(f) => self.host.preview(f.number, f.folder, f.path),
            None => self.host.preview_over(),
        }
        self.more()
    }
    fn app(&mut self, app: AppState) -> Result<Vec<Action>, Fault> {
        self.host.app(app);
        self.more()
    }
    fn account(&mut self, account: AccountState) -> Result<Vec<Action>, Fault> {
        self.host.account(account);
        self.more()
    }
    fn passed(&mut self, request: RequestId, outcome: PassOutcome, pass: Vec<u8>) -> Result<Vec<Action>, Fault> {
        self.host.passed(request, outcome, pass);
        self.more()
    }
    fn tool_done(&mut self, request: RequestId, outcome: ToolOutcome, result: Vec<u8>) -> Result<Vec<Action>, Fault> {
        self.host.tool_done(request, outcome, result);
        self.more()
    }
    /// It is told `Close` and then to end, which the host sees to. It is at work until it is gone.
    fn close(&mut self) -> Result<Vec<Action>, Fault> {
        self.quitting = true;
        self.host.close();
        self.host.quit();
        self.more()
    }
    fn open_settings(&mut self, session: u32, record: Option<Record>) -> Result<Vec<Action>, Fault> {
        self.host.open_settings(session, record);
        self.more()
    }
    /// A row the page has no more comes to the page as it is, before anything else.
    fn set(&mut self, id: &str, value: Value) -> Result<Vec<Action>, Fault> {
        self.may_come_forward();
        let now = self.host.set(id, value);
        let mut actions = self.more()?;
        actions.splice(..0, now);
        Ok(actions)
    }
    fn close_settings(&mut self) -> Result<Vec<Action>, Fault> {
        self.host.close_settings();
        self.more()
    }
    fn at_work(&self) -> bool {
        !self.over && (self.quitting || self.ended.is_some() || self.host.at_work())
    }
    fn more(&mut self) -> Result<Vec<Action>, Fault> {
        if self.ended.is_none() && !self.over {
            let actions = self.look();
            if !actions.is_empty() || self.ended.is_none() {
                return Ok(actions);
            }
        }
        let Some(end) = self.ended.take() else { return Ok(Vec::new()) };
        self.over = true;
        match self.fault(end) {
            Some(fault) => Err(fault),
            None => Ok(Vec::new()),
        }
    }
    fn due(&self) -> Option<Instant> {
        if self.unfinished || self.ended.is_some() {
            return Some(Instant::now());
        }
        self.host.due()
    }
    fn picture(&self, id: PictureId) -> Option<Vec<u8>> {
        self.host.picture(id).map(<[u8]>::to_vec)
    }
    fn file(&self, id: FileId) -> Option<Dropped> {
        self.host.file(id).cloned()
    }
    fn own(&self, window: u64) -> Option<Hosted> {
        Hosted::of(window, self.host.pid())
    }
    fn preview_window(&self, window: u64) -> Option<Hosted> {
        let process = hosted::owner(window);
        Hosted::of(window, process).filter(|_| self.host.has_process(process) && hosted::takes_no_keys(window))
    }
}
