//! The program that finds files (14-files): it is started, held and asked from a thread of its own. It runs only while
//! something is to be searched, is started again when it ends, and its index goes when nothing is searched any more.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use ft_files_core::wire::{self, frame, receive, Computer, FromFiles, Settings, State, Status, ToFiles};
use ft_launcher_core::files::{FilePath, FileRow};
use ft_win_common::child;

use crate::util::log;

/// How the file search is (14's REQ-1428).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Health {
    /// Nothing is searched.
    Off,
    Starting,
    Running(Status),
    /// It is tried again from time to time.
    Stopped(Why),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// The program is not there, or Windows does not start it.
    NotStarted,
    /// It ended by itself.
    Ended,
    /// It is of another version than this one.
    Version,
    /// The folder for the index cannot be used.
    NoFolder,
}

pub enum News {
    /// With what was to be searched then.
    Health(Health, Option<Settings>),
    Found { id: u64, total: u64, files: Vec<FileRow> },
    /// Other files than those found last may be there now.
    Changed,
    /// The folder of this gone file has been looked at: it is found again only if it is there again.
    Known(FilePath),
}

enum Order {
    Choose(Option<Settings>),
    Find { id: u64, text: String, limit: u32 },
    Gone(Vec<u16>),
    Rebuild,
    /// From the program that was started as this one; nothing when it can say no more.
    Heard(u32, Option<FromFiles>),
    End,
}

/// The running program. It ends when this is dropped.
pub trait Program: Send {
    /// Never waits: `WouldBlock` when it has not read what it was sent before.
    fn send(&self, frame: Vec<u8>) -> io::Result<()>;
    /// Nothing more is sent, so it saves and ends: whether it has, within this time.
    fn finish(&mut self, within: Duration) -> bool;
    /// Ends it now.
    fn kill(&mut self);
}

/// Starts it. What it says goes to the second argument until that is dropped.
pub type Launch = Box<dyn FnMut(Hear) -> io::Result<Box<dyn Program>> + Send>;

/// Takes what one program says.
pub struct Hear(u32, Sender<Order>);

impl Hear {
    pub fn say(&self, m: FromFiles) -> bool {
        self.1.send(Order::Heard(self.0, Some(m))).is_ok()
    }
}

impl Drop for Hear {
    fn drop(&mut self) {
        let _ = self.1.send(Order::Heard(self.0, None));
    }
}

/// The file search as the rest of the program has it. Nothing here waits, until it is dropped.
pub struct Files {
    orders: Sender<Order>,
    thread: Option<JoinHandle<()>>,
}

impl Files {
    /// `folder` is the index's own.
    pub fn new(folder: PathBuf, launch: Launch, tell: impl Fn(News) + Send + 'static) -> io::Result<Files> {
        let (orders, rx) = channel();
        let suspect = given_up(&folder).exists();
        let mut keeper = Keeper {
            folder,
            launch,
            tell: Box::new(tell),
            orders: orders.clone(),
            wanted: None,
            running: None,
            runs: 0,
            failures: 0,
            ends: 0,
            suspect,
            rebuild: false,
            again: None,
            clear: None,
            asked: None,
            waiting: Vec::new(),
            gone: Vec::new(),
            looks: 0,
            choices: 0,
            health: Health::Off,
        };
        let thread = std::thread::Builder::new().name("files".into()).spawn(move || keeper.run(&rx))?;
        Ok(Files { orders, thread: Some(thread) })
    }

    fn order(&self, o: Order) {
        let _ = self.orders.send(o);
    }

    /// What is searched from now on. With nothing to search the program ends and the index goes.
    pub fn choose(&self, wanted: Option<Settings>) {
        self.order(Order::Choose(wanted));
    }

    /// Answered with [`News::Found`], unless another one comes first.
    pub fn find(&self, id: u64, text: String, limit: usize) {
        self.order(Order::Find { id, text, limit: u32::try_from(limit).unwrap_or(u32::MAX) });
    }

    /// This file turned out to be gone: [`News::Known`] comes when its folder has been looked at.
    pub fn gone(&self, path: FilePath) {
        self.order(Order::Gone(path.0));
    }

    /// 重新建立索引
    pub fn rebuild(&self) {
        self.order(Order::Rebuild);
    }

    /// The program saves and ends. Dropping this waits for it.
    pub fn end(&self) {
        self.order(Order::End);
    }
}

