//! `ft-screenshot.exe --read-pictures`: the text in pictures, thumbnails of
//! pictures and films, and whole pictures to copy, for the search of
//! screenshots (specs/15-shots.md). It runs apart from the host, so a picture
//! that breaks a decoder costs that one picture (SAFE-1506). It has no window,
//! writes no file, uses no network and knows nothing of the clipboard. Names
//! and texts leave it through the pipe only: nothing here that holds them
//! implements Debug (SAFE-1505).
mod file;
mod film;
mod parts;
mod picture;
mod read;
mod shrink;
mod system;
#[cfg(test)]
mod tests;

use crate::ocr::engine::Stop;
use ft_shots_core::wire::{
    receive, send, send_picture, send_thumb, FromReader, Language, Source, ToReader, ARGUMENT,
    VERSION,
};
use std::{
    collections::VecDeque,
    fs::File,
    io::{self, Read, Write},
    os::windows::io::AsHandle,
    panic::{catch_unwind, AssertUnwindSafe},
    sync::{
        mpsc::{self, Receiver, RecvTimeoutError, Sender},
        Arc, Mutex,
    },
    thread,
    time::{Duration, Instant},
};
use windows::Win32::System::{
    Diagnostics::Debug::{
        SetErrorMode, SetUnhandledExceptionFilter, EXCEPTION_POINTERS, SEM_NOGPFAULTERRORBOX,
    },
    Threading::{ExitProcess, GetCurrentProcess, TerminateProcess},
};

/// REQ-1529, for one picture.
const LIMIT: Duration = Duration::from_secs(30);
/// This part of the limit a picture gives way to everything else. On a busy
/// computer it would come no further, and count as one that can't be read.
const PATIENCE: u32 = 6;
/// What was told to stop gets this long, so that its memory is free before the
/// next picture needs some.
const GRACE: Duration = Duration::from_secs(1);
/// So many requests may ignore that they were told to stop. With one more, the
/// memory they hold is only given back by the end of the process.
const STUCK: usize = 1;

/// Straight alpha, top row first.
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

/// What reads and draws. The real one is `system`.
trait Eyes: Send + Sync + 'static {
    fn languages(&self) -> Option<Vec<Language>>;
    /// Empty if there is no text in it.
    fn read(&self, source: &Source, language: &str, stops: &Stops) -> Option<String>;
    fn thumb(&self, source: &Source, width: u32, height: u32) -> Option<Image>;
    fn picture(&self, source: &Source) -> Option<Image>;
    /// From now on, other programs go first, or do not.
    fn give_way(&self, _: bool) {}
}

/// Ends all recognitions of one request.
#[derive(Default)]
pub struct Stops(Mutex<(bool, Vec<Arc<Stop>>)>);

impl Stops {
    /// For one more recognition.
    pub fn one(&self) -> Arc<Stop> {
        let mut all = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let stop = Arc::new(Stop::default());
        if all.0 {
            stop.request();
        }
        all.1.push(stop.clone());
        stop
    }

    pub fn request(&self) {
        let mut all = self.0.lock().unwrap_or_else(|e| e.into_inner());
        all.0 = true;
        all.1.drain(..).for_each(|stop| stop.request());
    }

    pub fn requested(&self) -> bool {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).0
    }
}

pub fn requested() -> bool {
    std::env::args_os().nth(1).is_some_and(|a| a == ARGUMENT)
}

/// Returns never: a request may still be stuck in a system call.
pub fn run() -> ! {
    // SAFETY: a crash ends the process at once. No window tells of it, and no
    // report with a picture in it is made.
    // https://learn.microsoft.com/en-us/windows/win32/api/errhandlingapi/nf-errhandlingapi-setunhandledexceptionfilter
    unsafe {
        SetErrorMode(SEM_NOGPFAULTERRORBOX);
        SetUnhandledExceptionFilter(Some(crashed));
    }
    // A panic fails one request, without a word.
    std::panic::set_hook(Box::new(|_| ()));
    let input = io::stdin().as_handle().try_clone_to_owned();
    let output = io::stdout().as_handle().try_clone_to_owned();
    if let (Ok(input), Ok(output)) = (input, output) {
        let eyes = Arc::new(system::Windows);
        serve(File::from(input), &mut File::from(output), eyes, LIMIT);
    }
    end(0)
}

unsafe extern "system" fn crashed(_: *const EXCEPTION_POINTERS) -> i32 {
    end(1)
}

fn end(code: u32) -> ! {
    // SAFETY: only this process. No library is asked, which could wait for a
    // thread that is stuck.
    unsafe {
        let _ = TerminateProcess(GetCurrentProcess(), code);
        ExitProcess(code)
    }
}

enum Event {
    Asked(ToReader),
    /// Nothing more comes, or something that is no message.
    End,
    Done(u64, Option<Answer>),
}

enum Answer {
    Languages(Vec<Language>),
    Text(String),
    Thumb(Image),
    Picture(Image),
}

