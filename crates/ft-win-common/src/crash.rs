//! Writes a note when this program fails (04-preferences' REQ-455), and reads the notes back.
//!
//! A panic is noted by the hook, before anybody knows whether it is caught, so its note says that the program ended. It is
//! written again as gone on once that is known: by the one who caught it ([`caught`]), at a clean end ([`ends_well`]), or
//! by a later note of the same run. One of another thread than the main one ends no program by itself, so [`SETTLES`]
//! later is enough there; the main one may still be on its way out by then. An exception of Windows is noted by a thread
//! made for it at the start, since the failing one may hold any lock; the failing one waits for it, [`WAITS`] at most.

use std::cell::{Cell, RefCell};
use std::ffi::{c_void, OsString};
use std::fs::OpenOptions;
use std::io::{ErrorKind, Read, Seek, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU32, AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Mutex, OnceLock};
use std::thread::{Thread, ThreadId};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use ft_common::crash::{Crash, Fault, Outcome, Place, Program, FRAMES};
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::{GENERIC_READ, GENERIC_WRITE, HANDLE, HMODULE};
use windows::Win32::Storage::FileSystem::{
    FileDispositionInfo, GetFileVersionInfoSizeW, GetFileVersionInfoW, MoveFileExW, SetFileInformationByHandle, VerQueryValueW, DELETE,
    FILE_DISPOSITION_INFO, MOVEFILE_REPLACE_EXISTING, MOVE_FILE_FLAGS, VS_FIXEDFILEINFO,
};
use windows::Win32::System::Diagnostics::Debug::{RtlCaptureStackBackTrace, SetUnhandledExceptionFilter, EXCEPTION_POINTERS, LPTOP_LEVEL_EXCEPTION_FILTER};
use windows::Win32::System::LibraryLoader::{
    GetModuleFileNameW, GetModuleHandleExW, GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
};

/// The folder of the notes, in the data folder.
pub const FOLDER: &str = "crashes";
/// After this a program that still runs goes on without the thread that failed, or that caught it.
const SETTLES: Duration = Duration::from_secs(2);
/// The longest a failing thread waits for its note.
const WAITS: Duration = Duration::from_secs(2);
/// The most notes one run keeps of what it went on after: a failure that comes again and again fills no disk. Beyond
/// these the last one alone has a file, numbered so, in case the program ends with it. The main thread has one for itself,
/// or another thread's could take its place while it is on its way out.
const MOST: usize = 100;
const LASTS: std::ops::Range<usize> = MOST..MOST + 2;
/// The number of the exception that ends the program.
const FAULT: usize = LASTS.end;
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
    /// How many panics there were, and how many notes were begun.
    panics: AtomicUsize,
    written: AtomicUsize,
    settle: Mutex<Sender<Waiting>>,
    /// Those that are known to have gone on and could not be written again yet.
    late: Mutex<Vec<(PathBuf, Crash)>>,
    /// The thread a panic of which ends the program, unless it is caught.
    main: ThreadId,
    faults: Thread,
}