impl Drop for Files {
    fn drop(&mut self) {
        self.end();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

struct Running {
    program: Box<dyn Program>,
    since: Instant,
}

struct Keeper {
    folder: PathBuf,
    launch: Launch,
    tell: Box<dyn Fn(News) + Send>,
    orders: Sender<Order>,
    wanted: Option<Settings>,
    running: Option<Running>,
    /// How many were started: what an earlier one still says does not count.
    runs: u32,
    /// How many failed in a row, none of which ran for long: how long the next one waits.
    failures: u32,
    /// How many of these ended by themselves in a row.
    ends: u32,
    /// Nothing is started with the index there is: it was given up, or may be what makes the program end. The file
    /// [`given_up`] says so to the next FinalTools, as long as some of the index is left.
    suspect: bool,
    /// 重新建立索引 was chosen, and the program has not said yet that it does it.
    rebuild: bool,
    /// When it is started again.
    again: Option<Instant>,
    /// When the index is to be removed.
    clear: Option<Instant>,
    /// The last search without an answer.
    asked: Option<(u64, String, u32)>,
    /// What could not be sent yet, in this order.
    waiting: Vec<ToFiles>,
    /// Files that are gone, by the number of their [`ToFiles::Look`], until that is answered: the next program is told
    /// of them too.
    gone: Vec<(u64, Vec<u16>)>,
    /// How many of these messages there were.
    looks: u64,
    /// How many other choices the running program was told of.
    choices: u32,
    health: Health,
}

/// How long it may take to save at the end.
const END: Duration = Duration::from_secs(5);
const KILL: Duration = Duration::from_secs(2);
/// One that ran this long did not fail at its start.
const STEADY: Duration = Duration::from_secs(60);
const LONGEST: Duration = Duration::from_secs(300);
/// When a file that another program has open is tried again.
const LOCKED: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 5 });

/// Beside the folder of the index, which may be what cannot be written to.
fn given_up(folder: &Path) -> PathBuf {
    folder.with_extension("given-up")
}

/// How long to wait after so many failures in a row.
fn pause(failures: u32) -> Duration {
    Duration::from_secs(1 << failures.saturating_sub(1).min(9)).min(LONGEST)
}

impl Keeper {
    fn run(&mut self, orders: &Receiver<Order>) {
        loop {
            let resend = (!self.waiting.is_empty()).then(|| Instant::now() + Duration::from_millis(50));
            let next = [self.again, self.clear, resend].into_iter().flatten().min();
            let order = match next {
                None => orders.recv().map_err(|_| RecvTimeoutError::Disconnected),
                Some(at) => orders.recv_timeout(at.saturating_duration_since(Instant::now())),
            };
            match order {
                Ok(Order::End) | Err(RecvTimeoutError::Disconnected) => return self.end(orders),
                Ok(order) => self.take(order),
                Err(RecvTimeoutError::Timeout) => {}
            }
            let now = Instant::now();
            if self.again.is_some_and(|at| at <= now) {
                self.start();
            }
            if self.clear.is_some_and(|at| at <= now) {
                self.clear();
            }
            self.send_waiting();
        }
    }

    fn take(&mut self, order: Order) {
        match order {
            Order::Choose(None) => {
                self.wanted = None;
                self.asked = None;
                self.gone.clear();
                (self.ends, self.rebuild) = (0, false);
                self.stop();
                self.suspect = true;
                self.clear = Some(Instant::now());
                self.is(Health::Off);
            }
            Order::Choose(Some(settings)) => {
                if self.wanted.as_ref() == Some(&settings) {
                    return;
                }
                self.wanted = Some(settings.clone());
                self.is(Health::Starting);
                if self.running.is_some() {
                    self.waiting.retain(|m| !matches!(m, ToFiles::Settings { .. }));
                    // Before a search that waits: it is for what is searched now.
                    self.choices += 1;
                    self.waiting.insert(0, ToFiles::Settings { choice: self.choices, settings });
                } else {
                    self.failures = 0;
                    self.start();
                }
            }
            Order::Find { id, text, limit } => {
                if self.wanted.is_some() {
                    self.asked = Some((id, text, limit));
                    self.ask();
                }
            }
            Order::Gone(path) => {
                if self.wanted.is_some() {
                    self.looks += 1;
                    self.gone.retain(|g| g.1 != path);
                    self.gone.push((self.looks, path.clone()));
                    self.wait(ToFiles::Look { id: self.looks, path });
                }
            }
            Order::Rebuild if self.wanted.is_some() && self.running.is_none() => {
                (self.suspect, self.failures, self.ends) = (true, 0, 0);
                self.start();
            }
            Order::Rebuild if self.wanted.is_some() => {
                self.rebuild = true;
                self.wait(ToFiles::Rebuild {});
            }
            Order::Rebuild => {}
            Order::Heard(run, said) if run == self.runs && self.running.is_some() => self.heard(said),
            Order::Heard(..) | Order::End => {}
        }
    }

