//! A GIF from a film, on threads of its own that leave the computer to others
//! first. One reads the pictures and makes them as small as they are to be, the
//! other writes what changed. The film stays until the GIF is there.
use super::{
    encode::{self, Pictures},
    files,
    job::lock,
};
use crate::made;
use ft_shot_core::{
    record::{gif_names, Beat, Changes, Choices, FilmName, Part, Pixel, Scale, Unmade, LEAST_FREE},
    wire::{FromHelper, Taken},
};
use gif::{DisposalMethod, Encoder, EncodingError, Frame, Repeat};
use std::{
    fs::{File, OpenOptions},
    io::{self, BufWriter, Write},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering},
        mpsc::{channel, sync_channel, Receiver, Sender, SyncSender},
        Arc, Condvar, Mutex,
    },
    thread::{scope, Builder},
    time::{Duration, Instant},
};
use windows::Win32::{
    Foundation::{CloseHandle, ERROR_DISK_FULL, ERROR_FILE_TOO_LARGE, ERROR_HANDLE_DISK_FULL},
    System::{
        Com::{CoInitializeEx, COINIT_MULTITHREADED},
        Threading::{
            GetCurrentThread, GetCurrentThreadId, OpenThread, SetThreadPriority,
            THREAD_PRIORITY_BELOW_NORMAL, THREAD_PRIORITY_NORMAL, THREAD_SET_INFORMATION,
        },
    },
};

/// Pictures that wait to be written.
const AHEAD: usize = 2;
/// As for a recording: the host gives the end of the program a second.
const LEAVE: Duration = Duration::from_millis(850);

/// A film that can become a GIF.
#[derive(Clone, Debug)]
pub struct Film {
    pub file: PathBuf,
    pub length: u64,
    pub size: (u32, u32),
    pub taken: Taken,
}

pub struct Plan {
    pub film: Film,
    pub choices: Choices,
    /// Only the GIF is wanted, so the film goes once that is there.
    pub instead: bool,
    /// Hears of the GIF from the thread that makes it.
    pub tell: Box<dyn Fn(FromHelper) + Send + Sync>,
}

/// The file with its length, or why there is none.
pub type Done = Result<(PathBuf, u64), Unmade>;

#[derive(Default)]
struct Shared {
    cancelled: AtomicBool,
    percent: AtomicU32,
    bytes: AtomicU64,
    done: Mutex<Option<Done>>,
    over: Condvar,
    /// The threads that let others go first.
    patient: Mutex<Vec<u32>>,
}

/// While it is there, its thread lets others go first. That is not for the end:
/// on a computer that is busy it would take many seconds.
struct Patient<'a>(&'a Shared);

// https://learn.microsoft.com/windows/win32/api/processthreadsapi/nf-processthreadsapi-setthreadpriority
impl<'a> Patient<'a> {
    fn new(shared: &'a Shared) -> Self {
        // SAFETY: only for this thread. It is made well at any priority.
        let thread = unsafe {
            let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
            GetCurrentThreadId()
        };
        lock(&shared.patient).push(thread);
        // It was told to end before this one was known.
        if shared.go_on().is_err() {
            shared.hurry();
        }
        Self(shared)
    }
}

impl Drop for Patient<'_> {
    fn drop(&mut self) {
        let this = unsafe { GetCurrentThreadId() };
        lock(&self.0.patient).retain(|thread| *thread != this);
    }
}

impl Shared {
    fn go_on(&self) -> Result<(), Unmade> {
        match self.cancelled.load(Ordering::Acquire) {
            true => Err(Unmade::Cancelled),
            false => Ok(()),
        }
    }

    fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
        self.hurry();
    }

    fn hurry(&self) {
        for thread in lock(&self.patient).iter() {
            // SAFETY: a thread of ours, which is not over while it is in there.
            unsafe {
                if let Ok(thread) = OpenThread(THREAD_SET_INFORMATION, false, *thread) {
                    let _ = SetThreadPriority(thread, THREAD_PRIORITY_NORMAL);
                    let _ = CloseHandle(thread);
                }
            }
        }
    }

    fn leave(&self) {
        self.cancel();
        let done = lock(&self.done);
        let _ = self
            .over
            .wait_timeout_while(done, LEAVE, |done| done.is_none());
    }
}

/// The one there can be, for [`leave`].
static CURRENT: Mutex<Option<Arc<Shared>>> = Mutex::new(None);

pub struct Job(Arc<Shared>);

impl Drop for Job {
    fn drop(&mut self) {
        // Nobody would hear of it.
        self.cancel();
    }
}

impl Job {
    pub fn start(plan: Plan) -> io::Result<Self> {
        let shared = Arc::new(Shared::default());
        let mine = shared.clone();
        Builder::new().name("shot-gif".into()).spawn(move || {
            let patient = Patient::new(&mine);
            let done = run(&plan, &mine);
            drop(patient);
            if let Ok((file, _)) = &done {
                let length = plan.film.length / (ft_shot_core::record::SECOND / 1000);
                let length = u32::try_from(length).unwrap_or(u32::MAX);
                (plan.tell)(made::saved(&plan.film.taken, file, Some(length)));
            }
            *lock(&mine.done) = Some(done);
            mine.over.notify_all();
        })?;
        *lock(&CURRENT) = Some(shared.clone());
        Ok(Self(shared))
    }

