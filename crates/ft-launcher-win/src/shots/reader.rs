//! The program that reads the text in pictures and makes thumbnails (`ft-screenshot.exe --read-pictures`,
//! [`ft_shots_core::wire`]): it is started for work, held, and let go when there is none.

use std::io;
use std::path::PathBuf;
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

use ft_shots_core::wire::{self, frame, receive, receive_picture, receive_pixels, FromReader, ToReader};
use ft_win_common::child;

use super::work::Order;

/// One each, so that a picture that takes long never holds up a thumbnail, or one the person copies.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Which {
    Texts,
    Thumbs,
    Copies,
}

pub enum Answer {
    /// All that has no pixels.
    Said(FromReader),
    Thumb { id: u64, width: u32, height: u32, pixels: Vec<u8> },
    Picture { id: u64, whole: Whole },
    /// It can say no more.
    Ended,
}

/// All of a picture: BGRA, straight alpha, top row first.
pub struct Whole {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

/// The running program. It ends when this is dropped.
pub trait Program: Send {
    /// Never waits.
    fn send(&self, frame: Vec<u8>) -> io::Result<()>;
    /// Nothing more is asked, so it ends by itself.
    fn finish(&mut self);
    fn has_ended(&self) -> bool;
}

/// Starts it. What it says goes to the argument until that is dropped.
pub type Launch = Box<dyn FnMut(Hear) -> io::Result<Box<dyn Program>> + Send>;

/// Takes what one program says.
pub struct Hear {
    pub which: Which,
    pub run: u64,
    pub orders: Sender<Order>,
}

impl Hear {
    pub fn say(&self, answer: Answer) -> bool {
        self.orders.send(Order::Heard(self.which, self.run, answer)).is_ok()
    }
}

impl Drop for Hear {
    fn drop(&mut self) {
        self.say(Answer::Ended);
    }
}

pub struct Line {
    which: Which,
    orders: Sender<Order>,
    /// How many were started: what an earlier one still says does not count.
    run: u64,
    program: Option<Box<dyn Program>>,
    /// It said that it is of this version.
    pub ready: bool,
    /// When the answer that is awaited comes too late.
    until: Option<Instant>,
    /// When it has had nothing to do for long enough.
    idle: Option<Instant>,
    /// Told to end, and when it is ended.
    ending: Vec<(Box<dyn Program>, Instant)>,
    /// How many failed in a row, and when the next is started.
    pub failures: u32,
    again: Option<Instant>,
}

/// PERF-1504 has 30 seconds.
const IDLE: Duration = Duration::from_secs(20);
const GRACE: Duration = Duration::from_secs(3);
/// So many failures in a row are not the pictures' fault.
pub const MANY: u32 = 6;
const LONG: Duration = Duration::from_secs(600);

impl Line {
    pub fn new(which: Which, orders: Sender<Order>) -> Line {
        Line { which, orders, run: 0, program: None, ready: false, until: None, idle: None, ending: Vec::new(), failures: 0, again: None }
    }

    pub fn is_busy(&self) -> bool {
        self.until.is_some()
    }

    /// Whether it waits before it is started again.
    pub fn is_paused(&self, now: Instant) -> bool {
        self.again.is_some_and(|at| at > now)
    }

    /// Asks this, of a new program where none runs. `false` when that failed.
    pub fn ask(&mut self, launch: &mut Launch, what: &ToReader, limit: Duration, now: Instant) -> bool {
        let sent = self.up(launch).and_then(|p| p.send(frame(what)?));
        match sent {
            Ok(()) => (self.until, self.idle) = (Some(now + limit), None),
            Err(_) => self.failed(now),
        }
        sent.is_ok()
    }

    fn up(&mut self, launch: &mut Launch) -> io::Result<&dyn Program> {
        if self.program.is_none() {
            self.run += 1;
            self.ready = false;
            let program = launch(Hear { which: self.which, run: self.run, orders: self.orders.clone() })?;
            program.send(frame(&ToReader::Start { version: wire::VERSION })?)?;
            self.program = Some(program);
        }
        self.program.as_deref().ok_or_else(|| io::ErrorKind::BrokenPipe.into())
    }

    /// Whether this is of the program that runs now.
    pub fn is_of(&self, run: u64) -> bool {
        run == self.run && self.program.is_some()
    }

    pub fn answered(&mut self, now: Instant) {
        (self.until, self.failures, self.idle) = (None, 0, Some(now + IDLE));
    }

    /// It ended, or is ended now.
    pub fn failed(&mut self, now: Instant) {
        self.stop();
        self.failures += 1;
        let pause = if self.failures < MANY { Duration::from_secs(1 << (self.failures - 1)) } else { LONG };
        self.again = Some(now + pause);
    }

    /// Ends it, whatever it does.
    pub fn stop(&mut self) {
        (self.program, self.until, self.idle) = (None, None, None);
    }

