//! One recording, on a thread of its own: it takes the pictures when they are
//! due, writes them, and puts the file in order at the end. It needs nobody for
//! that, so that it can also end well while the program is being closed.
use super::{
    encode::{self, Error, Film, Writer},
    files,
    grab::{Look, Screen},
    hear::{known, Ear},
};
use crate::made;
use ft_shot_core::{
    notice::{Notice, SaveError},
    record::{
        nv12, pcm, sample_time, Clock, Ended, FilmName, Frame, Pace, Piece, Track, HEARD, LATE,
        LEAST_FREE, SECOND,
    },
    wire::{FromHelper, Taken},
};
use std::{
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{channel, Receiver, RecvTimeoutError, Sender, TryRecvError},
        Arc, Condvar, Mutex, MutexGuard, PoisonError,
    },
    thread::{sleep, Builder},
    time::Duration,
};
use windows::Win32::System::{
    Com::{CoInitializeEx, COINIT_MULTITHREADED},
    WindowsProgramming::QueryUnbiasedInterruptTimePrecise,
};

/// How long there may be nothing of the screen at the start.
const FIRST: u64 = 3 * SECOND;
/// For everything there is to do when the program closes. The host gives it a
/// second before it ends it.
const LEAVE: Duration = Duration::from_millis(850);
/// How long the end waits for the last of the sound, which comes a little late.
const TAIL: u64 = SECOND / 10;

