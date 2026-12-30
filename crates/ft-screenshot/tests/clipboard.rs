//! The real program reads a real clipboard, but never the user's, see `kit`.
#![cfg(not(feature = "shot-test-actions"))]

mod kit;

use ft_screenshot::output::{copy, Image};
use ft_shot_core::{
    notice::{Notice, PinError},
    source::format,
    wire::{self, Action, FromHelper, State, ToHelper},
};
use kit::{on_private_stations, Helper, HELPER};
use std::{
    process::{Command, Stdio},
    sync::mpsc,
    time::{Duration, Instant},
};
use windows::{
    core::{w, PCWSTR},
    Win32::{
        Foundation::{GlobalFree, HANDLE, HGLOBAL, HWND, LPARAM, LRESULT, WPARAM},
        Graphics::Gdi::CreateBitmap,
        System::{
            DataExchange::*, LibraryLoader::GetModuleHandleW, Memory::*,
            Threading::GetCurrentThreadId,
        },
        UI::WindowsAndMessaging::*,
    },
};

const TEXT: u32 = 13;
const PNG: PCWSTR = w!("PNG");

enum Block {
    Bytes(u32, Vec<u8>),
    /// 2x1, only as a handle.
    Bitmap,
    /// Rendered on request, which takes this long.
    Late(u32, Duration),
}

thread_local! {
    static LATE: std::cell::Cell<Duration> = const { std::cell::Cell::new(Duration::ZERO) };
}

unsafe extern "system" fn source_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if m == WM_RENDERFORMAT {
        std::thread::sleep(LATE.get());
        // Refused if whoever asked has closed the clipboard since.
        let _ = unsafe { put(w.0 as u32, &v5(false)) };
        return LRESULT(0);
    }
    unsafe { DefWindowProcW(h, m, w, l) }
}

unsafe fn put(format: u32, bytes: &[u8]) -> bool {
    unsafe {
        let block = GlobalAlloc(GMEM_MOVEABLE, bytes.len()).unwrap();
        let at = GlobalLock(block).cast::<u8>();
        at.copy_from_nonoverlapping(bytes.as_ptr(), bytes.len());
        let _ = GlobalUnlock(block);
        let taken = SetClipboardData(format, Some(HANDLE(block.0))).is_ok();
        if !taken {
            let _ = GlobalFree(Some(block));
        }
        taken
    }
}

/// Another program, as far as the clipboard is concerned.
struct Source {
    thread: u32,
    window: isize,
    done: Option<std::thread::JoinHandle<()>>,
}

impl Source {
    fn new(blocks: Vec<Block>) -> Self {
        let (tx, rx) = mpsc::channel();
        let done = std::thread::spawn(move || unsafe {
            let instance = GetModuleHandleW(None).unwrap();
            let class = WNDCLASSW {
                hInstance: instance.into(),
                lpszClassName: w!("ft-shot-source"),
                lpfnWndProc: Some(source_proc),
                ..Default::default()
            };
            RegisterClassW(&class);
            let window = CreateWindowExW(
                Default::default(),
                class.lpszClassName,
                None,
                WS_POPUP,
                0,
                0,
                0,
                0,
                None,
                None,
                Some(instance.into()),
                None,
            )
            .unwrap();
            OpenClipboard(Some(window)).unwrap();
            EmptyClipboard().unwrap();
            for block in blocks {
                match block {
                    Block::Bytes(format, bytes) => assert!(put(format, &bytes)),
                    Block::Bitmap => {
                        let bits = [0x00_10_20_30u32, 0x00_40_50_60];
                        let bitmap = CreateBitmap(2, 1, 1, 32, Some(bits.as_ptr().cast()));
                        SetClipboardData(format::BITMAP, Some(HANDLE(bitmap.0))).unwrap();
                    }
                    Block::Late(format, delay) => {
                        LATE.set(delay);
                        let _ = SetClipboardData(format, None);
                    }
                }
            }
            CloseClipboard().unwrap();
            tx.send((GetCurrentThreadId(), window.0 as isize)).unwrap();
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
                DispatchMessageW(&msg);
            }
        });
        let (thread, window) = rx.recv().unwrap();
        Self {
            thread,
            window,
            done: Some(done),
        }
    }
}

impl Drop for Source {
    fn drop(&mut self) {
        unsafe { PostThreadMessageW(self.thread, WM_QUIT, WPARAM(0), LPARAM(0)) }.unwrap();
        let ended = self.done.take().unwrap().join();
        if !std::thread::panicking() {
            ended.unwrap();
        }
    }
}

