//! Reads the clipboard through a process of its own (SC-REQ-901–904).
//!
//! `GetClipboardData` blocks until the source has rendered, for up to half a
//! minute, with the clipboard held against every other program. Windows offers
//! no way to call it off, but ending the process releases the clipboard at
//! once (SC-EDGE-902). That process is this program again, see `reader`. It
//! writes to an anonymous pipe and never to the disk.
use ft_shot_core::{
    notice::{Notice, PinError},
    source::{Pixels, Stage},
};
use std::{
    io::{self, Read, Write},
    process::{Command, Stdio},
    sync::mpsc,
    time::Duration,
};

/// The only argument of the reading process.
pub const ARGUMENT: &str = "--read-clipboard";

/// What the reading process says, one byte each. It ends after an outcome.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Tag {
    Started = 1,
    Opened,
    /// The clipboard is closed again.
    Copied,
    NoImage,
    Unreadable,
    OutOfMemory,
    /// Followed by the width and height, `reduced` as one byte, and the rows.
    Picture,
}

pub const UNREADABLE: Notice = Notice::PinFailed {
    reason: PinError::ClipboardUnreadable,
};
const NO_IMAGE: Notice = Notice::PinFailed {
    reason: PinError::NoImage,
};

pub fn send(pipe: &mut impl Write, pixels: &Pixels) -> io::Result<()> {
    let mut head = [0; 10];
    head[0] = Tag::Picture as u8;
    head[1..5].copy_from_slice(&pixels.width().to_le_bytes());
    head[5..9].copy_from_slice(&pixels.height().to_le_bytes());
    head[9] = pixels.reduced().into();
    pipe.write_all(&head)?;
    pipe.write_all(pixels.bgra())
}

enum Progress {
    Enter(Stage),
    Done(Result<Pixels, Notice>),
}

fn receive(pipe: &mut impl Read) -> Progress {
    let mut tag = [0];
    // The process ended without an outcome.
    if pipe.read_exact(&mut tag).is_err() {
        return Progress::Done(Err(UNREADABLE));
    }
    let tag = |t: Tag| tag[0] == t as u8;
    if tag(Tag::Started) {
        Progress::Enter(Stage::Opening)
    } else if tag(Tag::Opened) {
        Progress::Enter(Stage::Reading)
    } else if tag(Tag::Copied) {
        Progress::Enter(Stage::Decoding)
    } else if tag(Tag::Picture) {
        Progress::Done(picture(pipe))
    } else if tag(Tag::NoImage) {
        Progress::Done(Err(NO_IMAGE))
    } else if tag(Tag::OutOfMemory) {
        Progress::Done(Err(Notice::OutOfMemory))
    } else {
        Progress::Done(Err(UNREADABLE))
    }
}

fn picture(pipe: &mut impl Read) -> Result<Pixels, Notice> {
    let mut head = [0; 9];
    pipe.read_exact(&mut head).map_err(|_| UNREADABLE)?;
    let side = |at: usize| u32::from_le_bytes([head[at], head[at + 1], head[at + 2], head[at + 3]]);
    let (width, height) = (side(0), side(4));
    let len = (width as usize)
        .checked_mul(height as usize)
        .and_then(|n| n.checked_mul(4))
        .ok_or(Notice::OutOfMemory)?;
    let mut bgra = Vec::new();
    bgra.try_reserve_exact(len)
        .map_err(|_| Notice::OutOfMemory)?;
    pipe.take(len as u64)
        .read_to_end(&mut bgra)
        .map_err(|_| UNREADABLE)?;
    Pixels::new(width, height, bgra, head[8] != 0).map_err(|_| UNREADABLE)
}

/// Blocks for as long as the reading may take, four seconds at the most plus
/// the start of the process. The limits are kept here and not on the UI
/// thread, where an open menu could hold them up.
pub fn read(mut command: Command) -> Result<Pixels, Notice> {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| UNREADABLE)?;
    let result = match child.stdout.take() {
        Some(pipe) => outcome(pipe),
        None => Err(UNREADABLE),
    };
    // Either it has nothing more to say, or it is stuck with the clipboard
    // open. Its end also ends the thread at the pipe.
    let _ = child.kill();
    let _ = child.wait();
    result
}

fn outcome(mut pipe: impl Read + Send + 'static) -> Result<Pixels, Notice> {
    let (tx, rx) = mpsc::channel();
    std::thread::Builder::new()
        .name("shot-clipboard-pipe".into())
        .spawn(move || loop {
            let progress = receive(&mut pipe);
            let done = matches!(progress, Progress::Done(_));
            if tx.send(progress).is_err() || done {
                break;
            }
        })
        .map_err(|_| Notice::OutOfMemory)?;
    let mut limit = Stage::Opening.limit();
    loop {
        let next = match limit {
            Some(ms) => rx.recv_timeout(Duration::from_millis(ms)).ok(),
            None => rx.recv().ok(),
        };
        match next {
            Some(Progress::Enter(stage)) => limit = stage.limit(),
            Some(Progress::Done(result)) => return result,
            None => return Err(UNREADABLE),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    fn pixels() -> Pixels {
        let bgra = (0..3 * 2 * 4).collect();
        Pixels::new(3, 2, bgra, true).unwrap()
    }

    fn said(tags: &[Tag]) -> Vec<u8> {
        tags.iter().map(|&t| t as u8).collect()
    }

    /// Says what it is given and then nothing, without closing the pipe.
    struct Stuck(std::io::Cursor<Vec<u8>>);

    impl Read for Stuck {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            match self.0.read(buf)? {
                0 => loop {
                    std::thread::park();
                },
                n => Ok(n),
            }
        }
    }

    #[test]
    fn a_picture_crosses_the_pipe_unchanged_and_never_in_part() {
        let mut bytes = said(&[Tag::Started, Tag::Opened, Tag::Copied]);
        send(&mut bytes, &pixels()).unwrap();
        assert!(outcome(io::Cursor::new(bytes.clone())) == Ok(pixels()));
        for end in 0..bytes.len() {
            let cut = io::Cursor::new(bytes[..end].to_vec());
            assert!(outcome(cut) == Err(UNREADABLE), "{end}");
        }
    }

    #[test]
    fn each_outcome_has_its_notice() {
        for (tag, notice) in [
            (Tag::NoImage, NO_IMAGE),
            (Tag::Unreadable, UNREADABLE),
            (Tag::OutOfMemory, Notice::OutOfMemory),
        ] {
            let bytes = said(&[Tag::Started, Tag::Opened, tag]);
            assert!(outcome(io::Cursor::new(bytes)) == Err(notice));
        }
        assert!(outcome(io::Cursor::new(vec![200])) == Err(UNREADABLE));
        // A size nobody can have in memory.
        let mut huge = said(&[Tag::Picture]);
        huge.extend([0xff; 9]);
        assert!(outcome(io::Cursor::new(huge)) == Err(Notice::OutOfMemory));
    }

    #[test]
    fn opening_and_reading_have_their_own_limits() {
        for (tags, seconds) in [
            (vec![], 1),
            (vec![Tag::Started], 1),
            (vec![Tag::Started, Tag::Opened], 3),
        ] {
            let start = Instant::now();
            let result = outcome(Stuck(io::Cursor::new(said(&tags))));
            assert!(result == Err(UNREADABLE));
            let taken = start.elapsed();
            let limit = Duration::from_secs(seconds);
            assert!(taken >= limit && taken < limit + Duration::from_millis(500));
        }
    }
}
