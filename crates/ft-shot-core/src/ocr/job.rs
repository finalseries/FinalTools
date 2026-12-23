//! One entry per recognition still wanted. A job leaves the table as soon as
//! it ends for any reason, so a late result has no entry and opens no window.
use super::OutOfMemory;
use crate::pin::PinId;

/// SC-EDGE-804. Milliseconds, counted from the start of recognition.
pub const TIMEOUT: u64 = 20_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct JobId(u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Capture,
    Pin(PinId),
    /// An open result, in another language.
    Result(u64),
}

struct Job {
    id: JobId,
    source: Source,
    started: u64,
}

/// Times are monotonic milliseconds from the caller.
#[derive(Default)]
pub struct Jobs {
    last: u64,
    running: Vec<Job>,
}

impl Jobs {
    /// None while the same source is still being recognised (SC-EDGE-808).
    pub fn start(&mut self, source: Source, now: u64) -> Result<Option<JobId>, OutOfMemory> {
        if self.running.iter().any(|job| job.source == source) {
            return Ok(None);
        }
        self.running.try_reserve(1)?;
        self.last += 1;
        let id = JobId(self.last);
        self.running.push(Job {
            id,
            source,
            started: now,
        });
        Ok(Some(id))
    }

    /// The caller asks the engine to stop, but never waits for it.
    pub fn cancel(&mut self, source: Source) -> Option<JobId> {
        self.take(|job| job.source == source).map(|job| job.id)
    }

    /// None for a job that was cancelled or timed out. Drop its result.
    pub fn finish(&mut self, id: JobId) -> Option<Source> {
        self.take(|job| job.id == id).map(|job| job.source)
    }

    /// Call until None. Deliver results that already arrived first.
    pub fn expire(&mut self, now: u64) -> Option<(JobId, Source)> {
        self.take(|job| now.saturating_sub(job.started) >= TIMEOUT)
            .map(|job| (job.id, job.source))
    }

    /// `State::recognizing`.
    pub fn active(&self) -> bool {
        !self.running.is_empty()
    }

    fn take(&mut self, wanted: impl Fn(&Job) -> bool) -> Option<Job> {
        let at = self.running.iter().position(wanted)?;
        Some(self.running.remove(at))
    }
}
