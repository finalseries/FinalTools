//! Reads the chosen file once, only to read it, and closes it before anything
//! is decoded (SC-REQ-908). Other programs may use, rename or delete it.
use super::decode::{decode, is_webp, webp};
use ft_clip_core::store::blob::{BlobKind, PixelCheck, PixelHead, PIXEL_HEAD_LEN};
use ft_shot_core::{
    notice::{Notice, PinError},
    source::{sniff, Error, Pixels, Stage, HEAD},
};
use std::{
    fs::File,
    io::{self, ErrorKind, Read},
    os::windows::io::AsRawHandle,
    panic::{catch_unwind, AssertUnwindSafe},
    path::Path,
    sync::{
        atomic::{AtomicBool, Ordering},
        Mutex,
    },
};
use windows::Win32::{
    Foundation::{
        ERROR_BUFFER_OVERFLOW, ERROR_FILENAME_EXCED_RANGE, ERROR_FILE_NOT_FOUND,
        ERROR_PATH_NOT_FOUND, HANDLE,
    },
    Storage::FileSystem::{GetFileType, FILE_TYPE_DISK},
};

/// Each one that arrives restarts the time limit.
const PART: usize = 256 << 10;

/// Blocks. `enter` hears of every step on the way. After `stop` nobody wants
/// the result, and nothing new begins.
pub fn load(
    path: &Path,
    stop: &AtomicBool,
    enter: &mut dyn FnMut(Stage),
) -> Result<Pixels, Notice> {
    load_with(path, no_picture, |file| decode(&file), stop, enter)
}

/// The same for a picture that was found, which can also be a WebP
/// (15-shots' REQ-1503 and REQ-1523).
pub fn load_found(
    path: &Path,
    stop: &AtomicBool,
    enter: &mut dyn FnMut(Stage),
) -> Result<Pixels, Notice> {
    let wrong = |head: &[u8]| no_picture(head).filter(|_| !is_webp(head));
    let decode = |file: Vec<u8>| {
        if is_webp(&file) {
            webp(&file)
        } else {
            decode(&file)
        }
    };
    load_with(path, wrong, decode, stop, enter)
}

/// The same for the pixel file of an item in the clipboard history.
pub fn load_pixels(
    path: &Path,
    stop: &AtomicBool,
    enter: &mut dyn FnMut(Stage),
) -> Result<Pixels, Notice> {
    load_with(path, |_| None, pixels, stop, enter)
}

fn load_with(
    path: &Path,
    wrong: Wrong,
    decode: fn(Vec<u8>) -> Result<Pixels, Error>,
    stop: &AtomicBool,
    enter: &mut dyn FnMut(Stage),
) -> Result<Pixels, Notice> {
    let file = read(|| open(path), wrong, stop, &mut || enter(Stage::Loading))?;
    enter(Stage::Decoding);
    // One at a time, so that their memory does not add up.
    static DECODER: Mutex<()> = Mutex::new(());
    let _turn = DECODER.lock().unwrap_or_else(|e| e.into_inner());
    go_on(stop)?;
    // A decoder that gives up on a file must not leave the job without an end.
    let mark = ft_win_common::crash::mark();
    let decoded = catch_unwind(AssertUnwindSafe(|| decode(file)));
    if decoded.is_err() {
        ft_win_common::crash::caught(mark);
    }
    decoded.unwrap_or(Err(Error::Damaged)).map_err(notice)
}

/// What is the matter with a file that begins like this.
type Wrong = fn(&[u8]) -> Option<PinError>;

fn no_picture(head: &[u8]) -> Option<PinError> {
    sniff(head).is_none().then_some(PinError::Unsupported)
}

fn pixels(mut file: Vec<u8>) -> Result<Pixels, Error> {
    let head = PixelHead::decode(BlobKind::Pixels, &file).ok_or(Error::Damaged)?;
    let mut check = PixelCheck::new(head);
    check.update(&file[PIXEL_HEAD_LEN..]);
    if !check.matches() {
        return Err(Error::Damaged);
    }
    file.drain(..PIXEL_HEAD_LEN);
    let mut pixels = Pixels::new(head.width, head.height, file, false)?;
    pixels.show_if_invisible();
    Ok(pixels)
}

fn go_on(stop: &AtomicBool) -> Result<(), Notice> {
    if stop.load(Ordering::Acquire) {
        return Err(failed(PinError::Unreadable));
    }
    Ok(())
}

fn failed(reason: PinError) -> Notice {
    Notice::PinFailed { reason }
}

fn notice(error: Error) -> Notice {
    match error {
        Error::Unsupported => failed(PinError::Unsupported),
        Error::Damaged => failed(PinError::Damaged),
        Error::OutOfMemory => Notice::OutOfMemory,
    }
}

/// The path and the message of the system stay here (SC-SAFE-15).
fn refusal(error: &io::Error) -> Notice {
    let is =
        |code: windows::Win32::Foundation::WIN32_ERROR| error.raw_os_error() == Some(code.0 as i32);
    if is(ERROR_FILE_NOT_FOUND) || is(ERROR_PATH_NOT_FOUND) {
        failed(PinError::NotFound)
    } else if is(ERROR_FILENAME_EXCED_RANGE) || is(ERROR_BUFFER_OVERFLOW) {
        failed(PinError::PathTooLong)
    } else {
        failed(PinError::Unreadable)
    }
}

/// `File::open` asks for reading alone and shares reading, writing and
/// deleting. https://doc.rust-lang.org/std/os/windows/fs/trait.OpenOptionsExt.html#tymethod.share_mode
fn open(path: &Path) -> io::Result<File> {
    let file = File::open(path)?;
    // SAFETY: the handle is open. Devices and pipes could block for good.
    let kind = unsafe { GetFileType(HANDLE(file.as_raw_handle())) };
    if kind != FILE_TYPE_DISK {
        return Err(ErrorKind::InvalidInput.into());
    }
    Ok(file)
}

fn read<F: Read>(
    open: impl FnOnce() -> io::Result<F>,
    wrong: Wrong,
    stop: &AtomicBool,
    progress: &mut dyn FnMut(),
) -> Result<Vec<u8>, Notice> {
    let mut file = open().map_err(|e| refusal(&e))?;
    let mut bytes = Vec::new();
    let mut known = false;
    loop {
        // Also after an interruption, which may be the attempt to stop this.
        go_on(stop)?;
        let len = bytes.len();
        // Nothing but the beginning of a file that is no picture.
        let part = if known { PART } else { HEAD - len };
        bytes.try_reserve(part).map_err(|_| Notice::OutOfMemory)?;
        bytes.resize(len + part, 0);
        let got = match file.read(&mut bytes[len..]) {
            Err(e) if e.kind() == ErrorKind::Interrupted => {
                bytes.truncate(len);
                continue;
            }
            got => got.map_err(|e| refusal(&e))?,
        };
        bytes.truncate(len + got);
        progress();
        if !known && (got == 0 || bytes.len() == HEAD) {
            if let Some(reason) = wrong(&bytes) {
                return Err(failed(reason));
            }
            known = true;
        } else if got == 0 {
            return Ok(bytes);
        }
    }
}

#[cfg(test)]
mod tests;