    fn heard(&mut self, said: Option<FromFiles>) {
        match said {
            Some(FromFiles::Ready { version: wire::VERSION }) => {
                // What shows is the answer of the one before, which can say no more about it.
                if self.asked.is_none() {
                    (self.tell)(News::Changed);
                }
            }
            Some(FromFiles::Ready { .. }) => self.failed(Why::Version),
            Some(FromFiles::Status(s)) if s.state == State::NoFolder => self.failed(Why::NoFolder),
            // The others are of the choice before, and another status follows.
            Some(FromFiles::Status(s)) if s.choice == self.choices => self.is(Health::Running(s)),
            Some(FromFiles::Status(_)) => {}
            Some(FromFiles::Found { id, total, hits }) => {
                self.asked.take_if(|a| a.0 == id);
                (self.tell)(News::Found { id, total, files: hits.into_iter().map(row).collect() });
            }
            Some(FromFiles::Changed {}) => (self.tell)(News::Changed),
            Some(FromFiles::Looked { id }) => {
                let known = self.gone.iter().position(|g| g.0 == id).map(|at| self.gone.remove(at).1);
                (self.tell)(known.map_or(News::Changed, |path| News::Known(FilePath(path))));
            }
            Some(FromFiles::Rebuilding {}) => self.rebuild = false,
            None => self.failed(Why::Ended),
        }
    }

    fn is(&mut self, health: Health) {
        if self.health != health {
            // Numbers only (14's SAFE-1404), and not each time one of them is another.
            match (&self.health, &health) {
                (Health::Running(was), Health::Running(now)) if was.state == now.state => {}
                (_, Health::Running(s)) => log(&format!("files: {:?}; {} names, {} MB of memory, {} MB on the drive", s.state, s.names, s.memory >> 20, s.disk >> 20)),
                (_, health) => log(&format!("files: {health:?}")),
            }
            self.health = health.clone();
            (self.tell)(News::Health(health, self.wanted.clone()));
        }
    }

    fn start(&mut self) {
        self.again = None;
        let Some(settings) = self.wanted.clone() else { return };
        if self.suspect {
            self.clear();
            if self.suspect {
                self.again = self.clear;
                return self.is(Health::Starting);
            }
        }
        self.runs += 1;
        self.choices = 0;
        let start = self.folder.to_str().map(|f| ToFiles::Start { version: wire::VERSION, folder: f.into(), settings });
        let program = start.ok_or(io::Error::from(io::ErrorKind::InvalidInput)).and_then(|start| {
            let program = (self.launch)(Hear(self.runs, self.orders.clone()))?;
            program.send(frame(&start)?)?;
            Ok(program)
        });
        match program {
            Ok(program) => {
                self.running = Some(Running { program, since: Instant::now() });
                self.is(Health::Starting);
                self.waiting.extend(self.gone.iter().map(|(id, path)| ToFiles::Look { id: *id, path: path.clone() }));
                self.ask();
            }
            Err(_) => self.failed(Why::NotStarted),
        }
    }

    /// Ends what runs, without saving.
    fn stop(&mut self) {
        self.again = None;
        self.waiting.clear();
        if let Some(mut r) = self.running.take() {
            r.program.kill();
        }
    }

    fn failed(&mut self, why: Why) {
        let steady = self.running.as_ref().is_some_and(|r| r.since.elapsed() >= STEADY);
        if steady {
            self.failures = 0;
        }
        self.stop();
        self.failures += 1;
        self.ends = if why == Why::Ended && !steady { self.ends + 1 } else { 0 };
        if self.ends == 3 || self.rebuild {
            self.ends = 0;
            self.suspect = true;
            self.clear();
        }
        self.again = Some(Instant::now() + pause(self.failures));
        self.is(Health::Stopped(why));
    }

    fn end(&mut self, orders: &Receiver<Order>) {
        if let Some(mut r) = self.running.take() {
            if !r.program.finish(END) {
                log("files: it did not end by itself in time");
                r.program.kill();
            }
            // What it said before it ended is still to be read.
            while self.rebuild {
                match orders.recv_timeout(KILL) {
                    Ok(Order::Heard(run, Some(FromFiles::Rebuilding {}))) if run == self.runs => self.rebuild = false,
                    Ok(Order::Heard(run, None)) if run == self.runs => break,
                    Ok(_) => {}
                    Err(_) => break,
                }
            }
            if self.rebuild {
                self.clear();
            }
        }
    }

    fn ask(&mut self) {
        if let Some((id, text, limit)) = self.asked.clone() {
            self.waiting.retain(|m| !matches!(m, ToFiles::Search { .. }));
            self.wait(ToFiles::Search { id, text, limit });
        }
    }

    /// The next program is started with the choice, and is told and asked what is still open.
    fn wait(&mut self, m: ToFiles) {
        if self.running.is_some() {
            self.waiting.push(m);
        }
    }

