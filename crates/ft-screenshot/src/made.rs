//! What the host is told of a picture or a film (15's REQ-1505). None of it goes
//! into the file or on the clipboard, and nothing waits for it.
use ft_shot_core::wire::{FromHelper, Kind, Made, Out, ProgramName};
use std::{
    os::windows::ffi::OsStrExt,
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

/// The sequence number of the clipboard, right after a copy of ours. None if
/// another program was there since.
pub type Number = Box<dyn Fn() -> Option<u32>>;

/// A picture of the screen, and the program that was in use for it.
#[derive(Clone)]
pub struct Taken {
    pub kind: Kind,
    pub program: Option<ProgramName>,
}

impl Taken {
    pub fn saved(&self, file: &Path, length_ms: Option<u32>) -> FromHelper {
        self.made(
            length_ms,
            Out::Saved(file.as_os_str().encode_wide().collect()),
        )
    }

    pub fn copied(&self, number: u32) -> FromHelper {
        self.made(None, Out::Copied(number))
    }

    fn made(&self, length_ms: Option<u32>, out: Out) -> FromHelper {
        let since = SystemTime::now().duration_since(UNIX_EPOCH);
        FromHelper::Made(Made {
            kind: self.kind,
            at: since.map_or(0, |time| time.as_millis() as i64),
            program: self.program.clone(),
            length_ms,
            out,
        })
    }
}