/// In units of 100 nanoseconds. It stands still while the computer sleeps.
// https://learn.microsoft.com/windows/win32/api/realtimeapiset/nf-realtimeapiset-queryunbiasedinterrupttimeprecise
pub fn now() -> u64 {
    // SAFETY: it only reads the clock.
    unsafe { QueryUnbiasedInterruptTimePrecise() }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Order {
    Pause,
    Resume,
    Finish(Ended),
    /// Leave no film behind.
    Discard,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stage {
    Starting,
    Running,
    Paused,
    /// All pictures are there. The file is put in order.
    Saving,
    Saved {
        file: PathBuf,
        number: Option<files::Number>,
        ended: Ended,
    },
    /// There is no film, as the user wants it or because nothing was recorded.
    Nothing,
    Failed(Notice),
}

impl Stage {
    pub fn over(&self) -> bool {
        matches!(self, Self::Saved { .. } | Self::Nothing | Self::Failed(_))
    }
}

/// What the bar shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct View {
    pub stage: Stage,
    pub film: u64,
    pub rough: bool,
}

struct Shared {
    view: Mutex<View>,
    over: Condvar,
    orders: Mutex<Sender<Order>>,
    /// The program closes: only what cannot wait.
    leaving: AtomicBool,
}

pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Shared {
    fn order(&self, order: Order) {
        let _ = lock(&self.orders).send(order);
    }

    fn show(&self, change: impl FnOnce(&mut View)) {
        let mut view = lock(&self.view);
        change(&mut view);
        if view.stage.over() {
            self.over.notify_all();
        }
    }

    fn leave(&self) {
        self.leaving.store(true, Ordering::Release);
        self.order(Order::Finish(Ended::Finished));
        let view = lock(&self.view);
        let _ = self
            .over
            .wait_timeout_while(view, LEAVE, |view| !view.stage.over());
    }
}

pub struct Plan {
    pub folder: PathBuf,
    pub film: Film,
    /// As [`encode::probe`] found.
    pub hardware: bool,
    /// The sources of the sound. None for a film without a sound track.
    pub ears: Vec<Ear>,
    pub taken: Taken,
    /// Hears of the film from the thread of the job, for the end of the program
    /// waits for nothing else.
    pub tell: Box<dyn Fn(FromHelper) + Send>,
}

/// The one recording there can be, for [`leave`].
static CURRENT: Mutex<Option<Arc<Shared>>> = Mutex::new(None);

pub struct Job(Arc<Shared>);

impl Drop for Job {
    fn drop(&mut self) {
        // Nobody can end it any more. What there is of it stays.
        self.0.order(Order::Finish(Ended::Finished));
    }
}

impl Job {
    /// `screen` is made on the thread that uses it.
    pub fn start<S: Screen>(
        plan: Plan,
        screen: impl FnOnce() -> S + Send + 'static,
    ) -> Result<Self, Notice> {
        let (orders, waiting) = channel();
        let shared = Arc::new(Shared {
            view: Mutex::new(View {
                stage: Stage::Starting,
                film: 0,
                rough: false,
            }),
            over: Condvar::new(),
            orders: Mutex::new(orders),
            leaving: AtomicBool::new(false),
        });
        let mine = shared.clone();
        Builder::new()
            .name("shot-record".into())
            .spawn(move || {
                // SAFETY: once for this thread, which ends with the process or
                // after the last object it made.
                let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
                let stage = run(&plan, screen(), &waiting, &mine);
                if let Stage::Saved { file, .. } = &stage {
                    let length = lock(&mine.view).film / (SECOND / 1000);
                    let length = u32::try_from(length).unwrap_or(u32::MAX);
                    (plan.tell)(made::saved(&plan.taken, file, Some(length)));
                }
                mine.show(|view| view.stage = stage);
            })
            .map_err(|_| Notice::OutOfMemory)?;
        *lock(&CURRENT) = Some(shared.clone());
        Ok(Self(shared))
    }

    pub fn order(&self, order: Order) {
        self.0.order(order);
    }

    pub fn view(&self) -> View {
        lock(&self.0.view).clone()
    }

    /// [`leave`] for this one.
    #[cfg(test)]
    pub fn leave(&self) {
        self.0.leave();
    }
}

/// Before the process ends. What was recorded is a whole file after this, if
/// there is time enough. If not, it is still one that can be played.
pub fn leave() {
    // Two threads can come here at once. Both wait, for the first to return
    // ends the process.
    let current = lock(&CURRENT).clone();
    if let Some(shared) = current {
        shared.leave();
    }
}

/// Waits for the first picture. Pauses that are asked for in that time count.
fn first(
    screen: &mut impl Screen,
    orders: &Receiver<Order>,
    held: &mut Vec<Order>,
) -> Result<(), Stage> {
    let mut until = now() + FIRST;
    loop {
        match screen.look() {
            Ok(Look::New) => return Ok(()),
            Ok(Look::Away) => until = now() + FIRST,
            Ok(Look::Same) => (),
            Err(_) => return Err(Stage::Failed(Notice::RecordFailed)),
        }
        for order in orders.try_iter() {
            if matches!(order, Order::Finish(_) | Order::Discard) {
                return Err(Stage::Nothing);
            }
            held.push(order);
        }
        if now() > until {
            return Err(Stage::Failed(Notice::RecordFailed));
        }
        sleep(Duration::from_millis(5));
    }
}

fn create(plan: &Plan, name: &FilmName) -> Result<(PathBuf, Writer), Error> {
    for leaf in name.working().take(files::NAMES) {
        let path = plan.folder.join(leaf);
        match Writer::create(&path, plan.film, plan.hardware) {
            Err(Error::Exists) => continue,
            Err(e) => return Err(e),
            Ok(writer) => return Ok((path, writer)),
        }
    }
    Err(Error::Exists)
}

/// The sound track, from what the sources hear.
struct Voice<'a> {
    ears: &'a [Ear],
    track: Track,
    mixed: Vec<Frame>,
    /// It could have been too loud since it began.
    loud: bool,
    pcm: Vec<u8>,
}

/// Samples that are written at once.
const PIECE: usize = HEARD as usize / 10;

impl Voice<'_> {
    fn write(&mut self, writer: &Writer, piece: Piece, heard: bool) -> Result<(), Error> {
        self.mixed.clear();
        self.mixed.resize(piece.count, [0.; 2]);
        if heard {
            for ear in self.ears {
                ear.take(piece.heard, &mut self.mixed);
            }
        }
        // For good, so that nothing is heard of the change.
        for ear in self.ears {
            self.loud |= ear.louder();
        }
        pcm(&self.mixed, self.loud, &mut self.pcm);
        let at = sample_time(piece.film);
        let end = sample_time(piece.film + piece.count as u64);
        writer.hear(&self.pcm, at, end - at)
    }

    /// What was heard before `until`, as far as it is in the film.
    fn follow(&mut self, writer: &Writer, until: u64) -> Result<(), Error> {
        while let Some(piece) = self.track.next(until, PIECE) {
            self.write(writer, piece, true)?;
        }
        Ok(())
    }

    /// As far as all sources are now, or silence for one that is late.
    fn catch_up(&mut self, writer: &Writer) -> Result<(), Error> {
        self.follow(writer, sample_time(known(self.ears, LATE)))
    }

    /// Up to the end of the film, and no further.
    fn finish(&mut self, writer: &Writer, film: u64, patient: bool) -> Result<(), Error> {
        self.track.pause(film);
        let until = now() + TAIL;
        while patient && !self.track.over() && now() < until {
            self.follow(writer, sample_time(known(self.ears, TAIL + SECOND)))?;
            sleep(Duration::from_millis(5));
        }
        self.follow(writer, now() + SECOND)?;
        while let Some(piece) = self.track.rest(film, PIECE) {
            self.write(writer, piece, false)?;
        }
        Ok(())
    }
}

