//! Screenshots and screen recordings among the results of the input window (`specs/15-shots.md`), without any call to
//! the operating system. `docs/15-shots/design.md` says how the parts fit together.
//!
//! Types with names of files, programs or text from pictures print nothing of them (SAFE-1505).

pub mod class;
pub mod index;
pub mod query;
pub mod record;
pub mod texts;
pub mod wire;

use serde::{Deserialize, Serialize};
use std::fmt;

/// Milliseconds since the Unix epoch.
pub type Time = i64;

/// Where a picture or a film is.
#[derive(Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Place {
    /// The full path as Windows has it, in UTF-16.
    File(Vec<u16>),
    /// An item of the clipboard history.
    Clip(u64),
}

impl fmt::Debug for Place {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Place::File(p) => write!(f, "File({})", p.len()),
            Place::Clip(id) => write!(f, "Clip({id})"),
        }
    }
}

/// What it is (2.2 of the spec).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Class {
    Shot,
    LongShot,
    Film,
    Picture,
}

/// A file that keeps its number when it is renamed or moved on its drive.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct FileId {
    pub volume: u64,
    pub file: u128,
}

/// Whose text it is. The text of a file that was changed is not that of the file any more.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TextKey {
    Clip(u64),
    File { id: FileId, size: u64, modified: Time },
}