    /// Tries at once what waited because of failures.
    pub fn forgive(&mut self) {
        (self.failures, self.again) = (0, None);
    }

    /// Whether the answer comes too late.
    pub fn is_late(&self, now: Instant) -> bool {
        self.until.is_some_and(|at| at <= now)
    }

    pub fn tick(&mut self, now: Instant) {
        if self.idle.is_some_and(|at| at <= now) {
            self.idle = None;
            if let Some(mut p) = self.program.take() {
                p.finish();
                self.ending.push((p, now + GRACE));
            }
        }
        self.ending.retain(|(p, at)| *at > now && !p.has_ended());
        self.again = self.again.filter(|at| *at > now);
    }

    pub fn next(&self) -> Option<Instant> {
        [self.until, self.idle, self.again].into_iter().flatten().chain(self.ending.iter().map(|e| e.1)).min()
    }
}

/// It is beside this program.
fn program() -> io::Result<PathBuf> {
    Ok(std::env::current_exe()?.with_file_name("ft-screenshot.exe"))
}

pub fn launch() -> Launch {
    Box::new(|hear| {
        use std::os::windows::ffi::OsStrExt;
        let path = program()?;
        let quote = [u16::from(b'"')];
        let more = format!(" {}", wire::ARGUMENT);
        let line = quote.into_iter().chain(path.as_os_str().encode_wide()).chain(quote).chain(more.encode_utf16()).chain([0]).collect();
        // The job ends it with this program, even when that is ended from outside.
        let job = child::Job::new()?;
        let child::Started { process, incoming, outgoing } = child::start(&path, line, None, Some(&job), "shots-writer")?;
        let mut from = io::BufReader::new(incoming);
        let reads = std::thread::Builder::new().name("shots-reader".into());
        reads.spawn(move || while read(&mut from).is_ok_and(|a| hear.say(a)) {})?;
        Ok(Box::new(Held { process, outgoing: Some(outgoing), _job: job }) as Box<dyn Program>)
    })
}

/// The next answer, a picture with its pixels.
pub fn read(from: &mut impl io::Read) -> io::Result<Answer> {
    Ok(match receive(from)? {
        FromReader::Thumb { id, width, height } => Answer::Thumb { id, width, height, pixels: receive_pixels(from, width, height)? },
        FromReader::Picture { id, width, height } => Answer::Picture { id, whole: Whole { width, height, pixels: receive_picture(from, width, height)? } },
        said => Answer::Said(said),
    })
}

struct Held {
    process: child::Process,
    outgoing: Option<child::Writer>,
    _job: child::Job,
}

impl Program for Held {
    fn send(&self, frame: Vec<u8>) -> io::Result<()> {
        self.outgoing.as_ref().ok_or(io::ErrorKind::BrokenPipe)?.enqueue(frame)
    }

    fn finish(&mut self) {
        self.outgoing = None;
    }

    fn has_ended(&self) -> bool {
        self.process.exited()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ft_shots_core::wire::{send, send_picture, send_thumb};
    use std::sync::mpsc::channel;

    /// The other end of a real pipe, played by the test.
    #[test]
    fn what_comes_through_the_pipe_is_told_until_it_ends() {
        let (incoming, mut out) = child::pipe().unwrap();
        let (orders, rx) = channel();
        let hear = Hear { which: Which::Thumbs, run: 3, orders };
        let mut from = io::BufReader::new(incoming);
        let reads = std::thread::spawn(move || while read(&mut from).is_ok_and(|a| hear.say(a)) {});
        send(&mut out, &FromReader::Ready { version: wire::VERSION }).unwrap();
        send_thumb(&mut out, 8, (300, 200), &vec![7; 300 * 200 * 4]).unwrap();
        send_picture(&mut out, 5, (3000, 2), &vec![6; 3000 * 2 * 4]).unwrap();
        send(&mut out, &FromReader::Failed { id: 9 }).unwrap();
        // Cut in the middle: nothing more of it can be used.
        io::Write::write_all(&mut out, &[200, 0, 0, 0, b'{']).unwrap();
        drop(out);
        reads.join().unwrap();
        let mut said = rx.try_iter().map(|o| match o {
            Order::Heard(Which::Thumbs, 3, a) => a,
            _ => panic!(),
        });
        assert!(matches!(said.next(), Some(Answer::Said(FromReader::Ready { version: wire::VERSION }))));
        assert!(matches!(said.next(), Some(Answer::Thumb { id: 8, width: 300, height: 200, pixels }) if pixels == vec![7; 240_000]));
        assert!(matches!(said.next(), Some(Answer::Picture { id: 5, whole: Whole { width: 3000, height: 2, pixels } }) if pixels == vec![6; 24_000]));
        assert!(matches!(said.next(), Some(Answer::Said(FromReader::Failed { id: 9 }))));
        assert!(matches!(said.next(), Some(Answer::Ended)));
        assert!(said.next().is_none());
    }
}
