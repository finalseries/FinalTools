//! Deterministic supervision. Times are monotonic milliseconds from the caller.
//! Each monitor belongs to one host session. Route events only from its current process.
use ft_common::{lang::Lang, tr};
use crate::{
    annotate::AnnotatePrefs,
    notice::{HostNotice, Notice},
    ocr::{Languages, Recognition},
    record::{Choices, Sounds, Switches},
    wire::{Error, FromHelper, Made, QuitReason, SaveFolder, State, ToHelper, VERSION},
};

pub const POLL: u64 = 250;
pub const STARTUP_TIMEOUT: u64 = 5_000;
pub const HEARTBEAT_TIMEOUT: u64 = 1_000;
pub const QUIT_GRACE: u64 = 1_000;
pub const EXIT_WAIT: u64 = 1_500;
pub const EARLY_CRASH: u64 = 10_000;
pub const IDLE: u64 = 30_000;
pub const LANGUAGES_TIMEOUT: u64 = 5_000;

/// Helper-side timer. Call on every state change and tick. An expiry means send
/// idle_exit and exit. Repeated idle reports must not postpone it.
#[derive(Default)]
pub struct IdleTimer(Option<u64>);

impl IdleTimer {
    pub fn expired(&mut self, now: u64, state: State) -> bool {
        if !state.idle() {
            self.0 = None;
            return false;
        }
        now.saturating_sub(*self.0.get_or_insert(now)) >= IDLE
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Disabled,
    Enabled,
    Paused,
    Exiting,
}

impl Status {
    pub fn label(self) -> &'static str {
        match self {
            Self::Disabled => tr!("扩展已停用", "The extension is turned off"),
            Self::Enabled => tr!("已启用", "On"),
            Self::Paused => tr!("已暂停，点此重新启用", "Paused. Click to turn on again"),
            Self::Exiting => tr!("正在退出", "Quitting"),
        }
    }