fn run(plan: &Plan, mut screen: impl Screen, orders: &Receiver<Order>, shared: &Shared) -> Stage {
    let mut held = Vec::new();
    if let Err(stage) = first(&mut screen, orders, &mut held) {
        return stage;
    }
    let name = FilmName::new(files::local_time());
    let (path, writer) = match create(plan, &name) {
        Ok(made) => made,
        Err(e) => {
            let reason = SaveError::from(e);
            return Stage::Failed(Notice::RecordFolder { reason });
        }
    };
    let size = (plan.film.width as usize, plan.film.height as usize);
    let most = files::largest(&plan.folder);
    let mut pixels = Vec::new();
    nv12(screen.picture(), size.0, size.1, &mut pixels);
    let (mut clock, mut pace) = (Clock::default(), Pace::new(plan.film.rate));
    let (mut running, mut looked) = (true, 0);
    // When each written picture begins, for the file does not always keep it.
    let mut times = Vec::new();
    // Since when the last picture is there. It is written once it is known for
    // how long, for a player adds up how long each one lasts.
    let mut since = None;
    // Nothing is written after a picture that could not be.
    let mut broken = None;
    let mut voice = Voice {
        ears: &plan.ears,
        track: Track::default(),
        mixed: Vec::new(),
        loud: plan.ears.len() > 1,
        pcm: Vec::new(),
    };
    let start = now();
    clock.run(start);
    if plan.film.sound {
        voice.track.run(start, 0);
    }
    shared.show(|view| view.stage = Stage::Running);
    held.reverse();
    let ended = loop {
        if let Err(e) = voice.catch_up(&writer) {
            broken = Some(e);
            break Some(Ended::Write);
        }
        let order = match held.pop() {
            Some(order) => Some(order),
            None if running => match orders.try_recv() {
                Ok(order) => Some(order),
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) => break Some(Ended::Finished),
            },
            None => match orders.recv_timeout(Duration::from_millis(200)) {
                Ok(order) => Some(order),
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => break Some(Ended::Finished),
            },
        };
        match order {
            Some(Order::Pause) => {
                running = false;
                clock.pause(now());
                let film = clock.film(now());
                voice.track.pause(film);
                shared.show(|view| (view.stage, view.film) = (Stage::Paused, film));
                continue;
            }
            Some(Order::Resume) => {
                if !std::mem::replace(&mut running, true) {
                    let now = now();
                    clock.run(now);
                    if plan.film.sound {
                        voice.track.run(now, clock.film(now));
                    }
                }
                shared.show(|view| view.stage = Stage::Running);
            }
            Some(Order::Finish(ended)) => break Some(ended),
            Some(Order::Discard) => break None,
            None => (),
        }
        let film = clock.film(now());
        let Some(n) = pace.due(film) else {
            sleep(Duration::from_nanos(pace.wait(film) * 100).min(Duration::from_millis(40)));
            continue;
        };
        let at = pace.time(n);
        if let Some(since) = since.replace(at) {
            match writer.write(&pixels, since, at - since) {
                Ok(()) => times.push(since),
                Err(e) => {
                    broken = Some(e);
                    break Some(Ended::Write);
                }
            }
        }
        match screen.look() {
            Ok(Look::New) => nv12(screen.picture(), size.0, size.1, &mut pixels),
            Ok(_) => (),
            Err(_) => break Some(Ended::Capture),
        }
        shared.show(|view| (view.film, view.rough) = (film, pace.rough()));
        if film / SECOND != looked {
            looked = film / SECOND;
            if files::free(&plan.folder).is_some_and(|free| free < LEAST_FREE) {
                break Some(Ended::DiskLow);
            }
            if most.is_some_and(|most| writer.size() > most) {
                break Some(Ended::FileFull);
            }
        }
    };
    let Some((ended, since)) = ended.zip(since) else {
        writer.abandon();
        files::remove(&path);
        return Stage::Nothing;
    };
    shared.show(|view| view.stage = Stage::Saving);
    let least = SECOND / u64::from(plan.film.rate.per_second());
    let lasts = clock.film(now()).saturating_sub(since).max(least);
    shared.show(|view| view.film = since + lasts);
    let last = match broken {
        Some(e) => Err(e),
        None => writer.write(&pixels, since, lasts).and_then(|()| {
            let patient = !shared.leaving.load(Ordering::Acquire);
            match plan.film.sound {
                true => voice.finish(&writer, since + lasts, patient),
                false => Ok(()),
            }
        }),
    };
    // The film is put in order without the microphone.
    for ear in &plan.ears {
        ear.want(false);
    }
    let closed = writer.finish();
    let failed = last.and(closed).err();
    if let Some(e) = failed.filter(|_| times.is_empty()) {
        files::remove(&path);
        let reason = SaveError::from(e);
        return Stage::Failed(Notice::RecordFolder { reason });
    }
    times.extend([since, since + lasts]);
    let whole = failed.is_none();
    let ended = reason(ended, failed);
    let leaving = || shared.leaving.load(Ordering::Acquire);
    let calm = matches!(ended, Ended::Finished | Ended::Displays | Ended::Capture);
    let file = (whole && calm && !leaving())
        .then(|| in_order(plan, &name, &path, &times, leaving))
        .flatten()
        .or_else(|| named(&path, &plan.folder, &name));
    // It keeps the name of an unfinished one if there is no other.
    let (file, number) = file.unwrap_or_else(|| {
        let number = files::Number::of(&path).ok();
        (path, number)
    });
    Stage::Saved {
        file,
        number,
        ended,
    }
}