/// Returns when the reader has to go. What still runs then is not waited for.
fn serve(
    mut input: impl Read + Send + 'static,
    output: &mut impl Write,
    eyes: Arc<impl Eyes>,
    limit: Duration,
) -> Option<()> {
    let (tx, events) = mpsc::channel();
    let asked = tx.clone();
    thread::Builder::new()
        .spawn(move || loop {
            let event = receive(&mut input).map_or(Event::End, Event::Asked);
            let last = matches!(event, Event::End);
            if asked.send(event).is_err() || last {
                return;
            }
        })
        .ok()?;
    let Ok(Event::Asked(ToReader::Start { version })) = events.recv() else {
        return None;
    };
    send(output, &FromReader::Ready { version: VERSION }).ok()?;
    if version != VERSION {
        return None;
    }
    let mut desk = Desk {
        eyes,
        limit,
        tx,
        events,
        waiting: VecDeque::new(),
        last: 0,
        stuck: 0,
    };
    loop {
        let message = desk.next()?;
        let id = match &message {
            ToReader::Start { .. } => return None,
            ToReader::Languages {} => None,
            ToReader::Read { id, .. }
            | ToReader::Thumb { id, .. }
            | ToReader::Picture { id, .. } => Some(*id),
        };
        let answer = desk.answer(message)?;
        let sent = match (answer, id) {
            (Some(Answer::Languages(list)), _) => send(output, &FromReader::Languages { list }),
            (_, None) => send(output, &FromReader::Languages { list: Vec::new() }),
            (Some(Answer::Text(text)), Some(id)) => send(output, &FromReader::Text { id, text }),
            (Some(Answer::Thumb(thumb)), Some(id)) => {
                send_thumb(output, id, (thumb.width, thumb.height), &thumb.bgra)
            }
            (Some(Answer::Picture(all)), Some(id)) => {
                send_picture(output, id, (all.width, all.height), &all.bgra)
            }
            (None, Some(id)) => send(output, &FromReader::Failed { id }),
        };
        match (sent, id) {
            (Ok(()), _) => (),
            // More than a message may hold. Nothing was sent.
            (Err(e), Some(id)) if e.kind() == io::ErrorKind::InvalidData => {
                send(output, &FromReader::Failed { id }).ok()?;
            }
            (Err(_), _) => return None,
        }
        if desk.stuck > STUCK {
            return None;
        }
    }
}

struct Desk<E> {
    eyes: Arc<E>,
    limit: Duration,
    tx: Sender<Event>,
    events: Receiver<Event>,
    /// Asked for while something else was being done.
    waiting: VecDeque<ToReader>,
    last: u64,
    stuck: usize,
}

impl<E: Eyes> Desk<E> {
    fn next(&mut self) -> Option<ToReader> {
        if let Some(message) = self.waiting.pop_front() {
            return Some(message);
        }
        loop {
            match self.events.recv().ok()? {
                Event::Asked(message) => return Some(message),
                Event::End => return None,
                Event::Done(..) => self.stuck -= 1,
            }
        }
    }

    /// `Some(None)` if it failed, None if the reader has to go.
    fn answer(&mut self, message: ToReader) -> Option<Option<Answer>> {
        self.last += 1;
        let (job, stops) = (self.last, Arc::new(Stops::default()));
        self.eyes.give_way(matches!(message, ToReader::Read { .. }));
        let (eyes, tx, asked) = (self.eyes.clone(), self.tx.clone(), stops.clone());
        let work = move || {
            let answer = catch_unwind(AssertUnwindSafe(|| look(&*eyes, message, &asked)));
            let _ = tx.send(Event::Done(job, answer.unwrap_or(None)));
        };
        if thread::Builder::new().spawn(work).is_err() {
            return Some(None);
        }
        let start = Instant::now();
        let mut patient = true;
        let mut until = start + self.limit / PATIENCE;
        loop {
            let left = until.saturating_duration_since(Instant::now());
            // Whatever is there already comes first with `recv_timeout`, even
            // if no time is left.
            let event = match left.is_zero() {
                true => Err(RecvTimeoutError::Timeout),
                false => self.events.recv_timeout(left),
            };
            match event {
                Ok(Event::Asked(message)) => self.waiting.push_back(message),
                Ok(Event::End) => return None,
                Ok(Event::Done(done, answer)) if done == job => {
                    return Some(answer.filter(|_| !stops.requested()));
                }
                Ok(Event::Done(..)) => self.stuck -= 1,
                Err(RecvTimeoutError::Timeout) if patient => {
                    patient = false;
                    self.eyes.give_way(false);
                    until = start + self.limit;
                }
                Err(RecvTimeoutError::Timeout) if !stops.requested() => {
                    stops.request();
                    until = Instant::now() + GRACE;
                }
                Err(_) => {
                    self.stuck += 1;
                    return Some(None);
                }
            }
        }
    }
}

fn look(eyes: &impl Eyes, message: ToReader, stops: &Stops) -> Option<Answer> {
    match message {
        ToReader::Start { .. } => None,
        ToReader::Languages {} => eyes.languages().map(Answer::Languages),
        ToReader::Read {
            source, language, ..
        } => eyes.read(&source, &language, stops).map(Answer::Text),
        ToReader::Thumb {
            source,
            width,
            height,
            ..
        } => eyes.thumb(&source, width, height).map(Answer::Thumb),
        ToReader::Picture { source, .. } => eyes.picture(&source).map(Answer::Picture),
    }
}
