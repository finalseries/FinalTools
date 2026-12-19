//! Deterministic supervision. Times are monotonic milliseconds from the caller.
//! Each monitor belongs to one host session. Route events only from its current process.
use crate::{
    notice::HostNotice,
    wire::{Error, FromHelper, QuitReason, State, ToHelper, VERSION},
};

pub const POLL: u64 = 250;
pub const HEARTBEAT_TIMEOUT: u64 = 1_000;
pub const QUIT_GRACE: u64 = 1_000;
pub const EXIT_WAIT: u64 = 1_500;
pub const EARLY_CRASH: u64 = 10_000;
pub const IDLE: u64 = 30_000;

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
            Self::Disabled => "插件已停用",
            Self::Enabled => "已启用",
            Self::Paused => "已暂停，点此重新启用",
            Self::Exiting => "正在退出",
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
    PollHung(u64),
    Kill,
    Log(Error),
    Notify(HostNotice),
    /// Launch on demand and retain the triggering action until Ready.
    StartHelper,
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
    pong: u64,
    ping: u64,
    poll: u64,
    state: State,
    hung: bool,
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

#[derive(Debug)]
pub struct Monitor {
    process: Process,
    status: Status,
    crashes: u8,
    pending: Option<EventSource>,
}

impl Monitor {
    pub fn new(enabled: bool) -> Self {
        Self {
            process: Process::Absent,
            status: if enabled { Status::Enabled } else { Status::Disabled },
            crashes: 0,
            pending: None,
        }
    }

    pub fn status(&self) -> Status {
        self.status
    }
    pub fn crashes(&self) -> u8 {
        self.crashes
    }

    fn hung(&self, now: u64) -> bool {
        match &self.process {
            Process::Live(live) => live.hung || now.saturating_sub(live.pong) >= HEARTBEAT_TIMEOUT,
            Process::Killing { reason, timed_out, .. } => *timed_out || matches!(reason, Stop::Hung | Stop::Crash),
            _ => false,
        }
    }

    /// SC-REQ-119/120. An unresponsive helper cannot vouch for the last snapshot.
    pub fn needs_confirmation(&self, now: u64) -> bool {
        self.hung(now) || matches!(&self.process, Process::Live(live) if live.state.needs_confirmation())
    }

    /// Tick at the next deadline, including while the helper is starting or stopping.
    /// Effects describe I/O for the caller. Check status after a request or confirmation
    /// even when no process existed and no I/O was necessary.
    pub fn handle(&mut self, now: u64, event: Event) -> Vec<Effect> {
        let mut out = Vec::new();
        if let Process::Live(live) = &self.process {
            if now.saturating_sub(live.started) > EARLY_CRASH {
                self.crashes = 0;
            }
        }
        match event {
            Event::Started if self.status == Status::Enabled && matches!(self.process, Process::Absent) => {
                self.process = Process::Live(Live {
                    started: now,
                    ready: false,
                    pong: now,
                    ping: now,
                    poll: now,
                    state: State::default(),
                    hung: false,
                });
                out.push(Effect::Send(ToHelper::Hello { version: VERSION }));
            }
            Event::Invoke => match (&self.status, &self.process) {
                (Status::Paused, _) => out.push(Effect::Notify(HostNotice::Paused)),
                (Status::Enabled, Process::Absent) => out.push(Effect::StartHelper),
                (Status::Enabled, Process::Live(live)) if live.ready && !live.state.overlay => {
                    out.push(Effect::Allow)
                }
                _ => {}
            },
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
            Event::Request(source) if self.pending.is_none() && self.status != Status::Exiting => {
                if self.needs_confirmation(now) {
                    self.pending = Some(source);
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
                if let Some(source) = self.pending.take() {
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
                self.pending = None;
                self.status = Status::Exiting;
                self.kill(now, Stop::Forced, &mut out);
            }
            _ => {}
        }
        out
    }

    fn message(&mut self, now: u64, msg: Result<FromHelper, Error>, out: &mut Vec<Effect>) {
        let Process::Live(live) = &mut self.process else { return };
        match msg {
            Ok(FromHelper::Ready {}) if !live.ready => {
                live.ready = true;
                out.push(Effect::Ready);
            }
            Ok(FromHelper::Mismatch {}) if !live.ready => {
                self.process = Process::Quitting {
                    since: now,
                    reason: Stop::Mismatch,
                };
            }
            Ok(FromHelper::Pong {}) if live.ready => {
                if now.saturating_sub(live.pong) >= HEARTBEAT_TIMEOUT {
                    self.crash(now, out);
                } else {
                    live.pong = now;
                }
            }
            Ok(FromHelper::State(state)) if live.ready => {
                if !live.state.overlay || live.state.overlay_window != state.overlay_window {
                    live.poll = now;
                }
                live.state = state;
            }
            Ok(FromHelper::Notice(n)) if live.ready => out.push(Effect::Notify(HostNotice::Helper(n))),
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
        match &mut self.process {
            Process::Live(live) => {
                if now.saturating_sub(live.pong) >= HEARTBEAT_TIMEOUT {
                    self.crash(now, out);
                    return;
                }
                if now.saturating_sub(live.ping) >= POLL {
                    live.ping = now;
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
            Process::Killing { since, timed_out, .. }
                if !*timed_out && now.saturating_sub(*since) >= EXIT_WAIT =>
            {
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
    fn count_crash(&mut self, now: u64, started: u64) {
        if now.saturating_sub(started) <= EARLY_CRASH {
            self.crashes += 1;
            if self.crashes == 3 {
                self.status = Status::Paused;
            }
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
    }
}