/// The film under its own name, with its number. That is from before, for
/// another program can know the name.
type Named = (PathBuf, Option<files::Number>);

fn named(file: &Path, folder: &Path, name: &FilmName) -> Option<Named> {
    let number = files::Number::of(file).ok();
    files::give_name(file, folder, name.finished()).map(|file| (file, number))
}

/// What to tell. What stopped it is told, and not what came of that.
fn reason(ended: Ended, failed: Option<Error>) -> Ended {
    match (failed, ended) {
        (None, _) | (_, Ended::DiskLow | Ended::FileFull) => ended,
        (Some(Error::DiskFull), _) => Ended::DiskLow,
        (Some(_), _) => Ended::Write,
    }
}

#[cfg(test)]
#[test]
fn a_film_that_could_not_be_closed_is_not_told_as_saved() {
    for ended in [
        Ended::Finished,
        Ended::Displays,
        Ended::Capture,
        Ended::Write,
    ] {
        assert_eq!(reason(ended, None), ended);
        assert_eq!(reason(ended, Some(Error::DiskFull)), Ended::DiskLow);
        assert_eq!(reason(ended, Some(Error::Other)), Ended::Write);
    }
    assert_eq!(reason(Ended::FileFull, Some(Error::Other)), Ended::FileFull);
}

/// The film under its last name, put in order. None leaves the file as it is.
fn in_order(
    plan: &Plan,
    name: &FilmName,
    path: &Path,
    times: &[u64],
    leaving: impl Fn() -> bool,
) -> Option<Named> {
    let size = std::fs::metadata(path).ok()?.len();
    if files::free(&plan.folder)? < size + LEAST_FREE {
        return None;
    }
    for leaf in name.scratch().take(files::NAMES) {
        let copy = plan.folder.join(leaf);
        match encode::put_in_order(path, &copy, times, &leaving) {
            Err(Error::Exists) => continue,
            Err(_) => return None,
            Ok(()) => {
                let file = named(&copy, &plan.folder, name);
                // One of the two goes, never both.
                files::remove(if file.is_some() { path } else { &copy });
                return file;
            }
        }
    }
    None
}
