//! Writes a note when this program fails (04-preferences' REQ-455), and reads the notes back.
//!
//! A panic is noted by the hook, before anybody knows whether it is caught. A note says that the program ended; one
//! that is still running [`SETTLES`] later writes it again as gone on. An exception of Windows is noted by a thread
//! made for it at the start, since the failing one may hold any lock; the failing one waits for it, [`WAITS`] at most.

use std::cell::Cell;
use std::ffi::{c_void, OsString};
use std::fs::OpenOptions;
use std::io::{ErrorKind, Read, Seek, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU32, AtomicUsize, Ordering};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::{Mutex, OnceLock};
use std::thread::Thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use ft_common::crash::{Crash, Fault, Outcome, Place, Program, FRAMES};
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::HMODULE;
use windows::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, MoveFileExW, VerQueryValueW, MOVE_FILE_FLAGS, VS_FIXEDFILEINFO,
};
use windows::Win32::System::Diagnostics::Debug::{RtlCaptureStackBackTrace, SetUnhandledExceptionFilter, EXCEPTION_POINTERS, LPTOP_LEVEL_EXCEPTION_FILTER};
use windows::Win32::System::LibraryLoader::{
    GetModuleFileNameW, GetModuleHandleExW, GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
};

/// The folder of the notes, in the data folder.
pub const FOLDER: &str = "crashes";
/// After this a program that still runs has caught its failure.
const SETTLES: Duration = Duration::from_secs(2);
/// The longest a failing thread waits for its note.
const WAITS: Duration = Duration::from_secs(2);
/// The most notes one run leaves of what it went on after, and the most that wait beyond these: a failure that comes
/// again and again fills no disk, and the one the program ends with has its note all the same.
const MOST: usize = 100;
const EXTRA: usize = 10;
/// What a note's name ends with, and that of one that is being written.
const NOTE: &str = "txt";
const PART: &str = "part";
/// What a note begins with, whatever its version.
const BEGINS: &[u8] = b"ft-crash ";
/// Before the folder and the version in the command line of a program that notes for another.
const TOLD: &str = "--crash-notes";
/// More than this in a note is not read.
const READS: u64 = 64 * 1024;

struct Notes {
    folder: PathBuf,
    version: String,
    program: Program,
    windows: [u32; 4],
    /// What the names of this run's notes begin with: when it began, to the clock's last digit, and its process. It stays
    /// the same when the clock is set back, and no other run has it.
    run: String,
    /// The number in the next note's name.
    next: AtomicUsize,
    /// How many there are of the [`MOST`], and of the [`EXTRA`] now.
    kept: AtomicUsize,
    waiting: AtomicUsize,
    settle: Mutex<Sender<Waiting>>,
    faults: Thread,
}

struct Waiting {
    path: PathBuf,
    crash: Crash,
    from: Instant,
    /// There are [`MOST`] already: it is only for the case that the program ends with it.
    extra: bool,
}

impl Notes {
    fn wrote(&self, note: &Path) -> bool {
        note.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with(&self.run))
    }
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
/// The filter that was there before ours.
static BEFORE: OnceLock<LPTOP_LEVEL_EXCEPTION_FILTER> = OnceLock::new();

/// Notes this program's failures from here on, under `data_dir`. The hook and the filter that were there before still
/// run, after ours. Without the threads nothing is noted: the program works as well without.
pub fn install(data_dir: &Path, version: &str, program: Program) {
    install_in(data_dir.join(FOLDER), version, program);
}

/// What the command line of a program that comes with this one ends with, for [`install_as_told`] there; nothing while
/// this one notes nothing.
pub fn tells() -> Vec<OsString> {
    NOTES.get().map_or_else(Vec::new, |n| vec![TOLD.into(), n.folder.clone().into(), n.version.clone().into()])
}

/// The same as a command line has it after what is there: a folder's name holds no quote, and this one does not end with
/// a backslash.
pub fn tells_line() -> OsString {
    let mut line = OsString::new();
    for word in tells() {
        line.push(" \"");
        line.push(word);
        line.push("\"");
    }
    line
}

/// As the program that started this one said ([`tells`]); nothing is noted where it said nothing.
pub fn install_as_told(program: Program) {
    let mut words = std::env::args_os().skip_while(|w| w != TOLD).skip(1);
    if let (Some(folder), Some(version)) = (words.next(), words.next()) {
        install_in(folder.into(), &version.to_string_lossy(), program);
    }
}

