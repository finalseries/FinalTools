//! The text in pictures, as it is kept (REQ-1525, SAFE-1504). It is encrypted by whoever writes it to the drive.

use crate::TextKey;
use std::io;

/// Numbered files that hold the texts, each encrypted as a whole by who implements this.
pub trait Drawers: Send {
    fn list(&self) -> Vec<u32>;
    /// `None` when it is missing, damaged or of another account: it is dropped, and its pictures are read again.
    fn read(&self, drawer: u32) -> Option<Vec<u8>>;
    /// Takes the place of the one before in one step.
    fn write(&self, drawer: u32, plain: &[u8]) -> io::Result<()>;
    fn remove(&self, drawer: u32) -> io::Result<()>;
}

/// What became of reading a picture.
#[derive(Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Empty when there is none in it.
    Text(String),
    Failed,
}

/// All texts. Which pictures were read stays in memory, the texts themselves only from a search until [`Texts::rest`]
/// (PERF-1504).
pub struct Texts {}

impl Texts {
    pub fn open(_drawers: Box<dyn Drawers>) -> Texts {
        unimplemented!("ft-shots-core: texts")
    }

    /// Whether it was read in this language, or failed in it.
    pub fn is_read(&self, _key: &TextKey, _language: &str) -> bool {
        unimplemented!("ft-shots-core: texts")
    }

    /// Kept on the drive when this returns, in the place of what was read before in another language.
    pub fn put(&mut self, _key: TextKey, _language: &str, _outcome: Outcome) -> io::Result<()> {
        unimplemented!("ft-shots-core: texts")
    }

    /// Deletes those of all other pictures from the drive (SAFE-1504).
    pub fn keep(&mut self, _alive: &dyn Fn(&TextKey) -> bool) -> io::Result<()> {
        unimplemented!("ft-shots-core: texts")
    }

    pub fn clear(&mut self) -> io::Result<()> {
        unimplemented!("ft-shots-core: texts")
    }

    /// Lets go of the texts in memory.
    pub fn rest(&mut self) {}
}
