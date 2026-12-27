//! The process that reads the clipboard, and the only place that does. It
//! starts because "从剪贴板贴图" was run, reads one picture and ends. It never
//! writes to the clipboard (SC-REQ-902). Acceptance builds leave it out, so
//! they cannot read a real clipboard.
use super::clipboard::{send, Tag, ARGUMENT};
use ft_shot_core::source::{
    dib,
    format::{self, Plan},
    Error, Pixels, Stage,
};
use std::{
    fs::File,
    io::{self, Write},
    os::windows::io::AsHandle,
    sync::mpsc,
    time::{Duration, Instant},
};
use windows::{
    core::w,
    Win32::{
        Foundation::{GetLastError, SetLastError, ERROR_SUCCESS, HGLOBAL, HWND},
        System::{
            DataExchange::{CloseClipboard, EnumClipboardFormats, GetClipboardData, OpenClipboard},
            Diagnostics::Debug::{SetErrorMode, SEM_NOGPFAULTERRORBOX},
            Memory::{GlobalLock, GlobalSize, GlobalUnlock},
            Threading::{ExitProcess, GetCurrentProcess, TerminateProcess},
        },
        UI::WindowsAndMessaging::{CreateWindowExW, HWND_MESSAGE, WINDOW_EX_STYLE, WINDOW_STYLE},
    },
};

/// As for a copy (SC-REQ-303).
const RETRY: Duration = Duration::from_millis(10);

/// The Windows calls, so that tests need no clipboard.
trait Clipboard {
    fn open(&mut self) -> bool;
    /// The picture formats, in the order of the clipboard. `Error::Damaged`
    /// if they cannot be listed.
    fn formats(&self) -> Result<Vec<u32>, Error>;
    /// `Error::Damaged` if the source does not deliver.
    fn copy(&mut self, format: u32) -> Result<Vec<u8>, Error>;
    fn close(&mut self);
}

pub fn requested() -> bool {
    std::env::args_os().nth(1).is_some_and(|a| a == ARGUMENT)
}

/// Returns when the picture is in the pipe, or the other end is gone.
pub fn run() {
    // SAFETY: nothing of the picture may reach a crash report or a console.
    // https://learn.microsoft.com/en-us/windows/win32/api/errhandlingapi/nf-errhandlingapi-seterrormode
    unsafe { SetErrorMode(SEM_NOGPFAULTERRORBOX) };
    std::panic::set_hook(Box::new(|_| unsafe { ExitProcess(1) }));
    let Ok(pipe) = io::stdout().as_handle().try_clone_to_owned() else {
        return;
    };
    let limit = Duration::from_millis(Stage::Opening.limit().unwrap_or(0));
    let _ = System::new().and_then(|mut system| serve(&mut system, &mut File::from(pipe), limit));
}

fn serve(clipboard: &mut impl Clipboard, pipe: &mut impl Write, limit: Duration) -> io::Result<()> {
    let mut say = |tag: Tag| pipe.write_all(&[tag as u8]);
    say(Tag::Started)?;
    let start = Instant::now();
    while !clipboard.open() {
        if start.elapsed() >= limit {
            return say(Tag::Unreadable);
        }
        std::thread::sleep(RETRY);
    }
    say(Tag::Opened)?;
    let listed = clipboard.formats();
    let copies = listed.and_then(|listed| {
        format::plan(&listed)
            .map(|plan| copy(clipboard, plan, &listed))
            .transpose()
    });
    clipboard.close();
    if matches!(copies, Ok(None)) {
        return say(Tag::NoImage);
    }
    say(Tag::Copied)?;
    match copies.and_then(|copies| decode(copies.ok_or(Error::Damaged)?)) {
        Ok(pixels) => send(pipe, &pixels),
        Err(Error::OutOfMemory) => say(Tag::OutOfMemory),
        // This is not known to be "no picture".
        Err(Error::Unsupported | Error::Damaged) => say(Tag::Unreadable),
    }
}

enum Copies {
    V5(Vec<u8>),
    Both {
        dib: Vec<u8>,
        v5: Option<Vec<u8>>,
        v5_placed: bool,
    },
}

/// Keeps the clipboard only while copying. Decoding comes afterwards.
fn copy(clipboard: &mut impl Clipboard, plan: Plan, listed: &[u32]) -> Result<Copies, Error> {
    let Plan::DibThenV5 { v5_placed } = plan else {
        return Ok(Copies::V5(clipboard.copy(format::V5)?));
    };
    let dib = clipboard.copy(format::DIB)?;
    let v5 = match listed.contains(&format::V5) {
        true => match clipboard.copy(format::V5) {
            // One that Windows makes up has nothing the other lacks.
            Err(Error::Damaged) if !v5_placed => None,
            v5 => Some(v5?),
        },
        false => None,
    };
    Ok(Copies::Both { dib, v5, v5_placed })
}