const PIXELS: [u8; 8] = [10, 20, 30, 128, 40, 50, 60, 0];

/// 2x1, as this program copies it. Or the same without an alpha mask.
fn v5(alpha: bool) -> Vec<u8> {
    let mut bytes = packed(2, 1, &PIXELS);
    if !alpha {
        bytes[52..56].fill(0);
    }
    bytes
}

fn packed(width: u32, height: u32, bgra: &[u8]) -> Vec<u8> {
    let image = Image {
        width,
        height,
        bgra,
    };
    let mut bytes = Vec::new();
    let _ = copy::prepare(&image).unwrap().poll(0, |dib| {
        bytes = dib.as_bytes().to_vec();
        copy::Attempt::Committed
    });
    bytes
}

fn dib() -> Vec<u8> {
    let mut bytes = v5(false);
    bytes[0..4].copy_from_slice(&40u32.to_le_bytes());
    bytes[16..20].fill(0);
    bytes.drain(40..124);
    bytes
}

/// Formats in order, owner and sequence number. Then the contents.
#[derive(PartialEq, Debug)]
struct Snapshot(Vec<u32>, isize, u32);

fn snapshot() -> Snapshot {
    unsafe {
        while OpenClipboard(None).is_err() {
            std::thread::sleep(Duration::from_millis(5));
        }
        let next = |f| Some(EnumClipboardFormats(f)).filter(|&f| f != 0);
        let formats = std::iter::successors(next(0), |&f| next(f)).collect();
        let owner = GetClipboardOwner().map_or(0, |h| h.0 as isize);
        CloseClipboard().unwrap();
        Snapshot(formats, owner, GetClipboardSequenceNumber())
    }
}

fn contents(format: u32) -> Vec<u8> {
    unsafe {
        OpenClipboard(None).unwrap();
        let block = HGLOBAL(GetClipboardData(format).unwrap().0);
        let at = GlobalLock(block).cast::<u8>();
        let bytes = std::slice::from_raw_parts(at, GlobalSize(block)).to_vec();
        let _ = GlobalUnlock(block);
        CloseClipboard().unwrap();
        bytes
    }
}

/// What the reading process ends with instead of a picture, one byte.
const NO_IMAGE: u8 = 4;
const UNREADABLE: u8 = 5;

struct Picture {
    width: u32,
    height: u32,
    reduced: bool,
    bgra: Vec<u8>,
}

/// The reading process alone, for as long as it takes. Its limits are kept by
/// the program that starts it, see `Helper`.
fn read() -> Result<Picture, u8> {
    let output = Command::new(HELPER)
        .arg("--read-clipboard")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(output.stderr.is_empty());
    let mut said = output.stdout;
    // Started, opened, and closed again with a picture in memory.
    let Some(rest) = said.strip_prefix(&[1, 2, 3, 7]) else {
        return Err(said.pop().unwrap());
    };
    let side = |at: usize| u32::from_le_bytes(rest[at..at + 4].try_into().unwrap());
    let (width, height) = (side(0), side(4));
    let bgra = rest[9..].to_vec();
    assert_eq!(bgra.len(), width as usize * height as usize * 4);
    Ok(Picture {
        width,
        height,
        reduced: rest[8] != 0,
        bgra,
    })
}

on_private_stations! {
    every_kind_of_source
    no_picture
    held_by_another_program
    a_source_that_does_not_answer
    timing
    a_given_picture
    the_whole_helper
}

trait Clipboard {
    fn pin_clipboard(&mut self);
    fn fails(&self, reason: PinError);
}

impl Clipboard for Helper {
    fn pin_clipboard(&mut self) {
        self.run(Action::PinClipboard);
        let loading = State {
            loading: true,
            ..State::default()
        };
        assert_eq!(self.next(), FromHelper::State(loading));
    }

    fn fails(&self, reason: PinError) {
        let notice = Notice::PinFailed { reason };
        assert_eq!(self.next(), FromHelper::Notice(notice));
        assert_eq!(self.next(), FromHelper::State(State::default()));
    }
}

mod on_station {
    use super::*;

