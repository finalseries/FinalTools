//! What the host is told of a picture or a film (15's REQ-1505). None of it goes
//! into the file or on the clipboard, and nothing waits for it.
use ft_shot_core::wire::{FromHelper, Made, Out, Taken};
use std::{
    os::windows::ffi::OsStrExt,
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

/// The sequence number of the clipboard, right after a copy of ours. None if
/// another program was there since.
pub type Number = Box<dyn Fn() -> Option<u32>>;

pub fn saved(taken: &Taken, file: &Path, length_ms: Option<u32>) -> FromHelper {
    let file = file.as_os_str().encode_wide().collect();
    made(taken, length_ms, Out::Saved(file))
}

pub fn copied(taken: &Taken, number: u32) -> FromHelper {
    made(taken, None, Out::Copied(number))
}

fn made(taken: &Taken, length_ms: Option<u32>, out: Out) -> FromHelper {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    FromHelper::Made(Made {
        kind: taken.kind,
        at: since.map_or(0, |time| time.as_millis() as i64),
        program: taken.program.clone(),
        length_ms,
        out,
    })
}
