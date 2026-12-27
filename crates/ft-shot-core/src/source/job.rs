//! One entry per picture still wanted. A job leaves the table as soon as it
//! ends for any reason, so a late result has no entry and makes no pin.
use super::Error;

/// A job is always in one of these. The dialog comes before any of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    /// Trying to open the clipboard.
    Opening,
    /// The clipboard is open. The source may still have to render.
    Reading,
    /// Enter again whenever more of the file has arrived.
    Loading,
    Decoding,
}

impl Stage {
    /// Milliseconds: SC-REQ-904, SC-EDGE-902, and a file that stopped arriving.
    pub const fn limit(self) -> Option<u64> {
        match self {
            Self::Opening => Some(1_000),
            Self::Reading => Some(3_000),
            Self::Loading => Some(30_000),
            Self::Decoding => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct JobId(u64);

struct Job<T> {
    id: JobId,
    stage: Stage,
    entered: u64,
    request: T,
}

/// `T` is what the pin needs from the moment it was asked for. Times are
/// monotonic milliseconds from the caller.
pub struct Jobs<T> {
    last: u64,
    running: Vec<Job<T>>,
}

impl<T> Default for Jobs<T> {
    fn default() -> Self {
        Self {
            last: 0,
            running: Vec::new(),
        }
    }
}

impl<T> Jobs<T> {
    /// Every request is its own job, so two make two pins (SC-EDGE-913).
    pub fn start(&mut self, request: T, stage: Stage, now: u64) -> Result<JobId, Error> {
        self.running.try_reserve(1)?;
        self.last += 1;
        let id = JobId(self.last);
        self.running.push(Job {
            id,
            stage,
            entered: now,
            request,
        });
        Ok(id)
    }

    /// Restarts the time limit. False if the job already ended.
    pub fn enter(&mut self, id: JobId, stage: Stage, now: u64) -> bool {
        let job = self.running.iter_mut().find(|job| job.id == id);
        job.is_some_and(|job| {
            (job.stage, job.entered) = (stage, now);
            true
        })
    }

    /// None for a job that timed out or was cancelled. Drop its result.
    pub fn finish(&mut self, id: JobId) -> Option<T> {
        self.take(|job| job.id == id).map(|job| job.request)
    }

    /// Call until None. Deliver results that already arrived first.
    pub fn expire(&mut self, now: u64) -> Option<(JobId, Stage)> {
        self.take(|job| {
            job.stage
                .limit()
                .is_some_and(|limit| now.saturating_sub(job.entered) >= limit)
        })
        .map(|job| (job.id, job.stage))
    }

    /// The helper is ending. Results still on their way are void.
    pub fn cancel_all(&mut self) {
        self.running.clear();
    }

    pub fn active(&self) -> bool {
        !self.running.is_empty()
    }

    fn take(&mut self, wanted: impl Fn(&Job<T>) -> bool) -> Option<Job<T>> {
        let at = self.running.iter().position(wanted)?;
        Some(self.running.remove(at))
    }
}