struct Waiting {
    path: PathBuf,
    crash: Crash,
    from: Instant,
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
    /// The main thread's panics that nobody is known to have caught, the last one last, and their notes: while it is on
    /// its way out for one, another may come and be caught.
    static OPEN: RefCell<Vec<Option<(PathBuf, Crash)>>> = const { RefCell::new(Vec::new()) };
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

/// Notes this program's failures from here on, under `data_dir`. For the main thread to call. The hook and the filter that were there before still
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
        for w in settles {
            std::thread::sleep(SETTLES.saturating_sub(w.from.elapsed()));
            #[cfg(test)]
            tests::held();
            went_on(&w.path, w.crash);
        }
    });
    let notes = Notes {
        folder,
        version: version.to_string(),
        program,
        windows: windows_version(),
        run: format!("{}-{}-", since_1970().as_nanos(), std::process::id()),
        panics: AtomicUsize::new(0),
        written: AtomicUsize::new(0),
        settle: Mutex::new(settle),
        late: Mutex::default(),
        main: std::thread::current().id(),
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

/// This thread's last panic was caught and it goes on. For whoever catches one that the main thread may have.
pub fn caught() {
    if let Some((path, crash)) = OPEN.try_with(|o| o.borrow_mut().pop()).ok().flatten().flatten() {
        went_on(&path, crash);
    }
}

/// This program ends as it should, so whatever it noted of itself it has caught.
pub fn ends_well() {
    if let Some(notes) = NOTES.get().filter(|n| n.written.load(Ordering::Relaxed) > 0) {
        panics_went_on(notes);
    }
}

fn panics_went_on(notes: &Notes) {
    for path in found(&notes.folder, NOTE).filter(|p| notes.wrote(p)) {
        if let Some(crash) = read(&path).ok().flatten().filter(|c| c.fault == Fault::Panic && c.outcome == Outcome::Ended) {
            went_on(&path, crash);
        }
    }
}

/// The files of this kind that are named as [`write`] names them. Any other is somebody else's and stays.
fn found(folder: &Path, kind: &'static str) -> impl Iterator<Item = PathBuf> {
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
    entries.map(|e| e.path()).filter(move |p| named(p, kind))
}

/// `<when the run began>-<process>-<1 for the main thread>-<number>`.
fn named(path: &Path, kind: &str) -> bool {
    let number = |n: &str| !n.is_empty() && n.len() <= 20 && n.bytes().all(|b| b.is_ascii_digit());
    let stem = path.file_stem().and_then(|n| n.to_str()).unwrap_or_default();
    path.extension().is_some_and(|x| x == kind) && stem.split('-').count() == 4 && stem.split('-').all(number)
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

/// None when it is gone or no note; an error when that cannot be told now.
fn read(path: &Path) -> std::io::Result<Option<Crash>> {
    let bytes = match std::fs::metadata(path) {
        Ok(m) if m.is_file() && m.len() <= READS => std::fs::read(path),
        Ok(_) => return Ok(None),
        Err(e) => Err(e),
    };
    match bytes {
        Ok(bytes) => Ok(std::str::from_utf8(&bytes).ok().and_then(Crash::decode)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// Removes what a program left that ended while it wrote. At the start only, when no other is at it.
pub fn tidy(data_dir: &Path) {
    for part in found(&data_dir.join(FOLDER), PART).filter(|p| is_note(p).unwrap_or(false)) {
        let _ = std::fs::remove_file(part);
    }
}

/// A note as it is found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Note {
    pub name: String,
    pub crash: Crash,
    /// Which of one second is the later: when its run began, and its number there.
    pub turn: (u64, u64),
}

/// The notes there are, oldest first. They stay until [`forget`]. One that says the program ended, and has a later one of
/// the same run, is known to have gone on; not so the main thread's, for it may have been on its way out. Else one of this
/// very run waits: this program is still here. While one of a run cannot be read, its later ones wait too: they say how
/// that one went.
pub fn collect(data_dir: &Path) -> Vec<Note> {
    if let Some(mut late) = NOTES.get().and_then(|n| n.late.lock().ok()) {
        late.retain(|(path, crash)| went_on_now(path, crash).is_err());
    }
    let names: Vec<PathBuf> = found(&data_dir.join(FOLDER), NOTE).collect();
    let later = |p: &Path| names.iter().any(|other| run(other) == run(p) && turn(other).1 > turn(p).1) && !is_mains(p);
    let read: Vec<_> = names.iter().map(|p| (p, read(p))).collect();
    let waits_for_other = |p: &Path| read.iter().any(|(other, there)| there.is_err() && run(other) == run(p) && turn(other).1 < turn(p).1);
    let mut all: Vec<Note> = read
        .iter()
        .filter_map(|(p, there)| {
            let mut crash = there.as_ref().ok()?.clone()?;
            if crash.outcome == Outcome::Ended && later(p) {
                crash.outcome = Outcome::WentOn;
            }
            let waits = waits_for_other(p) || crash.outcome == Outcome::Ended && NOTES.get().is_some_and(|n| n.wrote(p));
            let name = p.file_name()?.to_str()?.to_string();
            (!waits).then_some(Note { name, crash, turn: turn(p) })
        })
        .collect();
    all.sort_by_key(|n| (n.crash.at, n.turn));
    all
}

/// What the names of all notes of one run begin with.
fn run(note: &Path) -> Option<&str> {
    let mut dashes = note.file_stem()?.to_str()?.match_indices('-');
    note.file_stem()?.to_str()?.get(..dashes.nth(1)?.0)
}

fn is_mains(note: &Path) -> bool {
    note.file_stem().and_then(|n| n.to_str()).and_then(|n| n.split('-').nth(2)) == Some("1")
}

fn turn(note: &Path) -> (u64, u64) {
    let mut numbers = note.file_stem().and_then(|n| n.to_str()).unwrap_or_default().split('-').map(|n| n.parse().unwrap_or(0));
    (numbers.next().unwrap_or(0), numbers.nth(2).unwrap_or(0))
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

/// The note with this number. Only the last ones' places are taken again.
fn write(notes: &Notes, crash: &Crash, mains: bool, number: usize) -> Option<PathBuf> {
    std::fs::create_dir_all(&notes.folder).ok()?;
    let name = |number: usize, kind: &str| notes.folder.join(format!("{}{}-{number}.{kind}", notes.run, u8::from(mains)));
    let (path, part) = (name(number, NOTE), name(notes.written.fetch_add(1, Ordering::Relaxed), PART));
    put(&part, &path, crash).is_ok().then_some(path)
}

/// The note is there whole or not at all: another program may be reading. What is there and is no note stays as it is.
fn put(part: &Path, path: &Path, crash: &Crash) -> std::io::Result<()> {
    let mut file = std::fs::File::create_new(part)?;
    let done = file.write_all(crash.encode().as_bytes());
    drop(file);
    let done = done.and_then(|()| {
        let (from, to) = (HSTRING::from(part.as_os_str()), HSTRING::from(path.as_os_str()));
        patiently(|| {
            let how = if is_last(path) && is_note(path).unwrap_or(false) { MOVEFILE_REPLACE_EXISTING } else { MOVE_FILE_FLAGS(0) };
            // SAFETY: both names live until the call is over.
            unsafe { MoveFileExW(&from, &to, how) }.map_err(|_| std::io::Error::last_os_error())
        })
    });
    if done.is_err() {
        let _ = std::fs::remove_file(part);
    }
    done
}

/// Whether it is a file for what comes after [`MOST`] others.
fn is_last(note: &Path) -> bool {
    LASTS.contains(&(turn(note).1 as usize))
}

/// The program still runs. A note that was taken or cleared meanwhile, by whichever program, stays away: the file is
/// opened, never made, and nobody can remove or read it while it is open here. Anything but this very note in it, as
/// through a link to another file, is not touched. The one beyond [`MOST`] goes, unless a later one has its place.
fn went_on(path: &Path, crash: Crash) {
    if patiently(|| went_on_now(path, &crash)).is_err() {
        // Somebody has it open for longer: the next to look for notes writes it.
        if let Some(mut late) = NOTES.get().and_then(|n| n.late.lock().ok()) {
            late.push((path.to_path_buf(), crash));
        }
    }
}

fn went_on_now(path: &Path, crash: &Crash) -> std::io::Result<()> {
    let mut file = match OpenOptions::new().access_mode(GENERIC_READ.0 | GENERIC_WRITE.0 | DELETE.0).share_mode(0).open(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
        file => file?,
    };
    let mut there = Vec::new();
    (&file).take(READS).read_to_end(&mut there)?;
    if there != crash.encode().as_bytes() {
        return Ok(());
    }
    if is_last(path) {
        let gone = FILE_DISPOSITION_INFO { DeleteFile: 1 };
        // SAFETY: the file is open for this, and the size is that of what is handed over. It goes when it is closed.
        return unsafe {
            SetFileInformationByHandle(HANDLE(file.as_raw_handle()), FileDispositionInfo, (&raw const gone).cast(), size_of::<FILE_DISPOSITION_INFO>() as u32)
        }
        .map_err(|_| std::io::Error::last_os_error());
    }
    let text = Crash { outcome: Outcome::WentOn, ..crash.clone() }.encode();
    file.rewind()?;
    file.write_all(text.as_bytes())?;
    file.set_len(text.len() as u64)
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
    let open = OPEN.try_with(|o| !o.borrow().is_empty()).unwrap_or(false);
    if again && (open || last.is_some_and(|l| l.elapsed() < SETTLES)) {
        return;
    }
    let mut found = [std::ptr::null_mut(); FRAMES];
    // SAFETY: the buffer is as long as the call is told.
    let n = unsafe { RtlCaptureStackBackTrace(1, &mut found, None) };
    let calls: Vec<Place> = found[..n.into()].iter().map(|a| place(*a)).collect();
    let own = module_at(note_panic as *const c_void).0;
    let place = at.map_or_else(|| calls.first().cloned().unwrap_or_else(|| Place::offset(&own, 0)), |(file, line)| Place::line(&own, file, line));
    let crash = crash(notes, Fault::Panic, place, calls);
    let mains = std::thread::current().id() == notes.main;
    let number = notes.panics.fetch_add(1, Ordering::Relaxed).min(MOST + usize::from(mains));
    // While it is on its way out for one that has the last place, that one keeps it.
    let path = if mains && open && number >= MOST { None } else { write(notes, &crash, mains, number) };
    if mains {
        let _ = OPEN.try_with(|o| o.borrow_mut().push(path.map(|path| (path, crash))));
    } else if let Some(path) = path {
        if let Ok(settle) = notes.settle.lock() {
            let _ = settle.send(Waiting { path, crash, from: Instant::now() });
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
    write(notes, &crash(notes, Fault::Exception(CODE.load(Ordering::Relaxed)), at, calls), false, FAULT);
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
mod tests;