fn install_in(folder: PathBuf, version: &str, program: Program) {
    let Ok(faults) = std::thread::Builder::new().name("crash note".into()).spawn(|| {
        while !READY.load(Ordering::Acquire) {
            std::thread::park();
        }
        note_fault();
        DONE.store(true, Ordering::Release);
    }) else {
        return;
    };
    let (settle, settles) = channel::<Waiting>();
    let settler = std::thread::Builder::new().name("crash settle".into()).spawn(move || {
        let mut extras: Vec<PathBuf> = Vec::new();
        loop {
            // With one left that could not be removed it does not wait for the next to come.
            match if extras.is_empty() { settles.recv().map_err(RecvTimeoutError::from) } else { settles.recv_timeout(SETTLES) } {
                Ok(w) => {
                    std::thread::sleep(SETTLES.saturating_sub(w.from.elapsed()));
                    if w.extra {
                        extras.push(w.path);
                    } else {
                        went_on(&w.path, w.crash);
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            // One that cannot be removed keeps its place among the [`EXTRA`] until it can.
            extras.retain(|path| {
                let stays = std::fs::remove_file(path).is_err_and(|e| e.kind() != ErrorKind::NotFound);
                if let Some(notes) = NOTES.get().filter(|_| !stays) {
                    notes.waiting.fetch_sub(1, Ordering::Relaxed);
                }
                stays
            });
        }
    });
    let notes = Notes {
        folder,
        version: version.to_string(),
        program,
        windows: windows_version(),
        run: format!("{}-{}-", since_1970().as_nanos(), std::process::id()),
        next: AtomicUsize::new(0),
        kept: AtomicUsize::new(0),
        waiting: AtomicUsize::new(0),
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
    let _ = BEFORE.set(unsafe { SetUnhandledExceptionFilter(Some(filter)) });
}

/// This program ends as it should, so whatever it noted of itself it has caught ([`SETTLES`] may not be over yet).
pub fn ends_well() {
    if let Some(notes) = NOTES.get().filter(|n| n.next.load(Ordering::Relaxed) > 0) {
        panics_went_on(notes);
    }
}

fn panics_went_on(notes: &Notes) {
    for path in found(&notes.folder, NOTE).filter(|p| notes.wrote(p)) {
        if let Some(crash) = read(&path).filter(|c| c.fault == Fault::Panic && c.outcome == Outcome::Ended) {
            went_on(&path, crash);
        }
    }
}

/// The files of this kind that are named as [`write`] names them. Any other is somebody else's and stays.
fn found(folder: &Path, kind: &'static str) -> impl Iterator<Item = PathBuf> {
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
    entries.map(|e| e.path()).filter(move |p| named(p, kind))
}

/// `<when the run began>-<process>-<number>`.
fn named(path: &Path, kind: &str) -> bool {
    let number = |n: &str| !n.is_empty() && n.len() <= 20 && n.bytes().all(|b| b.is_ascii_digit());
    let stem = path.file_stem().and_then(|n| n.to_str()).unwrap_or_default();
    path.extension().is_some_and(|x| x == kind) && stem.split('-').count() == 3 && stem.split('-').all(number)
}

/// Whether what is in it begins as a note does.
fn is_note(path: &Path) -> std::io::Result<bool> {
    let mut begins = Vec::new();
    std::fs::File::open(path)?.take(BEGINS.len() as u64).read_to_end(&mut begins)?;
    Ok(begins == BEGINS)
}

/// Another program may have the file open, for a moment.
pub fn patiently<T>(f: impl Fn() -> std::io::Result<T>) -> std::io::Result<T> {
    for _ in 0..10 {
        match f() {
            Err(e) if e.kind() != ErrorKind::NotFound => std::thread::sleep(Duration::from_millis(20)),
            done => return done,
        }
    }
    f()
}

/// Removes every note, those that wait for how it went too; false when one stays, or may.
pub fn clear(data_dir: &Path) -> bool {
    let gone = |e: &std::io::Error| e.kind() == ErrorKind::NotFound;
    let entries = match std::fs::read_dir(data_dir.join(FOLDER)) {
        Ok(entries) => entries,
        Err(e) => return gone(&e),
    };
    let mut all = true;
    for entry in entries {
        let Ok(path) = entry.map(|e| e.path()) else {
            all = false;
            continue;
        };
        if !named(&path, NOTE) && !named(&path, PART) {
            continue;
        }
        let done = patiently(|| if is_note(&path)? { std::fs::remove_file(&path) } else { Ok(()) });
        all &= done.is_ok() || done.is_err_and(|e| gone(&e));
    }
    all
}

fn read(path: &Path) -> Option<Crash> {
    let small = std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.len() <= READS);
    small.then(|| std::fs::read_to_string(path).ok()).flatten().as_deref().and_then(Crash::decode)
}

/// Removes what a program left that ended while it wrote. At the start only, when no other is at it.
pub fn tidy(data_dir: &Path) {
    for part in found(&data_dir.join(FOLDER), PART).filter(|p| is_note(p).unwrap_or(false)) {
        let _ = std::fs::remove_file(part);
    }
}

/// The notes there are and what each file is called, oldest first. They stay until [`forget`]. One of this very run that
/// says it ended waits: this program is still here, and the note will say so in a moment.
pub fn collect(data_dir: &Path) -> Vec<(String, Crash)> {
    let mut all: Vec<(String, Crash)> = found(&data_dir.join(FOLDER), NOTE)
        .filter_map(|p| {
            let crash = read(&p)?;
            let waits = crash.outcome == Outcome::Ended && NOTES.get().is_some_and(|n| n.wrote(&p));
            let name = p.file_name()?.to_str()?.to_string();
            (!waits).then_some((name, crash))
        })
        .collect();
    // Those of one second as they were written: by the run and the number in their names.
    all.sort_by_cached_key(|(name, c)| (c.at, name.split(['-', '.']).map_while(|n| n.parse().ok()).collect::<Vec<u128>>()));
    all
}

/// Removes the note of this name, which is kept elsewhere by now; false when it is still there. No other note ever has
/// its name.
pub fn forget(data_dir: &Path, name: &str) -> bool {
    let path = data_dir.join(FOLDER).join(name);
    let plain = Path::new(name).file_name().is_some_and(|n| n == name);
    if !plain || !named(&path, NOTE) {
        return true;
    }
    match is_note(&path).and_then(|is| if is { std::fs::remove_file(&path) } else { Ok(()) }) {
        Ok(()) => true,
        Err(e) => e.kind() == ErrorKind::NotFound,
    }
}

fn write(notes: &Notes, crash: &Crash) -> Option<PathBuf> {
    std::fs::create_dir_all(&notes.folder).ok()?;
    for _ in 0..EXTRA {
        let n = notes.next.fetch_add(1, Ordering::Relaxed);
        let path = notes.folder.join(format!("{}{n}.{NOTE}", notes.run));
        match put(&path, crash) {
            Ok(()) => return Some(path),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
            Err(_) => return None,
        }
    }
    None
}

/// The note is there whole or not at all: another program may be reading. A file that is there already stays as it is.
fn put(path: &Path, crash: &Crash) -> std::io::Result<()> {
    let part = path.with_extension(PART);
    let mut file = std::fs::File::create_new(&part)?;
    let done = file.write_all(crash.encode().as_bytes());
    drop(file);
    let done = done.and_then(|()| {
        let (from, to) = (HSTRING::from(part.as_os_str()), HSTRING::from(path.as_os_str()));
        // SAFETY: both names live until the call is over. Without a flag it replaces nothing.
        unsafe { MoveFileExW(&from, &to, MOVE_FILE_FLAGS(0)) }.map_err(|_| std::io::Error::last_os_error())
    });
    if done.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    done
}

/// The program still runs. A note that was taken or cleared meanwhile, by whichever program, stays away: the file is
/// opened, never made, and nobody can remove or read it while it is open here. Anything but this very note in it, as
/// through a link to another file, is not touched.
fn went_on(path: &Path, crash: Crash) {
    let before = crash.encode();
    let text = Crash { outcome: Outcome::WentOn, ..crash }.encode();
    let _ = patiently(|| {
        let mut file = OpenOptions::new().read(true).write(true).share_mode(0).open(path)?;
        let mut there = Vec::new();
        (&file).take(READS).read_to_end(&mut there)?;
        if there != before.as_bytes() {
            return Ok(());
        }
        file.rewind()?;
        file.write_all(text.as_bytes())?;
        file.set_len(text.len() as u64)
    });
}

fn since_1970() -> Duration {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default()
}

fn crash(notes: &Notes, fault: Fault, place: Place, calls: Vec<Place>) -> Crash {
    Crash {
        version: notes.version.clone(),
        program: notes.program,
        windows: notes.windows,
        at: since_1970().as_secs(),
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
    let has_room = |of: &AtomicUsize, most: usize| of.try_update(Ordering::Relaxed, Ordering::Relaxed, |n| (n < most).then_some(n + 1)).is_ok();
    let extra = !has_room(&notes.kept, MOST);
    if extra && !has_room(&notes.waiting, EXTRA) {
        return;
    }
    let mut found = [std::ptr::null_mut(); FRAMES];
    // SAFETY: the buffer is as long as the call is told.
    let n = unsafe { RtlCaptureStackBackTrace(1, &mut found, None) };
    let calls: Vec<Place> = found[..n.into()].iter().map(|a| place(*a)).collect();
    let own = module_at(note_panic as *const c_void).0;
    let place = at.map_or_else(|| calls.first().cloned().unwrap_or_else(|| Place::offset(&own, 0)), |(file, line)| Place::line(&own, file, line));
    let crash = crash(notes, Fault::Panic, place, calls);
    let written = write(notes, &crash);
    if written.is_none() {
        let of = if extra { &notes.waiting } else { &notes.kept };
        of.fetch_sub(1, Ordering::Relaxed);
    }
    if let Some(path) = written {
        if let Ok(settle) = notes.settle.lock() {
            let _ = settle.send(Waiting { path, crash, from: Instant::now(), extra });
        }
    }
}

/// Runs in the failing thread. No lock, no memory of the heap: only numbers for the other thread.
// https://learn.microsoft.com/en-us/windows/win32/api/errhandlingapi/nf-errhandlingapi-setunhandledexceptionfilter
unsafe extern "system" fn filter(info: *const EXCEPTION_POINTERS) -> i32 {
    /// EXCEPTION_CONTINUE_SEARCH: the program ends as it would have.
    const ON: i32 = 0;
    // SAFETY: Windows handed this filter out as the one before ours; it gets what ours got.
    let on = || BEFORE.get().copied().flatten().map_or(ON, |before| unsafe { before(info) });
    let Some(notes) = NOTES.get() else { return on() };
    if FAILING.swap(true, Ordering::AcqRel) {
        // Another thread failed first: its note is waited for here too, or this one would end the program before.
        noted();
        return on();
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
    noted();
    on()
}

fn noted() {
    let from = Instant::now();
    while !DONE.load(Ordering::Acquire) && from.elapsed() < WAITS {
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn note_fault() {
    let Some(notes) = NOTES.get() else { return };
    let calls = CALLS.iter().map(|c| c.load(Ordering::Relaxed)).take_while(|c| !c.is_null()).map(|c| place(c)).collect();
    let at = place(ADDRESS.load(Ordering::Relaxed));
    write(notes, &crash(notes, Fault::Exception(CODE.load(Ordering::Relaxed)), at, calls));
    // It is this that the program ends with, so it had caught what came before.
    panics_went_on(notes);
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
    (name_in(&buf, n).unwrap_or_else(|| "?".to_string()), module.0 as usize)
}

/// The file name in the first `n` of `buf`. A path that fills it was cut off, and its last part may be a folder's name.
fn name_in(buf: &[u16], n: usize) -> Option<String> {
    let path = String::from_utf16_lossy(buf.get(..n).filter(|p| p.len() < buf.len())?);
    path.rsplit('\\').next().filter(|name| !name.is_empty()).map(str::to_string)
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

#[cfg(test)]
mod tests {
    use super::*;

    fn one() -> Crash {
        Crash {
            version: "1.2.3".into(),
            program: Program::Main,
            windows: [10, 0, 1, 1],
            at: 1,
            outcome: Outcome::Ended,
            fault: Fault::Panic,
            place: Place::offset("a.dll", 1),
            calls: Vec::new(),
        }
    }

    #[test]
    fn a_note_takes_no_other_files_place() {
        let dir = std::env::temp_dir().join(format!("ft-crash-put-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (path, part) = (dir.join("1-2-0.txt"), dir.join("1-2-0.part"));
        let crash = one();
        for there in [&part, &path] {
            std::fs::write(there, "mine").unwrap();
            assert_eq!(put(&path, &crash).unwrap_err().kind(), ErrorKind::AlreadyExists);
            assert_eq!(std::fs::read_to_string(there).unwrap(), "mine");
            assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
            std::fs::remove_file(there).unwrap();
        }
        put(&path, &crash).unwrap();
        assert!(read(&path) == Some(crash) && !part.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn only_the_note_itself_is_written_again() {
        let dir = std::env::temp_dir().join(format!("ft-crash-again-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (note, other) = (dir.join("1-2-0.txt"), dir.join("other.txt"));
        let crash = one();
        std::fs::write(&note, crash.encode()).unwrap();
        went_on(&note, crash.clone());
        assert_eq!(read(&note), Some(Crash { outcome: Outcome::WentOn, ..crash.clone() }));
        std::fs::remove_file(&note).unwrap();
        went_on(&note, crash.clone());
        assert!(!note.exists());
        std::fs::write(&other, "mine").unwrap();
        std::fs::hard_link(&other, &note).unwrap();
        went_on(&note, crash);
        assert_eq!(std::fs::read_to_string(&other).unwrap(), "mine");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_path_that_was_cut_off_has_no_name() {
        let path: Vec<u16> = r"C:\secret\a.dll".encode_utf16().chain([0]).collect();
        assert_eq!(name_in(&path, path.len() - 1).as_deref(), Some("a.dll"));
        assert_eq!(name_in(&path[..8], 8), None);
        assert_eq!(name_in(&path, 0), None);
    }
}
