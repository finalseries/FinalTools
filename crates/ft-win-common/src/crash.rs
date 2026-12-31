//! Writes a note when this program fails (04-preferences' REQ-455), and reads the notes back.
//!
//! A panic is noted by the hook, before anybody knows whether it is caught. A note says that the program ended; one
//! that is still running [`SETTLES`] later writes it again as gone on. An exception of Windows is noted by a thread
//! made for it at the start, since the failing one may hold any lock; the failing one waits for it, [`WAITS`] at most.

use std::cell::Cell;
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU32, AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Mutex, OnceLock};
use std::thread::Thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use ft_common::crash::{Crash, Fault, Outcome, Place, Program, FRAMES};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::HMODULE;
use windows::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW, VS_FIXEDFILEINFO};
use windows::Win32::System::Diagnostics::Debug::{RtlCaptureStackBackTrace, SetUnhandledExceptionFilter, EXCEPTION_POINTERS};
use windows::Win32::System::LibraryLoader::{
    GetModuleFileNameW, GetModuleHandleExW, GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
};

/// The folder of the notes, in the data folder.
pub const FOLDER: &str = "crashes";
/// After this a program that still runs has caught its failure.
const SETTLES: Duration = Duration::from_secs(2);
/// The longest a failing thread waits for its note.
const WAITS: Duration = Duration::from_secs(2);
/// The most notes one run writes: a failure that comes again and again fills no disk.
const MOST: usize = 100;
/// More than this in a note is not read.
const READS: u64 = 64 * 1024;

struct Notes {
    folder: PathBuf,
    version: String,
    program: Program,
    windows: [u32; 4],
    written: AtomicUsize,
    settle: Mutex<Sender<(PathBuf, Crash, Instant)>>,
    faults: Thread,
}

static NOTES: OnceLock<Notes> = OnceLock::new();

thread_local! {
    /// When this thread was noted last: a panic that cannot unwind is reported to the hook a second time.
    static NOTED: Cell<Option<Instant>> = const { Cell::new(None) };
}

/// What the filter leaves for the thread that writes. Only the first failing thread writes it.
static FAILING: AtomicBool = AtomicBool::new(false);
static CODE: AtomicU32 = AtomicU32::new(0);
static ADDRESS: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
static CALLS: [AtomicPtr<c_void>; FRAMES] = [const { AtomicPtr::new(std::ptr::null_mut()) }; FRAMES];
static READY: AtomicBool = AtomicBool::new(false);
static DONE: AtomicBool = AtomicBool::new(false);

/// Notes this program's failures from here on, under `data_dir`. The hook that was there before still runs, after
/// ours. Without the threads nothing is noted: the program works as well without.
pub fn install(data_dir: &Path, version: &str, program: Program) {
    let Ok(faults) = std::thread::Builder::new().name("crash note".into()).spawn(|| {
        while !READY.load(Ordering::Acquire) {
            std::thread::park();
        }
        note_fault();
        DONE.store(true, Ordering::Release);
    }) else {
        return;
    };
    let (settle, settles) = channel::<(PathBuf, Crash, Instant)>();
    let settler = std::thread::Builder::new().name("crash settle".into()).spawn(move || {
        for (path, crash, at) in settles {
            std::thread::sleep(SETTLES.saturating_sub(at.elapsed()));
            went_on(&path, crash);
        }
    });
    let notes = Notes {
        folder: data_dir.join(FOLDER),
        version: version.to_string(),
        program,
        windows: windows_version(),
        written: AtomicUsize::new(0),
        settle: Mutex::new(settle),
        faults: faults.thread().clone(),
    };
    if settler.is_err() || NOTES.set(notes).is_err() {
        return;
    }
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        // What it said is not looked at: it may hold anything the person wrote.
        note_panic(info.location().map(|l| (l.file(), l.line())));
        before(info);
    }));
    // SAFETY: the filter is a plain function that lives as long as the program.
    unsafe { SetUnhandledExceptionFilter(Some(filter)) };
}

/// Takes the notes there are, oldest first, and removes them. A note that cannot be removed is not taken: it would
/// come again.
pub fn collect(data_dir: &Path) -> Vec<Crash> {
    let Ok(entries) = std::fs::read_dir(data_dir.join(FOLDER)) else { return Vec::new() };
    let mut all: Vec<Crash> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "txt"))
        .filter_map(|p| {
            let small = std::fs::metadata(&p).is_ok_and(|m| m.is_file() && m.len() <= READS);
            let text = small.then(|| std::fs::read_to_string(&p).ok()).flatten();
            std::fs::remove_file(&p).ok()?;
            Crash::decode(&text?)
        })
        .collect();
    all.sort_by_key(|c| c.at);
    all
}

fn write(notes: &Notes, crash: &Crash) -> Option<PathBuf> {
    let n = notes.written.fetch_add(1, Ordering::Relaxed);
    if n >= MOST {
        return None;
    }
    std::fs::create_dir_all(&notes.folder).ok()?;
    let path = notes.folder.join(format!("{}-{}-{n}.txt", crash.at, std::process::id()));
    std::fs::write(&path, crash.encode()).ok()?;
    Some(path)
}

/// The program still runs. A note that was taken meanwhile stays taken.
fn went_on(path: &Path, crash: Crash) {
    if path.exists() {
        let _ = std::fs::write(path, Crash { outcome: Outcome::WentOn, ..crash }.encode());
    }
}

fn crash(notes: &Notes, fault: Fault, place: Place, calls: Vec<Place>) -> Crash {
    Crash {
        version: notes.version.clone(),
        program: notes.program,
        windows: notes.windows,
        at: SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs()),
        outcome: Outcome::Ended,
        fault,
        place,
        calls,
    }
}

