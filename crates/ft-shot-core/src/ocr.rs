//! Text recognition without the engine, the windows or the clock (08).
//! Nothing here that holds text implements Debug, so recognised or edited
//! text cannot end up in a log or a panic message (SC-SAFE-15).
mod document;
mod job;
mod language;
mod text;

pub use document::{Change, Copy, Document, OutOfMemory};
pub use job::{JobId, Jobs, Source, TIMEOUT};
pub use language::{choose, Choice};
pub use text::Text;
