//! Logic the FinalTools modules share that needs no operating-system call.
#![forbid(unsafe_code)]

pub mod concepts;
pub mod han;
pub mod matcher;
pub mod name;
pub mod pathkey;
pub mod placement;
pub mod reading;
pub mod summon;
pub mod surface;
pub mod text;

/// A deliberate clippy warning (needless return) to prove that the lint job turns `tests` red. Not for merging.
pub fn ci_clippy_proof() -> u32 {
    return 1;
}
