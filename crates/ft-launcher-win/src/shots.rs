//! Screenshots and recordings (15-shots): the thread that finds them, what it keeps on the drive, and when the text in
//! pictures is read. The window's thread only sends and receives; [`crate::app`] has its side of it.
//!
//! What the settings page needs is at the top: [`now`], [`apply`], [`read_again`], [`look`] and [`on_change`].

mod clips;
mod disk;
mod keep;
mod look;
mod reader;
mod system;
mod watch;
mod work;

use std::cell::Cell;
use std::io;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Sender};
use std::sync::{Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use ft_launcher_core::settings::ShotSearch;
pub use ft_shots_core::index::Counts;
pub use ft_shots_core::wire::Language;
use ft_shots_core::texts::Texts;
use ft_win_common::child::interrupt;

pub(crate) use clips::History;
pub(crate) use reader::launch;
pub(crate) use system::capturing;
#[cfg(feature = "desktop-tests")]
pub(crate) use system::stand_in;
pub(crate) use work::{Choice, News, Order};

/// What the settings show (15's REQ-1526 and REQ-1531).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShotsNow {
    pub choice: ShotSearch,
    pub counts: Counts,
    /// Pictures whose text was read, those that cannot be read among them, and those still to be read.
    pub read: u64,
    pub left: u64,
    pub state: State,
    /// The installed languages. `None` until the reader was asked, which [`look`] does.
    pub languages: Option<Vec<Language>>,
    /// The one pictures are read in; `None` while that is not known, or where none can be used.
    pub language_in_use: Option<Language>,
}

/// 识别图里的文字 as it is now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// It is switched off, or 搜索截图与录屏 is.
    Off,
    Reading,
    Waiting(Why),
    Done,
}

/// Why the next picture is not read yet (15's REQ-1528).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    Capture,
    Recording,
    FullScreen,
    EnergySaver,
    /// Those from before wait for the power supply; new ones are read.
    Battery,
    /// No language can be used.
    NoLanguage,
    /// The program that reads them does not start, or ends each time.
    Stopped,
}

/// How the page reaches the app. The app puts them in before the message loop.
#[derive(Clone, Copy)]
pub(crate) struct Hooks {
    pub now: fn() -> Option<ShotsNow>,
    pub apply: fn(ShotSearch) -> Result<(), &'static str>,
    pub read_again: fn(),
    pub look: fn(),
}

thread_local! {
    static HOOKS: Cell<Option<Hooks>> = const { Cell::new(None) };
    static CHANGED: Cell<Option<fn()>> = const { Cell::new(None) };
}

pub(crate) fn install(hooks: Hooks) {
    HOOKS.set(Some(hooks));
}

/// Something of [`now`] is another.
pub(crate) fn changed() {
    if let Some(told) = CHANGED.get() {
        told();
    }
}

/// What there is to show; `None` before the app is ready. Main thread only, as all of these.
pub fn now() -> Option<ShotsNow> {
    HOOKS.get().and_then(|h| (h.now)())
}

/// Saves these settings and has them in effect at once. What it says is why they were not saved.
pub fn apply(choice: ShotSearch) -> Result<(), &'static str> {
    HOOKS.get().map_or(Err(crate::centre::general::text::NOT_SAVED.s()), |h| (h.apply)(choice))
}

/// 重新识别
pub fn read_again() {
    if let Some(h) = HOOKS.get() {
        (h.read_again)();
    }
}

/// The page opened: the installed languages are asked for where they are not known yet, also while nothing is read.
pub fn look() {
    if let Some(h) = HOOKS.get() {
        (h.look)();
    }
}

/// Calls `told` on the main thread each time [`now`] says something else. One at a time: the last one given.
pub fn on_change(told: fn()) {
    CHANGED.set(Some(told));
}

/// The thread that finds them, as the rest of the program has it. Nothing here waits, until it is dropped.
pub(crate) struct Shots {
    orders: Sender<Order>,
    thread: Option<JoinHandle<()>>,
}

/// How long the end of the program waits for what it writes.
const END: Duration = Duration::from_secs(4);

/// Where Windows and the extension say that something is another ([`system::listen`]).
static TOLD: Mutex<Option<Sender<Order>>> = Mutex::new(None);

impl Shots {
    /// `folder` is `<data>\shots`.
    pub fn new(folder: PathBuf, launch: reader::Launch, tell: impl Fn(News) + Send + 'static) -> io::Result<Shots> {
        Shots::with(folder, Box::new(system::folders), launch, tell)
    }