    fn send_waiting(&mut self) {
        let Some(r) = &self.running else { return };
        while let Some(m) = self.waiting.first() {
            let Ok(frame) = frame(m) else {
                // Longer than a message can be.
                match self.waiting.remove(0) {
                    // It must not go on with the choice before.
                    ToFiles::Settings { .. } => return self.failed(Why::NotStarted),
                    // No name is as long as that.
                    ToFiles::Search { id, .. } => {
                        self.asked.take_if(|a| a.0 == id);
                        (self.tell)(News::Found { id, total: 0, files: Vec::new() });
                    }
                    _ => {}
                }
                continue;
            };
            match r.program.send(frame) {
                Ok(()) => drop(self.waiting.remove(0)),
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => return,
                Err(_) => return self.failed(Why::Ended),
            }
        }
    }

    /// Only what the program puts there: whatever else is in the folder stays.
    fn clear(&mut self) {
        let stays = |f: &PathBuf| std::fs::remove_file(f).is_err_and(|e| e.kind() != io::ErrorKind::NotFound);
        let mark = given_up(&self.folder);
        let mut left = [wire::INDEX, wire::NEW_INDEX, wire::NAMES].map(|f| self.folder.join(f)).iter().filter(|f| stays(f)).count() > 0;
        let _ = std::fs::remove_dir(&self.folder);
        if left {
            log("files: the index could not be removed yet");
            if std::fs::write(mark, "").is_err() {
                log("files: nor could that be noted for the next start");
            }
        } else {
            // With it there the next index would not last.
            left = stays(&mark);
        }
        // A virus scanner may have it open.
        self.clear = left.then(|| Instant::now() + LOCKED);
        self.suspect &= left;
        self.rebuild &= left;
    }
}

fn row(f: wire::File) -> FileRow {
    let path = f.exact.unwrap_or_else(|| f.folder.encode_utf16().chain([u16::from(b'\\')]).chain(f.name.encode_utf16()).collect());
    FileRow { name: f.name, name_marks: f.marks, folder: f.folder, is_folder: f.is_folder, changed: f.changed, path: FilePath(path) }
}

/// 次要位置 as it is until the person changes it.
pub fn secondary() -> Vec<String> {
    // As the index program has it.
    ft_files_core::rules::secondary(&std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into()))
}

/// `ft-files.exe` in the folder of this program.
/// The program's name, beside FinalTools' own.
pub const PROGRAM: &str = "ft-files.exe";

fn program() -> io::Result<PathBuf> {
    Ok(std::env::current_exe()?.with_file_name(PROGRAM))
}

/// Whether this copy of FinalTools has it.
pub fn is_there() -> bool {
    program().is_ok_and(|p| p.is_file())
}

/// Starts `path`, with `more` after it. The job ends it with this program, even when that is ended from outside.
fn begin(path: &Path, more: &str) -> io::Result<(child::Started, child::Job)> {
    use std::os::windows::ffi::OsStrExt;
    let quote = [u16::from(b'"')];
    let line = quote.into_iter().chain(path.as_os_str().encode_wide()).chain(quote).chain(more.encode_utf16()).chain(ft_win_common::crash::tells_line().encode_wide()).chain([0]).collect();
    let job = child::Job::new()?;
    Ok((child::start(path, line, None, Some(&job), "files-writer")?, job))
}

/// How long a drive that sleeps may take to answer.
const LOOK: Duration = Duration::from_secs(30);

/// What the choices need to know of this computer. Waits for the program that says it, which is short enough for the pipe.
pub fn look() -> io::Result<Computer> {
    look_with(&program()?, LOOK)
}

/// The same, from `path` and within `time`.
pub fn look_with(path: &Path, time: Duration) -> io::Result<Computer> {
    let (child::Started { process, incoming, outgoing }, _job) = begin(path, " look")?;
    // One of another version may wait for a message instead.
    drop(outgoing);
    if !process.wait(Some(time)) {
        let _ = process.kill();
        return Err(io::ErrorKind::TimedOut.into());
    }
    receive(&mut io::BufReader::new(incoming))
}

pub fn launch() -> Launch {
    Box::new(|hear| {
        let (child::Started { process, incoming, outgoing }, job) = begin(&program()?, "")?;
        let mut from = io::BufReader::new(incoming);
        std::thread::Builder::new().name("files-reader".into()).spawn(move || while receive(&mut from).is_ok_and(|m| hear.say(m)) {})?;
        crate::app::health::files_run(process.id());
        Ok(Box::new(Held { process, outgoing: Some(outgoing), _job: job }) as Box<dyn Program>)
    })
}

struct Held {
    process: child::Process,
    outgoing: Option<child::Writer>,
    _job: child::Job,
}

impl Drop for Held {
    fn drop(&mut self) {
        crate::app::health::files_over(self.process.id());
    }
}

impl Program for Held {
    fn send(&self, frame: Vec<u8>) -> io::Result<()> {
        self.outgoing.as_ref().ok_or(io::ErrorKind::BrokenPipe)?.enqueue(frame)
    }

    fn finish(&mut self, within: Duration) -> bool {
        self.outgoing = None;
        self.process.wait(Some(within))
    }

