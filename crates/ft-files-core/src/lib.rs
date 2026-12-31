//! File search (specs/14-files.md) with no operating-system calls: which folders are searched, how the names are
//! kept, found, ranked and saved. See `docs/14-files/design.md`.
#![forbid(unsafe_code)]

pub mod block;
pub mod index;
pub mod kinds;
pub mod name;
pub mod pack;
pub mod query;
pub mod reading;
pub mod rules;
pub mod save;
pub mod scan;
pub mod search;
pub mod tier;
pub mod wire;
