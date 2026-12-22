//! Text recognition without the engine, the windows or the clock (08).
//! Nothing here that holds text implements Debug, so recognised or edited
//! text cannot end up in a log or a panic message (SC-SAFE-15).
use std::collections::TryReserveError;

mod document;
mod job;
mod language;
mod text;

pub use document::{Change, Copy, Document};
pub use job::{JobId, Jobs, Source, TIMEOUT};
pub use language::{choose, Choice, Language, Languages};
pub use text::Text;

/// Carries no sizes or contents. Report it as `Notice::OutOfMemory`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OutOfMemory;

impl From<TryReserveError> for OutOfMemory {
    fn from(_: TryReserveError) -> Self {
        Self
    }
}
