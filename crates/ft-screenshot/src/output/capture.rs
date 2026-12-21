//! One controller per capture overlay. The UI owns the region, marks and
//! frozen desktop. Only render the selected, flattened pixels on demand.
use super::{
    copy::{self, Attempt, DibV5, Pending, Progress},
    dialog::Action,
    Error, Image,
};
use ft_shot_core::{
    notice::{Notice, SaveError},
    region::{DesktopRect, Effect, Region},
    settings::{SaveMode, Selection},
    wire::SaveOptions,
};
use std::{io, sync::mpsc::TryRecvError};

#[cfg(test)]
mod tests;

/// A successful start owns an exclusive completion channel and reports its
/// own notices. Dropping the job must cancel any uncommitted publication.
pub trait SaveJob: Sized {
    type Owner;
    // A freshly cropped Vec can move straight to the worker. No second,
    // infallible desktop-sized allocation to promote it to a shared slice.
    type Pixels: AsRef<[u8]>;
    fn launch(
        owner: &Self::Owner,
        options: SaveOptions,
        action: Action,
        rect: DesktopRect,
        bgra: Self::Pixels,
    ) -> io::Result<Self>;
    fn poll(&self) -> Result<Result<(), Error>, TryRecvError>;
}

/// No system implementation until failure preserves all previous formats.
pub type Clipboard = Box<dyn FnMut(DibV5) -> Attempt<DibV5>>;

#[must_use]
#[derive(Debug, PartialEq, Eq)]
pub enum Update {
    Ignored,
    /// An effect for the overlay, pin or OCR handler.
    Pass(Effect),
    CopyUnavailable,
    /// Poll the current job on the UI loop. Never block the window thread.
    Poll,
    RetryAt(u64),
    /// Show the normal toolbar over the unchanged selection.
    Recover {
        save_as: bool,
        notice: Option<Notice>,
    },
    /// Restore pins and foreground once. The save worker already sent Saved.
    Finish {
        notice: Option<Notice>,
    },
}

enum State<J> {
    Ready,
    Copying(Pending<DibV5>),
    Saving(J),
    Closed,
}

enum Operation {
    Copy,
    Save(Action),
}

pub struct Capture<J: SaveJob> {
    owner: J::Owner,
    snapshot: SaveOptions,
    clipboard: Option<Clipboard>,
    state: State<J>,
    save_as: bool,
}

impl<J: SaveJob> Capture<J> {
    pub fn new(owner: J::Owner, snapshot: SaveOptions, clipboard: Option<Clipboard>) -> Self {
        Self {
            owner,
            snapshot,
            clipboard,
            state: State::Ready,
            save_as: false,
        }
    }

    /// Keep the current selection and marks stable during output. Cancellation
    /// and display invalidation must remain available.
    pub fn busy(&self) -> bool {
        matches!(self.state, State::Copying(_) | State::Saving(_))
    }

    /// Toolbar buttons dispatch Selected just like Region::input. A renderer
    /// returns None on allocation failure. It never runs for an ignored event.
    pub fn handle(
        &mut self,
        effect: Effect,
        region: &Region,
        render: impl FnOnce(DesktopRect) -> Option<J::Pixels>,
    ) -> Update {
        if matches!(self.state, State::Closed) {
            return Update::Ignored;
        }
        match effect {
            Effect::Close => {
                self.invalidate();
                Update::Pass(effect)
            }
            Effect::ConfirmDiscard => Update::Pass(effect),
            Effect::None => Update::Ignored,
            _ if self.busy() => Update::Ignored,
            Effect::Selected(Selection::Copy) => self.begin(region, Operation::Copy, render),
            Effect::Selected(Selection::Save) => {
                self.begin(region, Operation::Save(Action::Save), render)
            }
            _ => Update::Pass(effect),
        }
    }