    pub fn cancel(&self) {
        self.0.cancel();
    }

    /// How much of the film is in it, in percent, and its bytes so far.
    pub fn view(&self) -> (u32, u64) {
        let Shared { percent, bytes, .. } = &*self.0;
        (
            percent.load(Ordering::Relaxed),
            bytes.load(Ordering::Relaxed),
        )
    }

    pub fn done(&self) -> Option<Done> {
        lock(&self.0.done).clone()
    }

    /// [`leave`] for this one.
    #[cfg(test)]
    pub fn leave(&self) {
        self.0.leave();
    }
}

/// Before the process ends: nothing stays of a GIF that is not whole, if there is
/// time enough. If not, the next start removes it.
pub fn leave() {
    let current = lock(&CURRENT).clone();
    if let Some(shared) = current {
        shared.leave();
    }
}

fn run(plan: &Plan, shared: &Shared) -> Done {
    let film = &plan.film.file;
    if !film.is_file() {
        return Err(Unmade::Gone);
    }
    let folder = film.parent().ok_or(Unmade::Write)?;
    enough(folder)?;
    let (path, file) = create(film, folder)?;
    let made = make(plan, folder, file, shared).and_then(|()| shared.go_on());
    let given = made.and_then(|()| {
        files::give_name(&path, folder, gif_names(&files::leaf(film))).ok_or(Unmade::Write)
    });
    match given {
        Ok(gif) => {
            if plan.instead {
                files::remove(film);
            }
            Ok((gif, shared.bytes.load(Ordering::Relaxed)))
        }
        Err(why) => {
            files::remove(&path);
            Err(why)
        }
    }
}

fn enough(folder: &Path) -> Result<(), Unmade> {
    match files::free(folder) {
        Some(free) if free < LEAST_FREE => Err(Unmade::DiskLow),
        _ => Ok(()),
    }
}

/// Under a name that the next start knows as one of ours.
fn create(film: &Path, folder: &Path) -> Result<(PathBuf, File), Unmade> {
    let name = FilmName::of(&files::leaf(film));
    let name = name.unwrap_or_else(|| FilmName::new(files::local_time()));
    for leaf in name.scratch().take(files::NAMES) {
        let path = folder.join(leaf);
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(file) => return Ok((path, file)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => (),
            Err(e) => return Err(failure(&e)),
        }
    }
    Err(Unmade::Write)
}

fn failure(e: &io::Error) -> Unmade {
    let is = |code: windows::Win32::Foundation::WIN32_ERROR| {
        e.raw_os_error().is_some_and(|raw| raw as u32 == code.0)
    };
    if is(ERROR_DISK_FULL) || is(ERROR_HANDLE_DISK_FULL) {
        Unmade::DiskLow
    } else if is(ERROR_FILE_TOO_LARGE) {
        Unmade::FileFull
    } else {
        Unmade::Write
    }
}

fn unwritten(e: EncodingError) -> Unmade {
    match e {
        EncodingError::Io(e) => failure(&e),
        _ => Unmade::Write,
    }
}

/// What the one that reads hands over.
enum Read {
    /// When it begins in the GIF, in hundredths of a second, and in the film.
    Picture(u64, u64, Vec<Pixel>),
    /// When the film is over.
    End(u64),
}

fn make(plan: &Plan, folder: &Path, file: File, shared: &Shared) -> Result<(), Unmade> {
    let (to, pictures) = sync_channel(AHEAD);
    let (back, empty) = channel();
    scope(|threads| {
        // What it sends with goes with it, or the other one waits for ever.
        let read = move || {
            let _patient = Patient::new(shared);
            // SAFETY: once for this thread, which ends after the last object it made.
            let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            read(plan, &to, &empty, shared)
        };
        let reading = Builder::new()
            .spawn_scoped(threads, read)
            .map_err(|_| Unmade::Read)?;
        let written = write(plan, folder, file, pictures, &back, shared);
        // What kept it from being read is why the other one ended.
        let read = reading.join().unwrap_or(Err(Unmade::Read));
        shared.go_on()?;
        read.and(written)
    })
}

fn read(
    plan: &Plan,
    to: &SyncSender<Read>,
    empty: &Receiver<Vec<Pixel>>,
    shared: &Shared,
) -> Result<(), Unmade> {
    let unread = |_: encode::Error| Unmade::Read;
    let film = Pictures::open(&plan.film.file).map_err(unread)?;
    let sides = |(width, height): (u32, u32)| (width as usize, height as usize);
    let size = film.size();
    let mut scale = Scale::new(sides(size), sides(plan.choices.size.of(size)));
    let mut beat = Beat::new(plan.choices.rate);
    let (mut whole, mut over) = (Vec::new(), 0);
    while let Some(picture) = film.next().map_err(unread)? {
        shared.go_on()?;
        over = picture.at + picture.lasts;
        let Some(begins) = beat.take(picture.at) else {
            continue;
        };
        let mut pixels = empty.try_recv().unwrap_or_default();
        if scale.changes() {
            film.pixels(&picture, &mut whole).map_err(unread)?;
            scale.apply(&whole, &mut pixels);
        } else {
            film.pixels(&picture, &mut pixels).map_err(unread)?;
        }
        // The other one has ended, and says why.
        if to.send(Read::Picture(begins, picture.at, pixels)).is_err() {
            return Ok(());
        }
    }
    let _ = to.send(Read::End(over));
    Ok(())
}