    pub fn actions_and_hotkeys(self) -> bool {
        matches!(self, Self::Enabled | Self::Paused)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EventSource {
    Disable,
    HostExit,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Choice {
    #[default]
    Cancel,
    Confirm,
}

#[derive(Debug)]
pub enum Event {
    /// The host has created a process, on demand.
    Started,
    Message(Result<FromHelper, Error>),
    Tick,
    Exited,
    /// Ignore a result if its overlay has since been replaced.
    OverlayHung {
        window: u64,
        hung: bool,
    },
    /// Responsiveness of other helper windows, e.g. a pin.
    OtherHung(bool),
    Invoke,
    /// Like Invoke, for an action where each press counts (SC-EDGE-913).
    InvokeEach,
    /// The settings page wants the installed languages. Always answered by
    /// Effect::Languages. Requests made before the answer share it.
    QueryLanguages,
    /// The stored settings for recognitions, at startup and after every change.
    /// Handle it before any message already in the pipe: a Ready among them
    /// passes them on, followed by the pending Run.
    Recognition(Recognition),
    /// The language of the interface, at startup and after every change. As
    /// Recognition, before any message already in the pipe.
    Interface(Lang),
    /// What was stored of the sound panel of a recording, at startup. As
    /// Recognition, before any message already in the pipe.
    Sounds(Sounds),
    /// The same for what is chosen beside a recording.
    Choices(Choices),
    /// The process asked for by StartHelper or StartForQuery could not be created.
    LaunchFailed,
    EndPlugin,
    Request(EventSource),
    Answer(Choice),
    Enable,
    QueryShutdown,
    Shutdown,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Effect {
    Send(ToHelper),
    SaveContext {
        id: u64,
        previous: Option<SaveFolder>,
    },
    PollHung(u64),
    Kill,
    Log(Error),
    Notify(HostNotice),
    Made(Made),
    /// Launch on demand and retain the triggering action until Ready.
    StartHelper,
    /// Launch without an action. One retained for an earlier process is void.
    StartForQuery,
    /// Retain this invocation for StartHelper after Exited, or for Ready if
    /// the helper is starting for a query. Discard it if the plugin is
    /// disabled or the host exits before the restart.
    DeferAction,
    /// Retain this invocation as well, behind those already retained.
    DeferAnother,
    /// None if the languages could not be read.
    Languages(Option<Languages>),
    /// Changed in a result window. Store them, then answer with
    /// Event::Recognition, also when they could not be stored.
    Recognition(Recognition),
    /// Changed on the bar of a recording. Store it. Nothing is answered, for
    /// every Run brings the settings with it.
    RecordSwitches(Switches),
    /// What the recordings have now: a new helper got it, or it was changed on the sound panel. Store it.
    /// Nothing is answered.
    Sounds(Sounds),
    /// The same for what is chosen beside a recording.
    Choices(Choices),
    Ready,
    Allow,
    Confirm {
        source: EventSource,
        hung: bool,
        default: Choice,
    },
}

#[derive(Clone, Copy, Debug)]
enum Stop {
    Normal,
    Forced,
    Crash,
    StartupFailed,
    Hung,
    Ended,
    Protocol,
    Mismatch,
}

impl Stop {
    fn notice(self) -> Option<HostNotice> {
        Some(match self {
            Self::Normal | Self::Forced => return None,
            Self::Crash => HostNotice::Crashed,
            Self::StartupFailed => HostNotice::StartupFailed,
            Self::Hung => HostNotice::Hung,
            Self::Ended => HostNotice::Ended,
            Self::Protocol => HostNotice::ProtocolError,
            Self::Mismatch => HostNotice::Mismatch,
        })
    }
}

#[derive(Debug)]
struct Live {
    started: u64,
    ready: bool,
    /// Started for a query, so no action waits for Ready yet.
    spare: bool,
    /// A list was requested and has not come back. Nothing else is requested
    /// until then, so a stuck system call holds one helper thread at most and
    /// a late reply is never taken for the answer to a newer query.
    owes_list: bool,
    last_ping: u64,
    unanswered_since: Option<u64>,
    poll: u64,
    state: State,
    hung: bool,
}

impl Live {
    fn heartbeat_expired(&self, now: u64) -> bool {
        self.unanswered_since
            .is_some_and(|sent| now.saturating_sub(sent) >= HEARTBEAT_TIMEOUT)
    }

    fn request_list(&mut self, query: &mut Query, out: &mut Vec<Effect>) {
        if self.ready && !self.owes_list {
            self.owes_list = true;
            query.sent = true;
            out.push(Effect::Send(ToHelper::Languages {}));
        }
    }
}

#[derive(Debug)]
struct Query {
    since: u64,
    /// The outstanding request was made for this query, not for an older one.
    sent: bool,
    /// Asked while the previous process was going away. The next one answers.
    next: bool,
}

#[derive(Debug)]
enum Process {
    Absent,
    Live(Live),
    /// Waiting for cooperative exit after quit, idle_exit or mismatch.
    Quitting {
        since: u64,
        reason: Stop,
    },
    /// A timed-out kill still owns the process slot until Exited.
    Killing {
        since: u64,
        reason: Stop,
        timed_out: bool,
    },
}

/// Supply monotonic milliseconds excluding sleep and hibernation (for example,
/// QueryUnbiasedInterruptTime on Windows). Drain messages already in the pipe
/// before evaluating a tick or checking responsiveness. Send each ping when
/// issued so its timestamp represents an actual request to the helper.
#[derive(Debug)]
pub struct Monitor {
    annotate_prefs: Option<AnnotatePrefs>,
    /// None until the host has said it.
    recognition: Option<Recognition>,
    /// None until the host has said it.
    language: Option<Lang>,
    /// None until the host or a helper has said it.
    sounds: Option<Sounds>,
    choices: Option<Choices>,
    previous: Option<SaveFolder>,
    process: Process,
    status: Status,
    crashes: u8,
    confirmation: Option<EventSource>,
    deferred_action: bool,
    query: Option<Query>,
    /// The process about to start has no action to run.
    spare: bool,
}

impl Monitor {
    pub fn new(enabled: bool) -> Self {
        Self {
            annotate_prefs: None,
            recognition: None,
            language: None,
            sounds: None,
            choices: None,
            previous: None,
            process: Process::Absent,
            status: if enabled {
                Status::Enabled
            } else {
                Status::Disabled
            },
            crashes: 0,
            confirmation: None,
            deferred_action: false,
            query: None,
            spare: false,
        }
    }

    pub fn status(&self) -> Status {
        self.status
    }
    pub fn crashes(&self) -> u8 {
        self.crashes
    }

    /// All pins and the hidden ones among them, as the helper last told.
    pub fn pins(&self) -> (u32, u32) {
        match &self.process {
            Process::Live(live) => (live.state.pins, live.state.hidden_pins),
            _ => (0, 0),
        }
    }

    fn hung(&self, now: u64) -> bool {
        matches!(&self.process, Process::Live(live) if live.hung || live.heartbeat_expired(now))
    }

    /// SC-REQ-119/120. An unresponsive helper cannot vouch for the last snapshot.
    pub fn needs_confirmation(&self, now: u64) -> bool {
        self.hung(now)
            || matches!(&self.process, Process::Live(live) if live.state.needs_confirmation())
    }

    /// Tick at the next deadline, including while the helper is starting or stopping.
    /// Effects describe I/O for the caller. Check status after a request or confirmation
    /// even when no process existed and no I/O was necessary.
    pub fn handle(&mut self, now: u64, event: Event) -> Vec<Effect> {
        let mut out = Vec::new();
        if let Process::Live(live) = &self.process {
            if live.ready && now.saturating_sub(live.started) > EARLY_CRASH {
                self.crashes = 0;
            }
        }
        match event {
            Event::Started
                if self.status == Status::Enabled && matches!(self.process, Process::Absent) =>
            {
                self.process = Process::Live(Live {
                    started: now,
                    ready: false,
                    spare: std::mem::take(&mut self.spare),
                    owes_list: false,
                    last_ping: now,
                    unanswered_since: None,
                    poll: now,
                    state: State::default(),
                    hung: false,
                });
                out.push(Effect::Send(ToHelper::Hello { version: VERSION }));
            }
            Event::Invoke | Event::InvokeEach => match (&self.status, &mut self.process) {
                (Status::Paused, _) => out.push(Effect::Notify(HostNotice::Paused)),
                (Status::Enabled, Process::Absent) => out.push(Effect::StartHelper),
                (Status::Enabled, Process::Quitting { .. } | Process::Killing { .. })
                    if !self.deferred_action =>
                {
                    self.deferred_action = true;
                    out.push(Effect::DeferAction);
                }
                (Status::Enabled, Process::Live(live)) if live.ready && !live.state.overlay => {
                    out.push(Effect::Allow)
                }
                (Status::Enabled, Process::Live(live)) if !live.ready && live.spare => {
                    live.spare = false;
                    out.push(Effect::DeferAction);
                }
                (
                    Status::Enabled,
                    Process::Live(Live { ready: false, .. })
                    | Process::Quitting { .. }
                    | Process::Killing { .. },
                ) if matches!(event, Event::InvokeEach) => out.push(Effect::DeferAnother),
                _ => {}
            },
            Event::QueryLanguages => self.query(now, &mut out),
            Event::Recognition(prefs) => {
                let ready = matches!(&self.process, Process::Live(live) if live.ready);
                if ready && self.recognition.as_ref() != Some(&prefs) {
                    out.push(Effect::Send(ToHelper::Recognition(prefs.clone())));
                }
                self.recognition = Some(prefs);
            }
            Event::Interface(language) => {
                let ready = matches!(&self.process, Process::Live(live) if live.ready);
                if self.language.replace(language) != Some(language) && ready {
                    out.push(Effect::Send(ToHelper::Interface { language }));
                }
            }
            Event::Sounds(sounds) => self.sounds = Some(sounds),
            Event::Choices(choices) => self.choices = Some(choices),
            Event::LaunchFailed => {
                self.spare = false;
                self.answer(None, &mut out);
            }
            Event::Tick => self.tick(now, &mut out),
            Event::Message(msg) => self.message(now, msg, &mut out),
            Event::Exited => self.exited(now, &mut out),
            Event::OverlayHung { window, hung: true }
                if matches!(&self.process, Process::Live(live)
                if live.state.overlay && live.state.overlay_window == Some(window)) =>
            {
                self.kill(now, Stop::Hung, &mut out);
            }
            Event::OtherHung(hung) => {
                if let Process::Live(live) = &mut self.process {
                    live.hung = hung;
                }
            }
            Event::EndPlugin if self.status.actions_and_hotkeys() => {
                if matches!(self.process, Process::Absent) {
                    out.push(Effect::Notify(HostNotice::NotRunning));
                } else {
                    self.kill(now, Stop::Ended, &mut out);
                }
            }
            Event::Request(source)
                if self.confirmation.is_none() && self.status != Status::Exiting =>
            {
                if self.needs_confirmation(now) {
                    self.confirmation = Some(source);
                    out.push(Effect::Confirm {
                        source,
                        hung: self.hung(now),
                        default: Choice::default(),
                    });
                } else {
                    self.quit(now, source, &mut out);
                }
            }
            Event::Answer(choice) => {
                if let Some(source) = self.confirmation.take() {
                    if choice == Choice::Confirm {
                        self.quit(now, source, &mut out);
                    }
                }
            }
            Event::Enable if matches!(self.status, Status::Paused | Status::Disabled) => {
                self.status = Status::Enabled;
                self.crashes = 0;
            }
            Event::QueryShutdown if self.hung(now) => self.kill(now, Stop::Forced, &mut out),
            Event::Shutdown => {
                self.confirmation = None;
                self.deferred_action = false;
                self.status = Status::Exiting;
                self.kill(now, Stop::Forced, &mut out);
            }
            _ => {}
        }
        out
    }

    fn query(&mut self, now: u64, out: &mut Vec<Effect>) {
        if self.status != Status::Enabled {
            out.push(Effect::Languages(None));
            return;
        }
        if self.query.is_some() {
            return;
        }
        let mut query = Query {
            since: now,
            sent: false,
            next: false,
        };
        match &mut self.process {
            Process::Absent => {
                self.spare = true;
                out.push(Effect::StartForQuery);
            }
            Process::Live(live) => live.request_list(&mut query, out),
            Process::Quitting { .. } | Process::Killing { .. } => query.next = true,
        }
        self.query = Some(query);
    }

    fn answer(&mut self, list: Option<Languages>, out: &mut Vec<Effect>) {
        if self.query.take().is_some() {
            out.push(Effect::Languages(list));
        }
    }

    fn message(&mut self, now: u64, msg: Result<FromHelper, Error>, out: &mut Vec<Effect>) {
        let msg = match msg {
            // Also of a helper that is on its way out: it closes its film first.
            Ok(FromHelper::Made(made))
                if matches!(
                    self.process,
                    Process::Quitting { .. } | Process::Killing { .. } | Process::Live(Live { ready: true, .. })
                ) =>
            {
                out.push(Effect::Made(made));
                return;
            }
            other => other,
        };
        let Process::Live(live) = &mut self.process else {
            return;
        };
        match msg {
            Ok(FromHelper::Ready {}) if !live.ready => {
                live.ready = true;
                live.last_ping = now;
                // The supervisor drains these effects in order before the pending Run.
                if let Some(language) = self.language {
                    out.push(Effect::Send(ToHelper::Interface { language }));
                }
                if let Some(prefs) = self.annotate_prefs {
                    out.push(Effect::Send(ToHelper::AnnotatePrefs(prefs)));
                }
                if let Some(prefs) = self.recognition.clone() {
                    out.push(Effect::Send(ToHelper::Recognition(prefs)));
                }
                if let Some(sounds) = self.sounds.clone() {
                    out.push(Effect::Send(ToHelper::Sounds(sounds.clone())));
                    out.push(Effect::Sounds(sounds));
                }
                if let Some(choices) = self.choices {
                    out.push(Effect::Send(ToHelper::Choices(choices)));
                    out.push(Effect::Choices(choices));
                }
                out.push(Effect::Ready);
                if let Some(query) = &mut self.query {
                    live.request_list(query, out);
                }
            }
            Ok(FromHelper::Languages { list }) if live.ready => {
                live.owes_list = false;
                match &mut self.query {
                    // Read before this query was made. Ask again.
                    Some(query) if !query.sent => live.request_list(query, out),
                    _ => self.answer(list, out),
                }
            }
            Ok(FromHelper::AnnotatePrefs(prefs)) if live.ready => {
                self.annotate_prefs = Some(prefs);
            }
            Ok(FromHelper::Recognition(prefs)) if live.ready => {
                self.recognition = Some(prefs.clone());
                out.push(Effect::Recognition(prefs));
            }
            Ok(FromHelper::RecordSwitches(switches)) if live.ready => out.push(Effect::RecordSwitches(switches)),
            Ok(FromHelper::Sounds(sounds)) if live.ready => {
                self.sounds = Some(sounds.clone());
                out.push(Effect::Sounds(sounds));
            }
            Ok(FromHelper::Choices(choices)) if live.ready => {
                self.choices = Some(choices);
                out.push(Effect::Choices(choices));
            }
            Ok(FromHelper::Mismatch {}) if !live.ready => {
                self.process = Process::Quitting {
                    since: now,
                    reason: Stop::Mismatch,
                };
            }
            // Even a delayed reply proves liveness. Before ready there is nothing to clear.
            Ok(FromHelper::Pong {}) => live.unanswered_since = None,
            Ok(FromHelper::State(state)) if live.ready => {
                if !live.state.overlay || live.state.overlay_window != state.overlay_window {
                    live.poll = now;
                }
                live.state = state;
            }
            Ok(FromHelper::RequestSaveContext { id }) if live.ready => {
                out.push(Effect::SaveContext {
                    id,
                    previous: self.previous.clone(),
                });
            }
            Ok(FromHelper::Saved { folder, file_name }) if live.ready => {
                self.previous = Some(folder);
                out.push(Effect::Notify(HostNotice::Helper(Notice::Saved {
                    file_name,
                })));
            }
            Ok(FromHelper::Notice(n)) if live.ready => {
                out.push(Effect::Notify(HostNotice::Helper(n)))
            }
            Ok(FromHelper::IdleExit {}) if live.ready && live.state.idle() => {
                self.process = Process::Quitting {
                    since: now,
                    reason: Stop::Normal,
                }
            }
            Ok(FromHelper::Crashing {}) => self.crash(now, out),
            other => {
                out.push(Effect::Log(other.err().unwrap_or(Error::InvalidMessage)));
                self.kill(now, Stop::Protocol, out);
            }
        }
    }

    fn tick(&mut self, now: u64, out: &mut Vec<Effect>) {
        if (self.query.as_ref()).is_some_and(|q| now.saturating_sub(q.since) >= LANGUAGES_TIMEOUT) {
            self.answer(None, out);
        }
        match &mut self.process {
            Process::Live(live) if !live.ready => {
                if now.saturating_sub(live.started) >= STARTUP_TIMEOUT {
                    // A late host tick must still count the missed startup deadline.
                    self.record_early_crash();
                    self.kill(now, Stop::StartupFailed, out);
                }
            }
            Process::Live(live) => {
                if live.heartbeat_expired(now) {
                    self.crash(now, out);
                    return;
                }
                if now.saturating_sub(live.last_ping) >= POLL {
                    live.last_ping = now;
                    live.unanswered_since.get_or_insert(now);
                    out.push(Effect::Send(ToHelper::Ping {}));
                }
                if live.state.overlay && now.saturating_sub(live.poll) >= POLL {
                    if let Some(window) = live.state.overlay_window {
                        live.poll = now;
                        out.push(Effect::PollHung(window));
                    }
                }
            }
            Process::Quitting { since, reason } if now.saturating_sub(*since) >= QUIT_GRACE => {
                let reason = match reason {
                    Stop::Normal => Stop::Forced,
                    other => *other,
                };
                self.kill(now, reason, out);
            }
            Process::Killing {
                since, timed_out, ..
            } if !*timed_out && now.saturating_sub(*since) >= EXIT_WAIT => {
                *timed_out = true;
                out.push(Effect::Notify(HostNotice::ExitTimeout));
            }
            _ => {}
        }
    }

    fn quit(&mut self, now: u64, source: EventSource, out: &mut Vec<Effect>) {
        let (status, reason) = match source {
            EventSource::Disable => (Status::Disabled, QuitReason::Disable),
            EventSource::HostExit => (Status::Exiting, QuitReason::HostExit),
        };
        self.status = status;
        self.deferred_action = false;
        if matches!(self.process, Process::Live(_)) {
            out.push(Effect::Send(ToHelper::Quit { reason }));
            self.process = Process::Quitting {
                since: now,
                reason: Stop::Normal,
            };
        }
    }

    fn kill(&mut self, now: u64, reason: Stop, out: &mut Vec<Effect>) {
        if matches!(self.process, Process::Live(_) | Process::Quitting { .. }) {
            self.process = Process::Killing {
                since: now,
                reason,
                timed_out: false,
            };
            out.push(Effect::Kill);
        }
    }

    // Count at detection, never at the end of the asynchronous kill.
    // SC-EDGE-103, owner decision 2026-12-19. Forced stops leave the streak unchanged.
    fn record_early_crash(&mut self) {
        self.crashes += 1;
        if self.crashes == 3 {
            self.status = Status::Paused;
        }
    }

    fn count_crash(&mut self, now: u64, started: u64) {
        if now.saturating_sub(started) <= EARLY_CRASH {
            self.record_early_crash();
        } else {
            self.crashes = 0;
        }
    }

    fn crash(&mut self, now: u64, out: &mut Vec<Effect>) {
        if let Process::Live(live) = &self.process {
            self.count_crash(now, live.started);
            self.kill(now, Stop::Crash, out);
        }
    }

    fn exited(&mut self, now: u64, out: &mut Vec<Effect>) {
        let stop = match std::mem::replace(&mut self.process, Process::Absent) {
            Process::Absent => return,
            Process::Live(live) => {
                self.count_crash(now, live.started);
                Stop::Crash
            }
            Process::Quitting { reason, .. } | Process::Killing { reason, .. } => reason,
        };
        if matches!(stop, Stop::Normal) {
            self.crashes = 0;
        }
        if let Some(notice) = stop.notice() {
            out.push(Effect::Notify(notice));
            if self.status == Status::Paused {
                out.push(Effect::Notify(HostNotice::Paused));
            }
        }
        let enabled = self.status == Status::Enabled;
        // An idle exit may cross a request that was already sent.
        let again = |q: &Query| enabled && (q.next || matches!(stop, Stop::Normal));
        let again = self.query.as_ref().is_some_and(again);
        if again {
            self.query
                .iter_mut()
                .for_each(|q| (q.sent, q.next) = (false, false));
        } else {
            self.answer(None, out);
        }
        if std::mem::take(&mut self.deferred_action) && enabled {
            out.push(Effect::StartHelper);
        } else if again {
            self.spare = true;
            out.push(Effect::StartForQuery);
        }
    }
}