    pub fn save_as(
        &mut self,
        region: &Region,
        render: impl FnOnce(DesktopRect) -> Option<J::Pixels>,
    ) -> Update {
        if !self.save_as || !matches!(self.state, State::Ready) {
            return Update::Ignored;
        }
        self.begin(region, Operation::Save(Action::SaveAs), render)
    }

    fn begin(
        &mut self,
        region: &Region,
        operation: Operation,
        render: impl FnOnce(DesktopRect) -> Option<J::Pixels>,
    ) -> Update {
        let Some(rect) = region.rect() else {
            return Update::Ignored;
        };
        if matches!(operation, Operation::Copy) && self.clipboard.is_none() {
            return Update::CopyUnavailable;
        }
        let failed = |this: &mut Self, notice| match operation {
            Operation::Save(_) => this.save_failure(Some(notice)),
            Operation::Copy => this.recover(Some(notice)),
        };
        let Some(bgra) = render(rect) else {
            return failed(self, Notice::OutOfMemory);
        };
        let width = rect.right.abs_diff(rect.left);
        let height = rect.bottom.abs_diff(rect.top);
        if (width as usize)
            .checked_mul(height as usize)
            .and_then(|n| n.checked_mul(4))
            != Some(bgra.as_ref().len())
        {
            return failed(self, Notice::CaptureFailed);
        }
        self.state = if let Operation::Save(action) = operation {
            match J::launch(&self.owner, self.snapshot.clone(), action, rect, bgra) {
                Ok(job) => State::Saving(job),
                Err(e) => {
                    return self.save_failure(Some(if e.kind() == io::ErrorKind::OutOfMemory {
                        Notice::OutOfMemory
                    } else {
                        Notice::SaveFailed {
                            reason: SaveError::Write,
                        }
                    }))
                }
            }
        } else {
            match copy::prepare(&Image {
                width,
                height,
                bgra: bgra.as_ref(),
            }) {
                Ok(pending) => State::Copying(pending),
                Err(notice) => return self.recover(Some(notice)),
            }
        };
        Update::Poll
    }

    /// A wakeup carries no payload or completion. Each save owns its receiver,
    /// so a stale wakeup can never deliver a different capture's result.
    pub fn poll(&mut self, now_ms: u64) -> Update {
        match std::mem::replace(&mut self.state, State::Closed) {
            State::Saving(job) => match job.poll() {
                Ok(Ok(())) => Update::Finish { notice: None },
                Ok(Err(Error::Cancelled)) => self.recover(None),
                Ok(Err(_)) => self.save_failure(None),
                Err(TryRecvError::Disconnected) => self.save_failure(Some(Notice::SaveFailed {
                    reason: SaveError::Write,
                })),
                Err(TryRecvError::Empty) => {
                    self.state = State::Saving(job);
                    Update::Poll
                }
            },
            State::Copying(pending) => {
                let commit = self.clipboard.as_mut().expect("copy requires an adapter");
                match pending.poll(now_ms, commit) {
                    Progress::Retry { pending, at_ms } => {
                        self.state = State::Copying(pending);
                        Update::RetryAt(at_ms)
                    }
                    Progress::Finished(Notice::Copied) => Update::Finish {
                        notice: Some(Notice::Copied),
                    },
                    Progress::Finished(notice) => self.recover(Some(notice)),
                }
            }
            other => {
                self.state = other;
                Update::Ignored
            }
        }
    }

    fn save_failure(&mut self, notice: Option<Notice>) -> Update {
        self.save_as = self.snapshot.save_mode == SaveMode::Automatic;
        self.recover(notice)
    }

    fn recover(&mut self, notice: Option<Notice>) -> Update {
        self.state = State::Ready;
        Update::Recover {
            save_as: self.save_as,
            notice,
        }
    }

    /// Call before tearing down the source on display change or shutdown.
    /// Dropping a save job cancels the writer. Dropping a copy discards its
    /// only pending payload, even if a retry timer is already queued.
    pub fn invalidate(&mut self) {
        self.state = State::Closed;
    }
}
