//! Runs recognitions beside the UI thread (SC-REQ-803/804, SC-EDGE-802–805,
//! 808). The UI thread never waits for a running engine.
use super::engine::{Engine, Failure, Picture, Stop};
use ft_shot_core::{
    notice::Notice,
    ocr::{choose, JobId, Jobs, Languages, Page, Source, TIMEOUT},
};
use std::{
    collections::VecDeque,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc, Mutex, MutexGuard,
    },
    thread,
    time::Duration,
};

/// Longest wait for the installed languages. Measured cold: about 5 ms.
pub(super) const LOOKUP: Duration = Duration::from_millis(300);
/// Engines that ignore the request to stop keep their picture. Beyond this
/// many, a new recognition fails instead of taking more memory.
const STUCK: usize = 4;

/// What one recognition uses. A later change of the settings has no effect on it.
#[derive(Clone)]
pub struct Ready {
    /// What was asked for: None is the language of the system.
    wanted: Option<String>,
    language: String,
    installed: Languages,
    max: u32,
}

/// What came of one recognition, and what else could have read the picture.
pub struct Read {
    /// Never empty.
    pub page: Page,
    /// What was asked for when it started, and what it was read in.
    pub wanted: Option<String>,
    pub language: String,
    pub installed: Languages,
}

impl Ready {
    #[cfg(feature = "shot-test-actions")]
    pub fn max(&self) -> u32 {
        self.max
    }
}

struct Finished {
    id: JobId,
    /// After the time limit, although `poll` had not noticed yet.
    late: bool,
    result: Result<Read, Failure>,
}

/// The time of finishing is taken and the result stored under one lock.
/// Otherwise `poll` could declare a timeout between the two.
#[derive(Default)]
struct Outbox(Mutex<VecDeque<Finished>>);

impl Outbox {
    // Held for a moment only, never while an engine runs.
    fn lock(&self) -> MutexGuard<'_, VecDeque<Finished>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}

type Clock = Arc<dyn Fn() -> u64 + Send + Sync>;

pub struct Recognizer {
    engine: Arc<dyn Engine>,
    clock: Clock,
    wake: Arc<dyn Fn() + Send + Sync>,
    jobs: Jobs,
    /// One entry per thread that has not reported back, wanted or not.
    threads: Vec<(JobId, Arc<Stop>)>,
    /// Threads hold it weakly: once this is gone, no text is kept for anyone.
    outbox: Arc<Outbox>,
    looking: Arc<AtomicBool>,
    /// `LOOKUP`, except in tests that are not about it.
    pub(super) lookup: Duration,
}

impl Recognizer {
    /// Both run on other threads. `clock` is the one behind every `now`, and
    /// `wake` makes the owner call `poll`.
    pub fn new(
        engine: Arc<dyn Engine>,
        clock: impl Fn() -> u64 + Send + Sync + 'static,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Self {
        Self {
            engine,
            clock: Arc::new(clock),
            wake: Arc::new(wake),
            jobs: Jobs::default(),
            threads: Vec::new(),
            outbox: Arc::default(),
            looking: Arc::default(),
            lookup: LOOKUP,
        }
    }

    /// Call before anything becomes visible. None after a notice that says why.
    pub fn prepare(&self, stored: Option<&str>, notify: &mut dyn FnMut(Notice)) -> Option<Ready> {
        let Some(installed) = self.look_up() else {
            notify(Notice::OcrNoLanguage);
            return None;
        };
        let tags: Vec<_> = installed.languages.iter().map(|l| l.tag.as_str()).collect();
        let choice = choose(stored, &tags, &[installed.preferred]);
        if choice.invalid {
            notify(Notice::OcrLanguageInvalid);
        }
        let Some(tag) = choice.language.and_then(|i| tags.get(i)) else {
            notify(Notice::OcrNoLanguage);
            return None;
        };
        Some(Ready {
            wanted: stored.map(str::to_owned),
            language: (*tag).to_owned(),
            max: installed.max,
            installed: installed.languages,
        })
    }

