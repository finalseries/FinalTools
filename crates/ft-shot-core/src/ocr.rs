//! Text recognition without the engine, the windows or the clock (08).
//! Nothing here that holds text implements Debug, so recognised or edited
//! text cannot end up in a log or a panic message (SC-SAFE-15).
use std::collections::TryReserveError;

mod document;
mod job;
mod language;
mod names;
mod options;
mod page;
mod text;
mod tidy;

pub use document::{Change, Copy, Document};
pub use job::{JobId, Jobs, Source, TIMEOUT};
pub use language::{choose, Choice, Language, Languages};
pub use names::chinese_name;
pub use options::{Layout, Recognition, TextSize};
pub use page::{Area, Page};
pub use text::Text;
pub use tidy::{Find, Tidy};

/// Carries no sizes or contents. Report it as `Notice::OutOfMemory`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OutOfMemory;

impl From<TryReserveError> for OutOfMemory {
    fn from(_: TryReserveError) -> Self {
        Self
    }
}
