//! Copy and cut write one text and no other format (SC-REQ-813–816).
#[cfg(not(feature = "shot-test-actions"))]
use crate::overlay::pick::clipboard::{block, System};
#[cfg(any(test, not(feature = "shot-test-actions")))]
use crate::overlay::pick::clipboard::{put, Clipboard};
use ft_screenshot::output::copy::{Attempt, Pending, Progress};
use ft_shot_core::{notice::Notice, ocr::Copy};
use std::sync::atomic::{AtomicU64, Ordering};
use windows::Win32::Foundation::HWND;

/// One attempt with the text of a `Copy`.
pub type Commit = Box<dyn FnMut(&[u16]) -> Attempt<()>>;

/// Acceptance builds walk the same flow without touching the clipboard.
#[cfg(feature = "shot-test-actions")]
pub fn adapter(_: HWND) -> Commit {
    Box::new(|_| Attempt::Committed)
}

/// The owner must be a window of the calling thread, never null.
#[cfg(not(feature = "shot-test-actions"))]
pub fn adapter(owner: HWND) -> Commit {
    Box::new(move |text| write(&mut System(owner), block(text.iter().copied())))
}

/// The memory is complete before the old contents go.
#[cfg(any(test, not(feature = "shot-test-actions")))]
pub(super) fn write<C: Clipboard>(clipboard: &mut C, block: Option<C::Block>) -> Attempt<()> {
    block.map_or(Attempt::OutOfMemory, |block| put(clipboard, block))
}

pub(super) struct Writing {
    pub copy: Copy,
    pub cut: bool,
    /// Order of the requests, across all windows.
    pub turn: u64,
    pending: Pending<()>,
}

impl Writing {
    pub fn new(copy: Copy, cut: bool) -> Self {
        static TURN: AtomicU64 = AtomicU64::new(0);
        Self {
            copy,
            cut,
            turn: TURN.fetch_add(1, Ordering::Relaxed),
            pending: Pending::new(()),
        }
    }

    /// Ok while another attempt is due.
    pub fn poll(self, now: u64, commit: &mut Commit) -> Result<Self, (Copy, bool, Notice)> {
        let Self {
            copy,
            cut,
            turn,
            pending,
        } = self;
        match pending.poll(now, |()| commit(copy.text())) {
            Progress::Retry { pending, .. } => Ok(Self {
                copy,
                cut,
                turn,
                pending,
            }),
            Progress::Finished(notice) => Err((copy, cut, notice)),
        }
    }
}