    pub fn every_kind_of_source() {
        let opaque = [10, 20, 30, 255, 40, 50, 60, 255];
        let bitmap = [0x30, 0x20, 0x10, 255, 0x60, 0x50, 0x40, 255];
        let text = || Block::Bytes(TEXT, vec![65, 0, 0, 0]);
        let bytes = Block::Bytes;
        // What the source places, and what has to come out.
        for (name, blocks, expected) in [
            ("V5", vec![bytes(format::V5, v5(true))], PIXELS),
            ("V5 no mask", vec![bytes(format::V5, v5(false))], opaque),
            ("DIB", vec![bytes(format::DIB, dib())], opaque),
            ("bitmap", vec![Block::Bitmap], bitmap),
            (
                "DIB and V5",
                vec![bytes(format::DIB, dib()), bytes(format::V5, v5(true))],
                PIXELS,
            ),
            (
                "text, V5 and text",
                vec![text(), bytes(format::V5, v5(true)), bytes(1, vec![65, 0])],
                PIXELS,
            ),
            (
                "bitmap and V5",
                vec![Block::Bitmap, bytes(format::V5, v5(true))],
                PIXELS,
            ),
        ] {
            let source = Source::new(blocks);
            let before = snapshot();
            assert_eq!(before.1, source.window, "{name}");
            // Twice: the first must not have spoiled it for the second.
            for _ in 0..2 {
                let picture = read().unwrap_or_else(|said| panic!("{name}: {said}"));
                assert_eq!((picture.width, picture.height), (2, 1), "{name}");
                assert_eq!(picture.bgra, expected, "{name}");
                assert!(!picture.reduced);
            }
            assert_eq!(snapshot(), before, "{name}");
            // Other programs still get a sound DIB.
            let dib = contents(format::DIB);
            assert_eq!(dib[4..8], 2i32.to_le_bytes(), "{name}");
            assert!(ft_shot_core::source::dib::from_clipboard(
                &dib,
                ft_shot_core::source::dib::Alpha::Ignored
            )
            .is_ok());
        }
    }

    pub fn no_picture() {
        let png = unsafe { RegisterClipboardFormatW(PNG) };
        for blocks in [
            vec![],
            vec![Block::Bytes(TEXT, vec![65, 0, 0, 0])],
            vec![Block::Bytes(png, vec![1, 2, 3])],
        ] {
            let _source = Source::new(blocks);
            let before = snapshot();
            assert_eq!(read().err(), Some(NO_IMAGE));
            assert_eq!(snapshot(), before);
        }
        // There is a picture format, but nothing in it can be used.
        let _source = Source::new(vec![Block::Bytes(format::V5, v5(true)[..130].to_vec())]);
        assert_eq!(read().err(), Some(UNREADABLE));
    }

    pub fn held_by_another_program() {
        let mut helper = Helper::new(&[]);
        let _source = Source::new(vec![Block::Bytes(format::V5, v5(true))]);
        for (held, works) in [(500, true), (1_800, false)] {
            let (tx, rx) = mpsc::channel();
            let holder = std::thread::spawn(move || unsafe {
                let window = CreateWindowExW(
                    Default::default(),
                    w!("STATIC"),
                    None,
                    WS_POPUP,
                    0,
                    0,
                    0,
                    0,
                    None,
                    None,
                    None,
                    None,
                )
                .unwrap();
                OpenClipboard(Some(window)).unwrap();
                tx.send(()).unwrap();
                std::thread::sleep(Duration::from_millis(held));
                CloseClipboard().unwrap();
            });
            rx.recv().unwrap();
            let start = Instant::now();
            if works {
                assert_eq!(read().unwrap().bgra, PIXELS);
                eprintln!("held for {held} ms: read after {:?}", start.elapsed());
            } else {
                helper.pin_clipboard();
                helper.fails(PinError::ClipboardUnreadable);
                let taken = start.elapsed().as_millis();
                eprintln!("held for {held} ms: given up after {taken} ms");
                assert!((1_000..1_600).contains(&taken), "{taken}");
            }
            holder.join().unwrap();
        }
    }

