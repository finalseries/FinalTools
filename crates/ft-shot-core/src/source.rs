//! Pictures from the clipboard or a file (09), without Windows or the clock.
//! The bytes come from other programs: sizes are checked before anything is
//! allocated, and an allocation that fails is an error. Debug output never
//! includes picture contents (SC-SAFE-15).
use std::{collections::TryReserveError, fmt};

pub mod dib;
mod exif;
pub mod format;
mod job;
mod pixels;
pub mod scan;
mod sniff;

pub use exif::Orientation;
pub use job::{JobId, Jobs, Stage};
pub use pixels::{eight_bits, Pixels, MAX_SIDE};
pub use sniff::{sniff, Kind, HEAD};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// Not one of the supported formats, or a variant that is not decoded.
    Unsupported,
    /// Truncated or inconsistent. Nothing of it may be shown (SC-EDGE-904).
    Damaged,
    /// SC-EDGE-910.
    OutOfMemory,
}

impl From<TryReserveError> for Error {
    fn from(_: TryReserveError) -> Self {
        Self::OutOfMemory
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Unsupported => "unsupported picture",
            Self::Damaged => "damaged picture",
            Self::OutOfMemory => "out of memory",
        })
    }
}

impl std::error::Error for Error {}

/// Little-endian fields. None past the end.
fn u16_at(bytes: &[u8], at: usize) -> Option<u16> {
    let field = bytes.get(at..)?.first_chunk()?;
    Some(u16::from_le_bytes(*field))
}

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    let field = bytes.get(at..)?.first_chunk()?;
    Some(u32::from_le_bytes(*field))
}