    fn look_up(&self) -> Option<super::engine::Installed> {
        // One lookup at a time, so a stuck system call holds one thread at most.
        if self.looking.swap(true, Ordering::AcqRel) {
            return None;
        }
        let (tx, rx) = mpsc::channel();
        let (engine, looking) = (self.engine.clone(), self.looking.clone());
        let spawned = thread::Builder::new()
            .name("shot-languages".into())
            .spawn(move || {
                let installed = engine.installed();
                looking.store(false, Ordering::Release);
                let _ = tx.send(installed);
            });
        if spawned.is_err() {
            self.looking.store(false, Ordering::Release);
        }
        rx.recv_timeout(self.lookup).ok()?
    }

    /// False if this source is already being recognised (SC-EDGE-808).
    pub fn start(
        &mut self,
        source: Source,
        ready: Ready,
        picture: Picture,
        now: u64,
    ) -> Result<bool, Notice> {
        let (width, height) = picture.size();
        if width.max(height) > ready.max {
            return Err(Notice::OcrTooLarge { max: ready.max });
        }
        if self.threads.iter().filter(|(_, s)| s.requested()).count() >= STUCK {
            return Err(Notice::OcrFailed);
        }
        let oom = |_| Notice::OutOfMemory;
        self.threads
            .try_reserve(1)
            .map_err(|_| Notice::OutOfMemory)?;
        let Some(id) = self.jobs.start(source, now).map_err(oom)? else {
            return Ok(false);
        };
        let stop = Arc::new(Stop::default());
        let (engine, wake) = (self.engine.clone(), self.wake.clone());
        let (asked, clock) = (stop.clone(), self.clock.clone());
        let outbox = Arc::downgrade(&self.outbox);
        let spawned = thread::Builder::new()
            .name("shot-recognition".into())
            .spawn(move || {
                let result = engine.recognize(&ready.language, picture, &asked);
                let result = result.map(|page| Read {
                    page,
                    wanted: ready.wanted,
                    language: ready.language,
                    installed: ready.installed,
                });
                let Some(outbox) = outbox.upgrade() else {
                    return;
                };
                let mut finished = outbox.lock();
                let late = clock().saturating_sub(now) > TIMEOUT;
                finished.push_back(Finished { id, late, result });
                drop(finished);
                wake();
            });
        if spawned.is_err() {
            self.jobs.finish(id);
            return Err(Notice::OutOfMemory);
        }
        self.threads.push((id, stop));
        Ok(true)
    }

    /// No result and no notice will follow. False if nothing was running.
    pub fn cancel(&mut self, source: Source) -> bool {
        let id = self.jobs.cancel(source);
        if let Some(id) = id {
            self.stop(id);
        }
        id.is_some()
    }

    fn stop(&self, id: JobId) {
        for (_, stop) in self.threads.iter().filter(|(job, _)| *job == id) {
            stop.request();
        }
    }

    /// Call until None, after each wakeup and on every tick.
    pub fn poll(&mut self, now: u64) -> Option<(Source, Result<Read, Notice>)> {
        // A result that came in time wins, even if this call comes late.
        let outbox = self.outbox.clone();
        let mut finished = outbox.lock();
        while let Some(Finished { id, late, result }) = finished.pop_front() {
            self.threads.retain(|(job, _)| *job != id);
            let Some(source) = self.jobs.finish(id) else {
                continue;
            };
            let result = match result {
                _ if late => Err(Notice::OcrTimeout),
                Ok(read) if read.page.is_empty() => Err(Notice::OcrNoText),
                Ok(read) => Ok(read),
                Err(Failure::Memory) => Err(Notice::OutOfMemory),
                Err(Failure::Failed) => Err(Notice::OcrFailed),
            };
            return Some((source, result));
        }
        let (id, source) = self.jobs.expire(now)?;
        self.stop(id);
        Some((source, Err(Notice::OcrTimeout)))
    }

    #[cfg(test)]
    pub fn stored(&self) -> std::sync::Weak<impl Sized> {
        Arc::downgrade(&self.outbox)
    }

    /// `State::recognizing`.
    pub fn active(&self) -> bool {
        self.jobs.active()
    }
}
