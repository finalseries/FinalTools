//! Notes (`specs/11-notes.md`) without any operating-system call. How the parts fit is in `docs/11-notes/design.md`.
//!
//! A note is a list of lines, each with an id of its own that stays with it while it is edited, moved and undone.
//! No type that holds what the user wrote prints it with `Debug` (SAFE-1105).
#![forbid(unsafe_code)]

pub mod desk;
pub mod edit;
pub mod export;
pub mod file;
pub mod fragment;
pub mod library;
pub mod merge;
pub mod note;
pub mod notes;
pub mod saves;
pub mod search;