fn note_panic(at: Option<(&str, u32)>) {
    let Some(notes) = NOTES.get() else { return };
    let Ok(last) = NOTED.try_with(|n| n.replace(Some(Instant::now()))) else { return };
    // The second report comes from the core library's own file, not from where the program failed.
    let again = at.is_some_and(|(file, _)| file.ends_with("panicking.rs"));
    if again && last.is_some_and(|l| l.elapsed() < SETTLES) {
        return;
    }
    let mut found = [std::ptr::null_mut(); FRAMES];
    // SAFETY: the buffer is as long as the call is told.
    let n = unsafe { RtlCaptureStackBackTrace(1, &mut found, None) };
    let calls: Vec<Place> = found[..n.into()].iter().map(|a| place(*a)).collect();
    let own = module_at(note_panic as *const c_void).0;
    let place = at.map_or_else(|| calls.first().cloned().unwrap_or_else(|| Place::offset(&own, 0)), |(file, line)| Place::line(&own, file, line));
    let crash = crash(notes, Fault::Panic, place, calls);
    if let Some(path) = write(notes, &crash) {
        if let Ok(settle) = notes.settle.lock() {
            let _ = settle.send((path, crash, Instant::now()));
        }
    }
}

/// Runs in the failing thread. No lock, no memory of the heap: only numbers for the other thread.
// https://learn.microsoft.com/en-us/windows/win32/api/errhandlingapi/nf-errhandlingapi-setunhandledexceptionfilter
unsafe extern "system" fn filter(info: *const EXCEPTION_POINTERS) -> i32 {
    /// EXCEPTION_CONTINUE_SEARCH: the program ends as it would have.
    const ON: i32 = 0;
    let Some(notes) = NOTES.get() else { return ON };
    if FAILING.swap(true, Ordering::AcqRel) {
        return ON;
    }
    // SAFETY: Windows hands the filter its own record, valid while the filter runs.
    if let Some(record) = unsafe { info.as_ref().and_then(|i| i.ExceptionRecord.as_ref()) } {
        CODE.store(record.ExceptionCode.0 as u32, Ordering::Relaxed);
        ADDRESS.store(record.ExceptionAddress, Ordering::Relaxed);
    }
    let mut found = [std::ptr::null_mut(); FRAMES];
    // SAFETY: the buffer is as long as the call is told.
    let n = unsafe { RtlCaptureStackBackTrace(0, &mut found, None) };
    for (to, from) in CALLS.iter().zip(&found[..n.into()]) {
        to.store(*from, Ordering::Relaxed);
    }
    READY.store(true, Ordering::Release);
    notes.faults.unpark();
    let from = Instant::now();
    while !DONE.load(Ordering::Acquire) && from.elapsed() < WAITS {
        std::thread::sleep(Duration::from_millis(5));
    }
    ON
}

fn note_fault() {
    let Some(notes) = NOTES.get() else { return };
    let calls = CALLS.iter().map(|c| c.load(Ordering::Relaxed)).take_while(|c| !c.is_null()).map(|c| place(c)).collect();
    let at = place(ADDRESS.load(Ordering::Relaxed));
    write(notes, &crash(notes, Fault::Exception(CODE.load(Ordering::Relaxed)), at, calls));
}

fn place(address: *const c_void) -> Place {
    let (module, base) = module_at(address);
    Place::offset(&module, (address as usize).wrapping_sub(base) as u64)
}

/// The file name of the module that holds `address`, and where it starts. An address in none is only a number that
/// says nothing, so it counts from itself.
fn module_at(address: *const c_void) -> (String, usize) {
    let none = || ("?".to_string(), address as usize);
    let mut module = HMODULE::default();
    let how = GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT;
    // SAFETY: with FROM_ADDRESS the name is an address that is only looked up; the handle is not kept.
    if address.is_null() || unsafe { GetModuleHandleExW(how, PCWSTR(address.cast()), &mut module) }.is_err() {
        return none();
    }
    let mut buf = [0u16; 1024];
    // SAFETY: the buffer is as long as the call is told.
    let n = unsafe { GetModuleFileNameW(Some(module), &mut buf) } as usize;
    let path = String::from_utf16_lossy(&buf[..n]);
    match path.rsplit('\\').next() {
        Some(name) if !name.is_empty() => (name.to_string(), module.0 as usize),
        _ => none(),
    }
}

/// The version of Windows as its own kernel32.dll says it; zeros when it cannot be read.
pub fn windows_version() -> [u32; 4] {
    let file = w!("kernel32.dll");
    // SAFETY: the buffer is sized by the system's own answer, and the fixed info read stays inside it.
    unsafe {
        let n = GetFileVersionInfoSizeW(file, None);
        let mut buf = vec![0u8; n as usize];
        if n == 0 || GetFileVersionInfoW(file, None, n, buf.as_mut_ptr().cast()).is_err() {
            return [0; 4];
        }
        let mut info: *mut c_void = std::ptr::null_mut();
        let mut len = 0u32;
        let found = VerQueryValueW(buf.as_ptr().cast(), w!("\\"), &mut info, &mut len).as_bool();
        if !found || info.is_null() || (len as usize) < size_of::<VS_FIXEDFILEINFO>() {
            return [0; 4];
        }
        let f = &*(info as *const VS_FIXEDFILEINFO);
        [f.dwProductVersionMS >> 16, f.dwProductVersionMS & 0xFFFF, f.dwProductVersionLS >> 16, f.dwProductVersionLS & 0xFFFF]
    }
}
