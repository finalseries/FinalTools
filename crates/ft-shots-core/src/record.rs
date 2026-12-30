//! What FinalTools keeps about its own screenshots and recordings (REQ-1505 to REQ-1507).

use crate::{Class, FileId, Time};
use serde::{Deserialize, Serialize};

/// The own record of one file, or of an item of the clipboard history, which keeps `file` empty.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Own {
    pub class: Class,
    pub at: Time,
    pub program: Option<String>,
    pub length_ms: Option<u32>,
    pub file: Option<OwnFile>,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OwnFile {
    pub id: FileId,
    /// Where it was last.
    pub path: Vec<u16>,
    pub size: u64,
    /// SHA-256 of the content, once it was worked out: finds the file on another drive.
    pub digest: Option<[u8; 32]>,
    /// Since when it is known to be gone.
    pub gone: Option<Time>,
}

/// How long the record of a file that is gone is kept (REQ-1507).
pub const KEPT_MS: Time = 30 * 24 * 3_600_000;

/// The own records of files. Those of the clipboard history are kept with its items.
#[derive(Default)]
pub struct Records {}

impl Records {
    /// What can be read of it, and whether something was damaged (SAFE-1507).
    pub fn decode(_bytes: &[u8]) -> (Records, bool) {
        unimplemented!("ft-shots-core: record")
    }

    pub fn encode(&self) -> Vec<u8> {
        unimplemented!("ft-shots-core: record")
    }

    /// Adds it, or takes the place of the one of the same file.
    pub fn put(&mut self, _own: Own) {
        unimplemented!("ft-shots-core: record")
    }

    pub fn all(&self) -> impl Iterator<Item = &Own> {
        std::iter::empty()
    }

    pub fn of(&self, _id: FileId) -> Option<&Own> {
        unimplemented!("ft-shots-core: record")
    }

    /// Records of files of this size that are not where they were: one of them may be this file on another drive.
    pub fn lost(&self, _size: u64) -> Vec<&Own> {
        unimplemented!("ft-shots-core: record")
    }

    /// It is gone for certain, not only its drive. Returns whether that is news.
    pub fn gone(&mut self, _id: FileId, _now: Time) -> bool {
        unimplemented!("ft-shots-core: record")
    }

    /// Drops those gone for [`KEPT_MS`]. Returns whether there were any.
    pub fn tidy(&mut self, _now: Time) -> bool {
        unimplemented!("ft-shots-core: record")
    }
}