fn write(
    plan: &Plan,
    folder: &Path,
    file: File,
    pictures: Receiver<Read>,
    back: &Sender<Vec<Pixel>>,
    shared: &Shared,
) -> Result<(), Unmade> {
    let size = plan.choices.size.of(plan.film.size);
    let counted = Counted {
        to: BufWriter::with_capacity(1 << 18, file),
        bytes: &shared.bytes,
    };
    let mut gif = Gif::new(counted, size)?;
    let most = files::largest(folder);
    let mut changes = Changes::new((size.0 as usize, size.1 as usize));
    let mut looked = Instant::now();
    for read in pictures {
        shared.go_on()?;
        match read {
            Read::Picture(begins, at, pixels) => {
                if let Some(part) = changes.next(&pixels) {
                    gif.add(part, begins)?;
                }
                // The other one can have ended.
                let _ = back.send(pixels);
                let percent = at * 100 / plan.film.length.max(1);
                shared
                    .percent
                    .store(percent.min(99) as u32, Ordering::Relaxed);
            }
            Read::End(over) => return gif.finish(over),
        }
        if most.is_some_and(|most| shared.bytes.load(Ordering::Relaxed) > most) {
            return Err(Unmade::FileFull);
        }
        if looked.elapsed() > Duration::from_secs(1) {
            looked = Instant::now();
            enough(folder)?;
        }
    }
    Err(Unmade::Read)
}

struct Counted<'a> {
    to: BufWriter<File>,
    bytes: &'a AtomicU64,
}

impl Write for Counted<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let n = self.to.write(bytes)?;
        self.bytes.fetch_add(n as u64, Ordering::Relaxed);
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.to.flush()
    }
}

/// The longest that one picture can be there.
const LONGEST: u64 = u16::MAX as u64;

pub(super) struct Gif<W: Write> {
    encoder: Encoder<W>,
    /// It is written once it is known for how long it is there, with when it
    /// began.
    held: Option<(Frame<'static>, u64)>,
}

impl<W: Write> Gif<W> {
    pub(super) fn new(to: W, (width, height): (u32, u32)) -> Result<Self, Unmade> {
        let side = |n| u16::try_from(n).map_err(|_| Unmade::Write);
        let mut encoder = Encoder::new(to, side(width)?, side(height)?, &[]).map_err(unwritten)?;
        encoder.set_repeat(Repeat::Infinite).map_err(unwritten)?;
        Ok(Self {
            encoder,
            held: None,
        })
    }

    pub(super) fn add(&mut self, part: Part, begins: u64) -> Result<(), Unmade> {
        // All sides were seen to fit when it began.
        let mut frame = Frame {
            left: part.left as u16,
            top: part.top as u16,
            width: part.width as u16,
            height: part.height as u16,
            palette: Some(part.colors),
            transparent: part.clear,
            buffer: part.indices.into(),
            dispose: DisposalMethod::Keep,
            ..Frame::default()
        };
        frame.make_lzw_pre_encoded();
        let first = self.held.is_none();
        self.lay(begins)?;
        self.held = Some((frame, if first { 0 } else { begins }));
        Ok(())
    }

    /// Writes the one that is held, which is there until then.
    fn lay(&mut self, until: u64) -> Result<(), Unmade> {
        let Some((mut frame, began)) = self.held.take() else {
            return Ok(());
        };
        let mut left = until.saturating_sub(began);
        loop {
            let now = left.min(LONGEST);
            frame.delay = now as u16;
            self.encoder
                .write_lzw_pre_encoded_frame(&frame)
                .map_err(unwritten)?;
            left -= now;
            if left == 0 {
                return Ok(());
            }
            // One pixel that changes nothing, for the time that is left.
            frame = Frame {
                width: 1,
                height: 1,
                palette: Some(vec![0; 6]),
                transparent: Some(0),
                buffer: vec![0].into(),
                dispose: DisposalMethod::Keep,
                ..Frame::default()
            };
            frame.make_lzw_pre_encoded();
        }
    }

    /// `over` is the end of the film.
    pub(super) fn finish(mut self, over: u64) -> Result<(), Unmade> {
        let last = self.held.as_ref().map(|(_, began)| *began);
        // A film has a picture, or it could not be read.
        let last = last.ok_or(Unmade::Read)?;
        self.lay(Beat::end(over, last))?;
        let mut to = self.encoder.into_inner().map_err(unwritten)?;
        to.flush().map_err(|e| failure(&e))
    }
}