    fn with(folder: PathBuf, known: look::Known, launch: reader::Launch, tell: impl Fn(News) + Send + 'static) -> io::Result<Shots> {
        let (orders, rx) = channel();
        let files = orders.clone();
        let looker = look::Looker::new(&folder, known, move |s| drop(files.send(Order::Files(s))))?;
        let asks = looker.asks();
        let own = orders.clone();
        let thread = std::thread::Builder::new().name("shots".into()).spawn(move || {
            let world = work::World {
                files: Box::new(move |a| drop(asks.send(a))),
                tell: Box::new(tell),
                launch,
                calm: Box::new(system::now),
                languages: Box::new(system::languages),
                calendar: Box::new(system::Clock),
            };
            let texts = Texts::open(Box::new(keep::Sealed::new(&folder)));
            work::Worker::new(world, texts, own).run(&rx);
            // It writes the records now. A drive that does not answer is not waited for long.
            let end = Instant::now() + END / 2;
            if let Some(looks) = looker.into_thread() {
                while !looks.is_finished() && Instant::now() < end {
                    std::thread::sleep(Duration::from_millis(10));
                    if Instant::now() + END / 4 > end {
                        interrupt(&looks);
                    }
                }
            }
        })?;
        *TOLD.lock().unwrap_or_else(PoisonError::into_inner) = Some(orders.clone());
        system::listen(|| {
            if let Some(orders) = &*TOLD.lock().unwrap_or_else(PoisonError::into_inner) {
                let _ = orders.send(Order::Calm);
            }
        });
        Ok(Shots { orders, thread: Some(thread) })
    }

    pub fn order(&self, order: Order) {
        let _ = self.orders.send(order);
    }
}

impl Drop for Shots {
    fn drop(&mut self) {
        self.order(Order::End);
        let end = Instant::now() + END;
        if let Some(thread) = self.thread.take() {
            while !thread.is_finished() {
                if Instant::now() > end {
                    return crate::util::log("shots: the thread did not end in time");
                }
                std::thread::sleep(Duration::from_millis(5));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::disk::tests::{w, Temp};
    use super::*;
    use ft_shots_core::record::Own;
    use ft_shots_core::{Class, Place};

    /// All of it with real files and no reader.
    #[test]
    fn a_new_screenshot_is_found_and_known_after_the_next_start() {
        let t = Temp::new("all");
        for folder in ["shots", "saved"] {
            std::fs::create_dir(t.at(folder)).unwrap();
        }
        let start = || {
            let (tell, news) = channel();
            let known = vec![(w(&t.at("shots")), look::Role::Shots)];
            let none: reader::Launch = Box::new(|_| Err(io::ErrorKind::NotFound.into()));
            let shots = Shots::with(t.at("data"), Box::new(move || known.clone()), none, move |n| drop(tell.send(n))).unwrap();
            let folder = w(&t.at("saved"));
            shots.order(Order::Follow(Choice { search: ShotSearch::default(), saved: folder.clone(), films: folder }));
            (shots, news)
        };
        let (shots, news) = start();
        std::fs::write(t.at(r"shots\a.png"), b"a").unwrap();
        std::fs::write(t.at(r"saved\b.png"), b"b").unwrap();
        let made = Instant::now();
        let own = Own { class: Class::Shot, at: 1_000, program: Some("Chrome".into()), length_ms: None, file: None };
        shots.order(Order::Saved(own, w(&t.at(r"saved\b.png"))));
        let finds = |shots: &Shots, news: &std::sync::mpsc::Receiver<News>, text: &str, name: &str| {
            let end = Instant::now() + Duration::from_secs(20);
            loop {
                shots.order(Order::Find { id: 1, text: text.into(), all: false });
                let found = loop {
                    if let News::Found { found, .. } = news.recv_timeout(Duration::from_secs(20)).unwrap() {
                        break found;
                    }
                };
                if found.main.len() == 1 && found.main[0].place == Place::File(w(&t.at(name))) {
                    return;
                }
                assert!(Instant::now() < end, "never: {name}");
                std::thread::sleep(Duration::from_millis(20));
            }
        };
        finds(&shots, &news, "截图 chrome", r"saved\b.png");
        assert!(made.elapsed() < Duration::from_secs(2), "PERF-1502: {:?}", made.elapsed());
        finds(&shots, &news, "截图 a.png", r"shots\a.png");
        drop(shots);
        let (shots, news) = start();
        finds(&shots, &news, "截图 chrome", r"saved\b.png");
    }
}