    pub fn a_source_that_does_not_answer() {
        // Slow, but within three seconds.
        {
            let _source = Source::new(vec![Block::Late(format::V5, Duration::from_secs(1))]);
            assert_eq!(read().unwrap().width, 2);
            let mut helper = Helper::new(&[]);
            helper.pin_clipboard();
            helper.waits(Duration::from_millis(1_800));
            helper.end();
        }
        // Nobody is left to end the reading process, so it does that itself.
        {
            let _source = Source::new(vec![Block::Late(format::V5, Duration::from_secs(4))]);
            let start = Instant::now();
            // It got as far as opening the clipboard.
            assert_eq!(read().err(), Some(2));
            let taken = start.elapsed().as_millis();
            assert!((3_000..3_600).contains(&taken), "{taken}");
            assert!(unsafe { OpenClipboard(None) }.is_ok());
            unsafe { CloseClipboard() }.unwrap();
        }
        let mut helper = Helper::new(&[]);
        let source = Source::new(vec![Block::Late(format::V5, Duration::from_secs(4))]);
        let start = Instant::now();
        helper.pin_clipboard();
        helper.fails(PinError::ClipboardUnreadable);
        let taken = start.elapsed().as_millis();
        assert!((3_000..3_600).contains(&taken), "{taken}");
        // Everyone else can use the clipboard again, although the source still sleeps.
        let start = Instant::now();
        while unsafe { OpenClipboard(None) }.is_err() {
            assert!(start.elapsed() < Duration::from_millis(500));
            std::thread::sleep(Duration::from_millis(1));
        }
        unsafe { CloseClipboard() }.unwrap();
        let free = start.elapsed();
        eprintln!("no answer: given up after {taken} ms, clipboard free {free:?} later");
        drop(source);
    }

    pub fn timing() {
        let (width, height) = (3840, 2160);
        let bgra: Vec<u8> = (0..width * height)
            .flat_map(|i: u32| [i as u8, (i >> 8) as u8, (i >> 16) as u8, 200])
            .collect();
        let v5 = packed(width, height, &bgra);
        let mut dib = v5.clone();
        dib[0..4].copy_from_slice(&40u32.to_le_bytes());
        dib[16..20].fill(0);
        dib.drain(40..124);
        for (name, format, bytes) in [("V5", format::V5, v5), ("DIB", format::DIB, dib)] {
            let _source = Source::new(vec![Block::Bytes(format, bytes)]);
            let mut times: Vec<_> = (0..7)
                .map(|_| {
                    let start = Instant::now();
                    assert_eq!(read().unwrap().width, width);
                    start.elapsed()
                })
                .collect();
            times.sort();
            eprintln!(
                "3840x2160 {name}: median {:?}, max {:?}",
                times[3], times[6]
            );
        }
    }

    /// 15's REQ-1523: neither a dialog nor the clipboard.
    pub fn a_given_picture() {
        use ft_clip_core::{
            content::{Alpha, ImageBody},
            model::ItemId,
            store::blob::{pixel_file, BlobKind},
        };
        use ft_shots_core::wire::Source as From;
        use std::os::windows::ffi::OsStrExt;
        let _source = Source::new(vec![Block::Bytes(TEXT, vec![65, 0, 0, 0])]);
        let before = snapshot();
        let mut helper = Helper::new(&[]);
        let path = std::env::temp_dir().join(format!("ft-shot-given-{}", std::process::id()));
        let units = || path.as_os_str().encode_wide().collect();
        let pin = |helper: &mut Helper, source| {
            helper.send(ToHelper::PinPicture {
                picture: wire::Picture(source),
                trigger_window: 0,
                topmost: true,
                taken: None,
            });
            let loading = State {
                loading: true,
                ..State::default()
            };
            assert_eq!(helper.next(), FromHelper::State(loading));
        };
        pin(&mut helper, From::File { path: units() });
        helper.fails(PinError::NotFound);
        std::fs::write(&path, "just text, but long enough").unwrap();
        pin(&mut helper, From::File { path: units() });
        helper.fails(PinError::Unsupported);
        pin(&mut helper, From::Pixels { path: units() });
        helper.fails(PinError::Damaged);
        let image = ImageBody::new(1, 1, vec![1, 2, 3, 4], Alpha::Declared).unwrap();
        std::fs::write(&path, pixel_file(BlobKind::Pixels, ItemId(1), &image)).unwrap();
        pin(&mut helper, From::Pixels { path: units() });
        helper.waits(Duration::from_millis(600));
        std::fs::remove_file(&path).unwrap();
        assert_eq!(snapshot(), before);
        helper.end();
    }

    pub fn the_whole_helper() {
        let mut helper = Helper::new(&[]);
        let source = Source::new(vec![Block::Bytes(TEXT, vec![65, 0, 0, 0])]);
        for _ in 0..2 {
            helper.pin_clipboard();
            helper.fails(PinError::NoImage);
        }
        drop(source);
        let _source = Source::new(vec![Block::Bytes(format::V5, v5(true))]);
        let before = snapshot();
        helper.pin_clipboard();
        helper.waits(Duration::from_millis(600));
        assert_eq!(snapshot(), before);
        helper.end();
    }
}