    fn kill(&mut self) {
        self.outgoing = None;
        let _ = self.process.kill();
        // Its files are free only then.
        self.process.wait(Some(KILL));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ft_files_core::rules::Range;
    use ft_files_core::tier::Tier;
    use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
    use std::sync::{Arc, Mutex};

    /// A program the test plays: what it was sent, and what it says.
    struct Played {
        sent: Receiver<ToFiles>,
        hear: Option<Hear>,
        killed: Arc<AtomicBool>,
        finished: Arc<AtomicBool>,
    }

    struct Fake {
        sent: Sender<ToFiles>,
        full: Arc<AtomicBool>,
        deaf: Arc<AtomicBool>,
        killed: Arc<AtomicBool>,
        finished: Arc<AtomicBool>,
    }

    impl Program for Fake {
        fn send(&self, frame: Vec<u8>) -> io::Result<()> {
            if self.full.load(Relaxed) {
                return Err(io::ErrorKind::WouldBlock.into());
            }
            if self.deaf.load(Relaxed) {
                return Err(io::ErrorKind::BrokenPipe.into());
            }
            let _ = self.sent.send(receive(&mut &frame[..])?);
            Ok(())
        }
        fn finish(&mut self, _: Duration) -> bool {
            self.finished.store(true, Relaxed);
            true
        }
        fn kill(&mut self) {
            self.killed.store(true, Relaxed);
        }
    }

    struct Bench {
        files: Files,
        news: Receiver<News>,
        started: Receiver<Played>,
        full: Arc<AtomicBool>,
        /// It reads no more.
        deaf: Arc<AtomicBool>,
        /// There is no program to start.
        missing: Arc<AtomicBool>,
        folder: PathBuf,
    }

    const SOON: Duration = Duration::from_secs(30);

    fn settings(range: Range) -> Settings {
        Settings { range, tier: Tier::Packed, added: vec![], excluded: vec![], secondary: None }
    }

    fn status(state: State) -> FromFiles {
        status_of(0, state)
    }

    fn status_of(choice: u32, state: State) -> FromFiles {
        FromFiles::Status(Status { choice, state, names: 3, memory: 0, disk: 0, denied: 0, not_followed: vec![], full: false })
    }

    impl Bench {
        fn new(name: &str) -> Bench {
            let folder = std::env::temp_dir().join(format!("ft-files-host-{}-{name}", std::process::id()));
            std::fs::create_dir_all(&folder).unwrap();
            for f in [wire::INDEX, wire::NAMES] {
                std::fs::write(folder.join(f), "x").unwrap();
            }
            Bench::on(folder)
        }
        /// Another one with the same folder.
        fn again(&self) -> Bench {
            Bench::on(self.folder.clone())
        }
        fn on(folder: PathBuf) -> Bench {
            let (told, news) = channel();
            let (starts, started) = channel();
            let (full, deaf, missing) = <(Arc<AtomicBool>, Arc<AtomicBool>, Arc<AtomicBool>)>::default();
            let (blocked, no_more, none) = (full.clone(), deaf.clone(), missing.clone());
            let starts = Mutex::new(starts);
            let launch: Launch = Box::new(move |hear| {
                if none.load(Relaxed) {
                    return Err(io::ErrorKind::NotFound.into());
                }
                let (sent, rx) = channel();
                let (killed, finished) = <(Arc<AtomicBool>, Arc<AtomicBool>)>::default();
                starts.lock().unwrap().send(Played { sent: rx, hear: Some(hear), killed: killed.clone(), finished: finished.clone() }).unwrap();
                Ok(Box::new(Fake { sent, full: blocked.clone(), deaf: no_more.clone(), killed, finished }))
            });
            let files = Files::new(folder.clone(), launch, move |n| drop(told.send(n))).unwrap();
            Bench { files, news, started, full, deaf, missing, folder }
        }
        fn started(&self) -> Played {
            self.started.recv_timeout(SOON).expect("a program")
        }
        fn health(&self, want: &Health) {
            loop {
                if let News::Health(h, _) = self.news.recv_timeout(SOON).unwrap_or_else(|_| panic!("never {want:?}")) {
                    if h == *want {
                        return;
                    }
                }
            }
        }
        /// Waits until nothing it was told before is still to be done.
        fn index_goes(&self) {
            let end = Instant::now() + SOON;
            while self.folder.exists() {
                assert!(Instant::now() < end);
                std::thread::sleep(Duration::from_millis(5));
            }
        }
    }

    impl Drop for Bench {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.folder);
            let _ = std::fs::remove_file(given_up(&self.folder));
        }
    }

    impl Played {
        fn gets(&self) -> ToFiles {
            self.sent.recv_timeout(SOON).expect("a message")
        }
        fn is_started_with(&self, s: &Settings) {
            assert!(matches!(self.gets(), ToFiles::Start { version: wire::VERSION, settings, .. } if settings == *s));
        }
        fn is_asked(&self, want: u64) {
            assert!(matches!(self.gets(), ToFiles::Search { id, .. } if id == want));
        }
        fn says(&self, m: FromFiles) {
            assert!(self.hear.as_ref().unwrap().say(m));
        }
        fn ends(&mut self) {
            self.hear = None;
        }
    }

    #[test]
    fn nothing_runs_and_no_index_stays_without_a_choice() {
        let b = Bench::new("off");
        b.files.choose(None);
        b.index_goes();
        b.files.find(1, "report".into(), 9);
        b.files.rebuild();
        b.files.choose(Some(settings(Range::All)));
        let p = b.started();
        p.is_started_with(&settings(Range::All));
        p.says(FromFiles::Ready { version: wire::VERSION });
        b.files.gone(FilePath(vec![0x43]));
        assert!(matches!(p.gets(), ToFiles::Look { path, .. } if path == [0x43]), "and not what was asked while it was off");
        assert!(b.started.try_recv().is_err());
        assert!(!p.killed.load(Relaxed));
        // Off again: no saving, and the index goes, but not what somebody else put there.
        std::fs::create_dir_all(&b.folder).unwrap();
        std::fs::write(b.folder.join(wire::NAMES), "x").unwrap();
        std::fs::write(b.folder.join("mine.txt"), "x").unwrap();
        b.files.choose(None);
        b.health(&Health::Off);
        assert!(p.killed.load(Relaxed) && !p.finished.load(Relaxed));
        let end = Instant::now() + SOON;
        while b.folder.join(wire::NAMES).exists() {
            assert!(Instant::now() < end);
        }
        assert!(b.folder.join("mine.txt").exists());
    }

    #[test]
    fn answers_and_changes_are_passed_on() {
        let b = Bench::new("answers");
        b.files.choose(Some(settings(Range::Usual)));
        let p = b.started();
        p.is_started_with(&settings(Range::Usual));
        b.files.find(4, "报告".into(), 9);
        p.is_asked(4);
        let file = |name: &str, exact: Option<Vec<u16>>| wire::File { name: name.into(), folder: r"C:\工作".into(), is_folder: false, marks: vec![0], changed: exact.is_none().then_some(9), exact };
        p.says(FromFiles::Found { id: 4, total: 7, hits: vec![file("报告.txt", None), file("?", Some(vec![0x43, 0xD800]))] });
        p.says(FromFiles::Changed {});
        b.health(&Health::Starting);
        let News::Found { id: 4, total: 7, files } = b.news.recv_timeout(SOON).unwrap() else { panic!() };
        assert_eq!((files[0].path.text().as_str(), &files[0].name_marks[..]), (r"C:\工作\报告.txt", &[0][..]));
        assert_eq!(files[1].path.0, [0x43, 0xD800]);
        assert_eq!([files[0].changed, files[1].changed], [Some(9), None]);
        assert!(matches!(b.news.recv_timeout(SOON), Ok(News::Changed)));
        p.says(status(State::Current));
        // Another choice, and the same one again.
        b.files.choose(Some(settings(Range::All)));
        b.files.choose(Some(settings(Range::All)));
        b.files.find(5, "x".into(), 9);
        assert!(matches!(p.gets(), ToFiles::Settings { choice: 1, settings } if settings.range == Range::All));
        p.is_asked(5);
        // The numbers of the choice before are not taken for those of this one.
        p.says(status(State::CatchingUp));
        p.says(status_of(1, State::Current));
        let mut healths = Vec::new();
        while healths.len() < 3 {
            if let News::Health(h, of) = b.news.recv_timeout(SOON).unwrap() {
                healths.push((h, of.unwrap().range));
            }
        }
        let running = |m| if let FromFiles::Status(s) = m { Health::Running(s) } else { unreachable!() };
        let (before, now) = (running(status(State::Current)), running(status_of(1, State::Current)));
        assert_eq!(healths, [(before, Range::Usual), (Health::Starting, Range::All), (now, Range::All)]);
        assert!(b.started.try_recv().is_err(), "the same program");
        let finished = p.finished.clone();
        drop(b);
        assert!(finished.load(Relaxed), "it saves at the end");
    }

    #[test]
    fn one_that_ends_is_started_again_and_asked_again() {
        let b = Bench::new("again");
        b.files.choose(Some(settings(Range::All)));
        let mut p = b.started();
        p.is_started_with(&settings(Range::All));
        b.files.find(1, "a".into(), 9);
        b.files.find(2, "ab".into(), 9);
        p.is_asked(1);
        p.is_asked(2);
        p.says(status(State::Current));
        p.ends();
        b.health(&Health::Stopped(Why::Ended));
        let mut q = b.started();
        q.is_started_with(&settings(Range::All));
        q.is_asked(2);
        assert!(b.folder.join(wire::INDEX).exists());
        // Three times in a row: perhaps it is the index.
        q.ends();
        b.started().ends();
        b.index_goes();
        let r = b.started();
        r.is_started_with(&settings(Range::All));
        r.is_asked(2);
        r.says(FromFiles::Found { id: 2, total: 0, hits: vec![] });
        r.says(FromFiles::Ready { version: wire::VERSION + 1 });
        b.health(&Health::Stopped(Why::Version));
        assert!(r.killed.load(Relaxed));
    }

    /// What shows is not the answer of the one that runs now, and a gone file is not forgotten.
    #[test]
    fn the_next_one_knows_what_was_open() {
        let b = Bench::new("open");
        b.files.choose(Some(settings(Range::All)));
        let mut p = b.started();
        b.files.find(1, "a".into(), 9);
        p.says(FromFiles::Found { id: 1, total: 0, hits: vec![] });
        p.ends();
        b.health(&Health::Stopped(Why::Ended));
        b.files.gone(FilePath(vec![0x44]));
        let mut q = b.started();
        q.is_started_with(&settings(Range::All));
        let ToFiles::Look { id, path } = q.gets() else { panic!() };
        assert_eq!(path, [0x44]);
        b.health(&Health::Starting);
        q.says(FromFiles::Ready { version: wire::VERSION });
        assert!(matches!(b.news.recv_timeout(SOON), Ok(News::Changed)));
        // Something else changed: the file is still open.
        q.says(FromFiles::Changed {});
        assert!(matches!(b.news.recv_timeout(SOON), Ok(News::Changed)));
        q.ends();
        let r = b.started();
        r.is_started_with(&settings(Range::All));
        assert!(matches!(r.gets(), ToFiles::Look { id: again, .. } if again == id));
        r.says(FromFiles::Looked { id });
        while !matches!(b.news.recv_timeout(SOON).unwrap(), News::Known(p) if p.0 == [0x44]) {}
    }

    #[test]
    fn only_one_that_ends_soon_makes_the_index_suspect() {
        let b = Bench::new("suspect");
        b.missing.store(true, Relaxed);
        b.files.choose(Some(settings(Range::All)));
        b.health(&Health::Stopped(Why::NotStarted));
        b.files.choose(Some(settings(Range::Usual)));
        b.missing.store(false, Relaxed);
        b.started().ends();
        b.started().ends();
        let mut p = b.started();
        assert!(b.folder.join(wire::INDEX).exists(), "two ends in a row");
        // Nobody can take it away yet: nothing is started with it.
        use std::os::windows::fs::OpenOptionsExt;
        let held = std::fs::File::options().read(true).share_mode(1).open(b.folder.join(wire::INDEX)).unwrap();
        p.ends();
        assert!(b.started.recv_timeout(pause(4) + LOCKED).is_err());
        drop(held);
        b.started();
        assert!(!b.folder.exists());
        // Nor with one that could not be removed when it was given up.
        std::fs::create_dir_all(&b.folder).unwrap();
        std::fs::write(b.folder.join(wire::INDEX), "x").unwrap();
        let held = std::fs::File::options().read(true).share_mode(1).open(b.folder.join(wire::INDEX)).unwrap();
        b.files.choose(None);
        b.files.choose(Some(settings(Range::All)));
        assert!(b.started.recv_timeout(LOCKED / 2).is_err());
        // Nor by another FinalTools that is started now, which removes what says so before it uses the folder.
        let next = b.again();
        next.files.choose(Some(settings(Range::All)));
        assert!(next.started.recv_timeout(LOCKED / 2).is_err());
        let mark = std::fs::File::options().read(true).share_mode(1).open(given_up(&b.folder)).unwrap();
        drop(held);
        assert!(next.started.recv_timeout(LOCKED * 2).is_err() && !b.folder.join(wire::INDEX).exists());
        drop(mark);
        next.started();
        b.started();
        assert!(!b.folder.exists());
        drop(next);
        // 重新建立索引 while nothing runs.
        b.missing.store(true, Relaxed);
        b.files.choose(None);
        b.files.choose(Some(settings(Range::All)));
        b.health(&Health::Stopped(Why::NotStarted));
        std::fs::create_dir_all(&b.folder).unwrap();
        std::fs::write(b.folder.join(wire::INDEX), "x").unwrap();
        b.missing.store(false, Relaxed);
        b.files.rebuild();
        b.started();
        assert!(!b.folder.exists());
    }

    /// Switched off and on again, what ended before does not count.
    #[test]
    fn ends_before_it_was_switched_off_are_forgotten() {
        let b = Bench::new("forgotten");
        b.files.choose(Some(settings(Range::All)));
        b.started().ends();
        b.started().ends();
        let _p = b.started();
        b.files.choose(None);
        b.index_goes();
        b.files.choose(Some(settings(Range::All)));
        let mut p = b.started();
        std::fs::create_dir_all(&b.folder).unwrap();
        std::fs::write(b.folder.join(wire::INDEX), "x").unwrap();
        p.ends();
        b.started();
        assert!(b.folder.join(wire::INDEX).exists());
    }

    #[test]
    fn a_rebuild_that_was_not_heard_is_not_lost() {
        let b = Bench::new("unheard");
        b.files.choose(Some(settings(Range::All)));
        let p = b.started();
        p.is_started_with(&settings(Range::All));
        b.deaf.store(true, Relaxed);
        b.files.rebuild();
        b.health(&Health::Stopped(Why::Ended));
        assert!(p.killed.load(Relaxed));
        b.deaf.store(false, Relaxed);
        let mut p = b.started();
        p.is_started_with(&settings(Range::All));
        assert!(!b.folder.exists(), "it begins from nothing");
        let index = || {
            std::fs::create_dir_all(&b.folder).unwrap();
            std::fs::write(b.folder.join(wire::INDEX), "x").unwrap();
        };
        // Sent, and answered or not when it ends.
        for answered in [true, false] {
            index();
            b.files.rebuild();
            assert!(matches!(p.gets(), ToFiles::Rebuild {}));
            if answered {
                p.says(FromFiles::Rebuilding {});
            }
            p.ends();
            p = b.started();
            p.is_started_with(&settings(Range::All));
            assert_eq!(b.folder.exists(), answered);
        }
        // Nor when FinalTools ends.
        index();
        b.files.rebuild();
        assert!(matches!(p.gets(), ToFiles::Rebuild {}));
        b.files.end();
        p.ends();
        b.index_goes();
        // What it answers only then counts.
        index();
        let b = b.again();
        b.files.choose(Some(settings(Range::All)));
        let mut p = b.started();
        p.is_started_with(&settings(Range::All));
        b.files.rebuild();
        assert!(matches!(p.gets(), ToFiles::Rebuild {}));
        b.files.end();
        let end = Instant::now() + SOON;
        while !p.finished.load(Relaxed) {
            assert!(Instant::now() < end);
        }
        p.says(FromFiles::Rebuilding {});
        p.ends();
        while !b.files.thread.as_ref().unwrap().is_finished() {
            assert!(Instant::now() < end);
        }
        assert!(b.folder.join(wire::INDEX).exists());
    }

    #[test]
    fn a_choice_that_cannot_be_sent_does_not_leave_the_one_before() {
        let b = Bench::new("long");
        b.files.choose(Some(settings(Range::All)));
        let p = b.started();
        b.files.choose(Some(Settings { excluded: vec!["x".repeat(33 << 20)], ..settings(Range::All) }));
        b.health(&Health::Stopped(Why::NotStarted));
        assert!(p.killed.load(Relaxed));
    }

    #[test]
    fn a_text_longer_than_a_message_finds_nothing() {
        let b = Bench::new("long-text");
        b.files.choose(Some(settings(Range::All)));
        let p = b.started();
        p.is_started_with(&settings(Range::All));
        b.health(&Health::Starting);
        b.files.find(1, "x".repeat(33 << 20), 9);
        assert!(matches!(b.news.recv_timeout(SOON), Ok(News::Found { id: 1, total: 0, .. })));
        b.files.find(2, "x".into(), 9);
        p.is_asked(2);
    }

    #[test]
    fn says_why_it_does_not_run() {
        let b = Bench::new("why");
        b.missing.store(true, Relaxed);
        b.files.choose(Some(settings(Range::All)));
        b.health(&Health::Stopped(Why::NotStarted));
        b.missing.store(false, Relaxed);
        let p = b.started();
        p.says(status(State::NoFolder));
        b.health(&Health::Stopped(Why::NoFolder));
        assert!(p.killed.load(Relaxed));
        assert!(b.folder.join(wire::INDEX).exists(), "it is not the index's fault");
    }

    #[test]
    fn what_cannot_be_sent_yet_is_sent_later() {
        let b = Bench::new("full");
        b.files.choose(Some(settings(Range::All)));
        let p = b.started();
        p.is_started_with(&settings(Range::All));
        b.full.store(true, Relaxed);
        b.files.find(1, "a".into(), 9);
        b.files.find(2, "ab".into(), 9);
        b.files.choose(Some(settings(Range::Personal)));
        assert!(p.sent.recv_timeout(Duration::from_millis(200)).is_err());
        b.full.store(false, Relaxed);
        assert!(matches!(p.gets(), ToFiles::Settings { settings, .. } if settings.range == Range::Personal), "before the search");
        p.is_asked(2);
        assert!(p.sent.recv_timeout(Duration::from_millis(100)).is_err());
    }

    #[test]
    fn waits_longer_each_time() {
        assert_eq!([1, 2, 3, 9, 10, 99].map(|n| pause(n).as_secs()), [1, 2, 4, 256, 300, 300]);
    }
}
