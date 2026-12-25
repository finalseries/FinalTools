//! The notes on real files (`specs/11-notes.md`, chapter 3; how it works is in `docs/11-notes/design.md`, section 4).
//!
//! - [`files`]: the folder of the notes, and every change to it.
//! - [`picture`]: whether a file is a picture that a note can hold.
//! - [`keeper`]: the thread that does the work, so that the window never waits for the disk.
//!
//! The log gets counts, ids and error codes, never a text, a name or a path the user chose (SAFE-1105).

pub mod files;
pub mod keeper;
pub mod picture;
mod sys;

pub use sys::random_id;