fn decode(copies: Copies) -> Result<Pixels, Error> {
    match copies {
        Copies::V5(v5) => dib::from_clipboard(&v5, dib::Alpha::AsDeclared),
        Copies::Both { dib, v5, v5_placed } => format::choose(&dib, v5.as_deref(), v5_placed),
    }
}

struct System {
    window: HWND,
    /// Dropped when the clipboard is closed.
    open: Option<mpsc::Sender<()>>,
}

/// Ends the process if the clipboard is still open at the limit. The program
/// that started it does so as well, unless it has ended itself by then.
fn guard(limit: Duration) -> io::Result<mpsc::Sender<()>> {
    let (open, closed) = mpsc::channel::<()>();
    std::thread::Builder::new().spawn(move || {
        if closed.recv_timeout(limit) == Err(mpsc::RecvTimeoutError::Timeout) {
            // SAFETY: only this process, whose end releases the clipboard. The
            // other thread is stuck in a system call.
            unsafe {
                let _ = TerminateProcess(GetCurrentProcess(), 1);
            }
        }
    })?;
    Ok(open)
}

impl System {
    /// With a null window, another program can open the clipboard at the same
    /// time. The window ends with the process.
    fn new() -> io::Result<Self> {
        // SAFETY: a message-only window of a system class, on this thread.
        // https://learn.microsoft.com/en-us/windows/win32/winmsg/window-features#message-only-windows
        let window = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("STATIC"),
                None,
                WINDOW_STYLE(0),
                0,
                0,
                0,
                0,
                Some(HWND_MESSAGE),
                None,
                None,
                None,
            )?
        };
        Ok(Self { window, open: None })
    }
}

impl Clipboard for System {
    fn open(&mut self) -> bool {
        if unsafe { OpenClipboard(Some(self.window)) }.is_err() {
            return false;
        }
        let limit = Duration::from_millis(Stage::Reading.limit().unwrap_or(0));
        self.open = guard(limit).ok();
        if self.open.is_none() {
            self.close();
        }
        self.open.is_some()
    }

    /// https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-enumclipboardformats
    fn formats(&self) -> Result<Vec<u32>, Error> {
        let (mut listed, mut at) = (Vec::new(), 0);
        loop {
            // SAFETY: plain calls. Zero means the end, or a failure.
            let error = unsafe {
                SetLastError(ERROR_SUCCESS);
                at = EnumClipboardFormats(at);
                GetLastError()
            };
            match at {
                0 if error == ERROR_SUCCESS => return Ok(listed),
                0 => return Err(Error::Damaged),
                format::BITMAP | format::DIB | format::V5 => listed.push(at),
                _ => {}
            }
        }
    }

    /// The contents come from another program. Only their length is trusted,
    /// because the system vouches for it.
    /// https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-getclipboarddata
    fn copy(&mut self, format: u32) -> Result<Vec<u8>, Error> {
        // SAFETY: the clipboard owns the block. It stays valid until the
        // clipboard is closed, and is only read, within its size.
        unsafe {
            let block = GetClipboardData(format).map_err(|_| Error::Damaged)?;
            let block = HGLOBAL(block.0);
            let len = GlobalSize(block);
            let mut bytes = Vec::new();
            bytes.try_reserve_exact(len)?;
            let at = GlobalLock(block).cast::<u8>();
            if at.is_null() {
                return Err(Error::Damaged);
            }
            bytes.extend_from_slice(std::slice::from_raw_parts(at, len));
            let _ = GlobalUnlock(block);
            Ok(bytes)
        }
    }

