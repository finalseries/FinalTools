//! The notes on real files (`specs/11-notes.md`, chapter 3; how it works is in `docs/11-notes/design.md`, section 4).
//!
//! - [`files`]: the folder of the notes, and every change to it.
//! - [`export`]: notes as Markdown files in a folder of the user's.
//! - [`picture`]: whether a file is a picture that a note can hold.
//! - [`intake`]: the thread that reads and checks the pictures that are to go into a note.
//! - [`keeper`]: the thread that does the rest of the work, so that the window never waits for the disk.
//! - [`vault`]: the recovery code, and sealing what is synchronised (`docs/11-notes/sync.md`, section 4).
//!
//! The log gets counts, ids and error codes, never a text, a name or a path the user chose (SAFE-1105).

pub mod export;
pub mod files;
pub mod intake;
pub mod keeper;
mod local;
pub mod picture;
mod sys;
pub mod vault;

pub use sys::random_id;