    fn close(&mut self) {
        unsafe {
            let _ = CloseClipboard();
        }
        self.open = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIMIT: Duration = Duration::from_millis(200);

    /// Serves copies of its own. It has no access to the real clipboard.
    #[derive(Default)]
    struct Fake {
        busy: usize,
        unlisted: bool,
        blocks: Vec<(u32, Result<Vec<u8>, Error>)>,
        steps: Vec<String>,
    }

    impl Clipboard for Fake {
        fn open(&mut self) -> bool {
            self.steps.push("open".into());
            let free = self.busy == 0;
            self.busy = self.busy.saturating_sub(1);
            free
        }
        fn formats(&self) -> Result<Vec<u32>, Error> {
            if self.unlisted {
                return Err(Error::Damaged);
            }
            Ok(self.blocks.iter().map(|(f, _)| *f).collect())
        }
        fn copy(&mut self, format: u32) -> Result<Vec<u8>, Error> {
            self.steps.push(format!("copy {format}"));
            let block = self.blocks.iter().find(|(f, _)| *f == format);
            block.unwrap().1.clone()
        }
        fn close(&mut self) {
            self.steps.push("close".into());
        }
    }

    /// One pixel. With `alpha`, a V5 that declares it.
    fn dib(size: u32, alpha: u32, pixel: [u8; 4]) -> Vec<u8> {
        let mut bytes = vec![0; size as usize];
        let mut set = |at: usize, v: u32| bytes[at..at + 4].copy_from_slice(&v.to_le_bytes());
        set(0, size);
        set(4, 1);
        set(8, 1);
        set(12, 32 << 16 | 1);
        if size > 40 {
            set(16, 3);
            set(40, 0xff_0000);
            set(44, 0xff00);
            set(48, 0xff);
            set(52, alpha);
        }
        bytes.extend(pixel);
        bytes
    }

    fn run(mut fake: Fake) -> (Vec<u8>, Vec<String>) {
        let mut said = Vec::new();
        serve(&mut fake, &mut said, LIMIT).unwrap();
        (said, fake.steps)
    }

    fn picture(pixel: [u8; 4]) -> Vec<u8> {
        let mut said = vec![1, 2, 3, 7, 1, 0, 0, 0, 1, 0, 0, 0, 0];
        said.extend(pixel);
        said
    }

    #[test]
    fn the_dib_is_asked_for_before_a_v5_that_windows_may_have_made() {
        let opaque = Fake {
            blocks: vec![
                (format::BITMAP, Err(Error::Damaged)),
                (format::DIB, Ok(dib(40, 0, [1, 2, 3, 0]))),
                (format::V5, Ok(dib(124, 0, [9, 9, 9, 0]))),
            ],
            ..Fake::default()
        };
        let (said, steps) = run(opaque);
        assert_eq!(said, picture([1, 2, 3, 255]));
        assert_eq!(steps, ["open", "copy 8", "copy 17", "close"]);
    }

    #[test]
    fn a_v5_from_the_source_is_all_that_is_read() {
        let fake = Fake {
            blocks: vec![
                (format::V5, Ok(dib(124, 0xff00_0000, [1, 2, 3, 128]))),
                (format::BITMAP, Err(Error::Damaged)),
                (format::DIB, Err(Error::Damaged)),
            ],
            ..Fake::default()
        };
        let (said, steps) = run(fake);
        assert_eq!(said, picture([1, 2, 3, 128]));
        assert_eq!(steps, ["open", "copy 17", "close"]);
    }

    #[test]
    fn a_busy_clipboard_is_tried_again_until_the_limit() {
        let blocks = vec![(format::DIB, Ok(dib(40, 0, [1, 2, 3, 0])))];
        let (said, steps) = run(Fake {
            busy: 3,
            blocks,
            ..Fake::default()
        });
        assert_eq!(said, picture([1, 2, 3, 255]));
        assert_eq!(steps[..4], ["open"; 4]);
        let start = Instant::now();
        let (said, steps) = run(Fake {
            busy: usize::MAX,
            ..Fake::default()
        });
        assert_eq!(said, [Tag::Started as u8, Tag::Unreadable as u8]);
        assert!(start.elapsed() >= LIMIT);
        assert!(steps.iter().all(|s| s == "open") && steps.len() > 5);
    }

    #[test]
    fn failures_are_told_apart_and_always_close_the_clipboard() {
        let dib_with = |result| vec![(format::DIB, result)];
        for (blocks, tag) in [
            (vec![], Tag::NoImage),
            (dib_with(Err(Error::Damaged)), Tag::Unreadable),
            (dib_with(Err(Error::OutOfMemory)), Tag::OutOfMemory),
            (dib_with(Ok(vec![0; 40])), Tag::Unreadable),
            (
                dib_with(Ok(dib(40, 0, [0; 4])[..43].to_vec())),
                Tag::Unreadable,
            ),
            (
                vec![
                    (format::BITMAP, Err(Error::Damaged)),
                    (format::V5, Err(Error::Damaged)),
                    (format::DIB, Ok(dib(40, 0, [0; 4]))),
                ],
                Tag::Unreadable,
            ),
        ] {
            let (said, steps) = run(Fake {
                blocks,
                ..Fake::default()
            });
            assert_eq!(said.last(), Some(&(tag as u8)));
            assert_eq!(steps.last().unwrap(), "close");
        }
        let (said, steps) = run(Fake {
            unlisted: true,
            ..Fake::default()
        });
        assert_eq!(said.last(), Some(&(Tag::Unreadable as u8)));
        assert_eq!(steps, ["open", "close"]);
    }

    #[test]
    fn nothing_here_can_change_the_clipboard() {
        for file in ["reader.rs", "clipboard.rs"] {
            let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/src/source/");
            let source = std::fs::read_to_string(format!("{folder}{file}")).unwrap();
            for name in ["Empty", "Set"] {
                assert!(!source.contains(&format!("{name}Clipboard")));
            }
        }
    }
}
