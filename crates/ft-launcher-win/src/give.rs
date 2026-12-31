//! A plug-in's text into the window the person came from (08-plugins, `Paste`): written to the clipboard, then pasted
//! there once, by 02's own rules and its own keys ([`ft_clip_win::paste::deliver_while`]).
//!
//! **Order.** The clipboard is written first, with the input window and the panel still showing (02's REQ-286: while a
//! busy clipboard is waited for, and when it stays busy, the window stays). Only then does the window hide, giving the
//! focus to the origin, and only then do the keys go. So:
//!
//! 1. the window's thread, on the plug-in's `Paste`: [`Gives::start`]. The copy runs on a thread of its own;
//! 2. the window's thread, on [`News::Written`]: when the window still shows as it did then, and the person has not closed
//!    the panel or gone on otherwise ([`Gives::call_off`]; a panel its plug-in closes is no such thing), it takes the origin, hides
//!    with the focus handed back, closes the panel and calls [`Written::paste`]. Otherwise it drops the [`Written`]: the
//!    text is on the clipboard and nothing is pasted into whatever is in front (02's REQ-282);
//! 3. the window's thread, on [`News::Ended`]: [`Given::words`], when it has any, is the notice.
//!
//! **The clipboard.** The write is one the person asked for (02's REQ-209): collected once, from FinalTools, unless
//! recording is off. It is this program's own, so the tap never gets it and no later summon brings it in (03's REQ-326).
//! It stays on the clipboard after the paste. The keys go only while the clipboard's number is still that of the write: another
//! program may have put something else there since, and that is not to land in the window.
//!
//! **The window it goes to.** Closed, hidden, not let in front, or never there: nothing is sent, and the notice asks for
//! the paste by hand. Of a program that runs as administrator: it gets the focus, and Windows drops the keys without
//! telling (02's REQ-283), so nothing appears and nothing is said, and the text is on the clipboard. A terminal: it gets
//! Ctrl+V as any window does. Windows Terminal and the console paste on it, one that reads it as a key of its own (mintty,
//! PuTTY, vim) does not, and that cannot be told from here either.
//!
//! The text is never logged.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Instant;

use ft_actions_core::action::{Failure, Outcome};
use ft_actions_win::{Seen, System};
use ft_clip_win::engine::Engine;
use ft_clip_win::paste::{deliver_while, Delivered};
use ft_clip_win::tap;
use ft_common::tr;

use crate::copy::{EngineSlot, ThisRun, RUN_WITHIN};
use crate::live::Mailbox;
use crate::util::{guarded, log};

/// How it went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Given {
    /// The origin was in front and got the keys; whether it took the paste is not known (02's REQ-283).
    Pasted,
    /// The text is on the clipboard and was not pasted: there is no origin, it did not come to the front, or the keys were
    /// not let through.
    ByHand,
    /// Something else is on the clipboard by now, so nothing was pasted.
    Replaced,
    /// The text did not get onto the clipboard, so nothing was pasted.
    NotWritten(Failure),
}

impl Given {
    /// What the person is told; `None` when there is nothing to say.
    pub fn words(self) -> Option<&'static str> {
        Some(match self {
            Given::Pasted => return None,
            Given::ByHand => tr!("已复制，请手动粘贴（Ctrl+V）。", "Copied. Press Ctrl+V to paste it."),
            Given::Replaced => tr!("没有粘贴：剪贴板的内容已被改变，请再试一次。", "Nothing was pasted because the clipboard changed. Try again."),
            Given::NotWritten(Failure::ClipboardBusy) => {
                tr!("剪贴板被其他程序占用，没有粘贴。请稍后再试。", "Another app is using the clipboard, so nothing was pasted. Try again later.")
            }
            Given::NotWritten(Failure::ClipboardEmptied) => {
                tr!("没能写入剪贴板，剪贴板已被清空。请再试一次。", "The text couldn’t be copied, and the clipboard is now empty. Try again.")
            }
            Given::NotWritten(Failure::ClipboardLate) => {
                tr!("没有粘贴：复制没有及时完成，剪贴板可能稍后改变。", "Nothing was pasted because copying took too long. The clipboard may still change.")
            }
            Given::NotWritten(Failure::TooLate) => {
                tr!("没有粘贴：已超时或已重新呼出。", "Nothing was pasted because it took too long, or the launcher was opened again.")
            }
            Given::NotWritten(_) => tr!("没有粘贴，请再试一次。", "Nothing was pasted. Try again."),
        })
    }
}

/// What the window's thread takes from [`Gives::news`].
pub enum News {
    /// The text is on the clipboard: the window hides now and hands this on, or drops it.
    Written(Written),
    Ended(Given),
}

/// The paste keys, as [`deliver_while`] sends them.
type Keys = fn(Option<isize>, bool, Option<Instant>, &dyn Fn() -> bool) -> Delivered;

/// The window and the message that tell it of news.
type Window = (isize, u32);

/// One at a time: a second text would take the clipboard from under the first one's paste. Free again when this goes.
struct Turn(Arc<AtomicBool>);

impl Drop for Turn {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

/// A text on the clipboard whose paste waits for the window to hide. Dropped, nothing is pasted.
pub struct Written {
    /// The count of showings when it was asked for: with another count now, the person has moved on.
    pub showing: u64,
    /// [`Gives::called_off`] then.
    round: u64,
    /// The clipboard's number for the write; `None` when something else was there right after it.
    number: Option<u32>,
    at: Instant,
    gives: Gives,
    window: Window,
    turn: Turn,
}

impl Written {
    /// Whether nothing was called off since the plug-in gave it.
    pub fn is_wanted(&self) -> bool {
        self.round == self.gives.called_off.load(Ordering::SeqCst)
    }

    /// Pastes once into `origin`, a window handle, on a thread of its own. After the hide: the surface forgets the origin
    /// then, so it is read before. `away`, asked on that thread until right before the keys: the window has not come up again since.
    /// It may, and go again, before the origin is in front.
    pub fn paste(self, origin: Option<isize>, away: impl Fn() -> bool + Send + 'static) {
        let Written { showing, number, at, gives, window, turn, .. } = self;
        let from = gives.clone();
        let spawned = std::thread::Builder::new().name("give".into()).spawn(move || {
            let holds = || number == Some((from.number)());
            let delivered = guarded("paste back", || (from.keys)(origin, true, Some(at), &|| away() && holds()));
            let how = match delivered {
                Some(Delivered::Sent) => Given::Pasted,
                _ if holds() => Given::ByHand,
                _ => Given::Replaced,
            };
            log(&format!("paste back: {delivered:?}, {how:?}"));
            drop(turn);
            from.tell(window, showing, News::Ended(how));
        });
        if spawned.is_err() {
            gives.tell(window, showing, News::Ended(Given::ByHand));
        }
    }
}

/// The texts being given and the news of them, shared by the window's thread and theirs.
#[derive(Clone)]
pub struct Gives {
    news: Mailbox<News>,
    out: Arc<AtomicBool>,
    /// How often the person went on.
    called_off: Arc<AtomicU64>,
    keys: Keys,
    /// The clipboard's number now.
    number: fn() -> u32,
}

impl Default for Gives {
    fn default() -> Gives {
        Gives { news: Mailbox::default(), out: Arc::default(), called_off: Arc::default(), keys: deliver_while, number: tap::clipboard_number }
    }
}

impl Gives {
    /// One whose keys go nowhere but to `keys`, over a clipboard with this number.
    #[cfg(test)]
    pub(crate) fn with_keys(keys: Keys, number: fn() -> u32) -> Gives {
        Gives { keys, number, ..Gives::default() }
    }

    /// Puts `text` on the clipboard with `copy` ([`copying`], which tells the clipboard's number for it), on a thread of its own, and tells `window`. `showing` is the
    /// app's count of showings now. False when one is still under way: this one is left out.
    pub fn start(&self, text: String, showing: u64, window: Window, copy: impl FnOnce(&str) -> (Outcome, Option<u32>) + Send + 'static) -> bool {
        if self.out.swap(true, Ordering::SeqCst) {
            log("paste back: one is under way; another is left out");
            return false;
        }
        let (turn, round) = (Turn(self.out.clone()), self.called_off.load(Ordering::SeqCst));
        let gives = self.clone();
        let spawned = std::thread::Builder::new().name("give".into()).spawn(move || {
            let (outcome, number) = guarded("paste back", || copy(&text)).unwrap_or((Outcome::Failed(Failure::Refused), None));
            let at = Instant::now();
            log(&format!("paste back: {} characters, written: {outcome:?}", text.chars().count()));
            let failure = match outcome {
                Outcome::Done => {
                    let written = Written { showing, round, number, at, gives: gives.clone(), window, turn };
                    return gives.tell(window, showing, News::Written(written));
                }
                Outcome::Failed(f) => f,
                _ => Failure::Refused,
            };
            drop(turn);
            gives.tell(window, showing, News::Ended(Given::NotWritten(failure)));
        });
        if spawned.is_err() {
            self.tell(window, showing, News::Ended(Given::NotWritten(Failure::Refused)));
        }
        true
    }

    /// The person closed the panel, or went on with something else: a text that is under way still gets onto the clipboard, as that
    /// may have begun, and is not to be pasted ([`Written::is_wanted`]).
    pub fn call_off(&self) {
        self.called_off.fetch_add(1, Ordering::SeqCst);
    }

    /// The news so far, in order. On the window's thread, with the app's state not borrowed while they are carried out.
    pub fn news(&self) -> Vec<News> {
        self.news.drain().into_iter().map(|(_, n)| n).collect()
    }

    fn tell(&self, (hwnd, msg): Window, showing: u64, news: News) {
        if !self.news.deliver(hwnd, msg, showing, news) {
            log("paste back: news kept; its message could not be posted");
        }
    }
}

/// How [`Gives::start`] copies in the program: as copy path does (03's REQ-331), within [`RUN_WITHIN`] from here and
/// only in the showing numbered `showing`.
pub fn copying(
    system: Arc<dyn System>,
    engine: Arc<EngineSlot<Engine>>,
    showing: u64,
    seen: Box<dyn Fn(Seen) + Send + Sync>,
) -> impl FnOnce(&str) -> (Outcome, Option<u32>) + Send + 'static {
    let deadline = Instant::now() + RUN_WITHIN;
    move |text| ThisRun { base: &*system, engine: &engine, deadline, started: showing, seen: &*seen }.copy_text_numbered(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use std::time::Duration;

    const NO_WINDOW: Window = (0, 0);
    /// The clipboard's number, and what a copy tells that is still there.
    const MINE: u32 = 5;
    const DONE: (Outcome, Option<u32>) = (Outcome::Done, Some(MINE));
    /// A window that gets the keys, one that does not come to the front, and one whose keys are blocked.
    const THERE: isize = 1;
    const GONE: isize = 2;
    const BLOCKED: isize = 3;

    /// Stands in for [`deliver_while`]: no key is sent and no window is looked at.
    fn keys(origin: Option<isize>, paste: bool, written: Option<Instant>, wanted: &dyn Fn() -> bool) -> Delivered {
        assert!(paste && written.is_some());
        match origin.filter(|_| wanted()) {
            Some(THERE) => Delivered::Sent,
            Some(BLOCKED) => Delivered::NotInserted,
            _ => Delivered::NoOrigin,
        }
    }

    fn gives() -> Gives {
        Gives::with_keys(keys, || MINE)
    }

    fn next(g: &Gives) -> News {
        let until = Instant::now() + Duration::from_secs(20);
        loop {
            let mut news = g.news();
            assert!(news.len() < 2, "one thing at a time");
            if let Some(n) = news.pop() {
                return n;
            }
            assert!(Instant::now() < until, "no news");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn written(g: &Gives) -> Written {
        match next(g) {
            News::Written(w) => w,
            News::Ended(e) => panic!("ended: {e:?}"),
        }
    }

    fn ended(g: &Gives) -> Given {
        match next(g) {
            News::Ended(e) => e,
            News::Written(_) => panic!("written"),
        }
    }

    #[test]
    fn the_text_is_written_once_and_pasted_only_after_the_window_hid() {
        let g = gives();
        let clipboard = Arc::new(Mutex::new(Vec::new()));
        let c = clipboard.clone();
        assert!(g.start("甲\r\n乙 ".into(), 7, NO_WINDOW, move |t| {
            c.lock().unwrap().push(t.to_string());
            DONE
        }));
        let w = written(&g);
        assert_eq!(*clipboard.lock().unwrap(), ["甲\r\n乙 "], "as it came");
        assert_eq!(w.showing, 7);
        std::thread::sleep(Duration::from_millis(20));
        assert!(g.news().is_empty(), "nothing goes on until the window says so");
        w.paste(Some(THERE), || true);
        assert_eq!(ended(&g), Given::Pasted);
        assert_eq!(Given::Pasted.words(), None);
        assert_eq!(clipboard.lock().unwrap().len(), 1);
    }

    #[test]
    fn without_the_origin_the_person_is_asked_to_paste() {
        for origin in [None, Some(GONE), Some(BLOCKED)] {
            let g = gives();
            assert!(g.start("love".into(), 1, NO_WINDOW, |_| DONE));
            written(&g).paste(origin, || true);
            assert_eq!(ended(&g), Given::ByHand, "{origin:?}");
        }
        assert!(Given::ByHand.words().is_some());
    }

    /// Another program copied since, and the person is not told to paste that by hand.
    #[test]
    fn what_another_program_put_there_since_is_not_pasted() {
        for number in [Some(MINE - 1), None] {
            let g = gives();
            assert!(g.start("love".into(), 1, NO_WINDOW, move |_| (Outcome::Done, number)));
            written(&g).paste(Some(THERE), || true);
            assert_eq!(ended(&g), Given::Replaced, "{number:?}");
            assert!(g.start("love".into(), 2, NO_WINDOW, |_| DONE), "the turn is free");
        }
        assert_ne!(Given::Replaced.words(), Given::ByHand.words());
    }

    #[test]
    fn a_window_that_came_up_again_before_the_keys_gets_none() {
        let g = gives();
        assert!(g.start("love".into(), 1, NO_WINDOW, |_| DONE));
        written(&g).paste(Some(THERE), || false);
        assert_eq!(ended(&g), Given::ByHand);
        assert!(g.start("love".into(), 2, NO_WINDOW, |_| DONE), "the turn is free");
    }

    /// 02's REQ-286: the window is not told to hide, so it stays, and nothing is pasted.
    #[test]
    fn a_text_that_is_not_written_ends_there_and_says_so() {
        let failures = [Failure::ClipboardBusy, Failure::ClipboardEmptied, Failure::ClipboardLate, Failure::TooLate, Failure::Refused];
        let mut said = Vec::new();
        for f in failures {
            let g = gives();
            assert!(g.start("love".into(), 1, NO_WINDOW, move |_| (Outcome::Failed(f), None)));
            let e = ended(&g);
            assert_eq!(e, Given::NotWritten(f));
            said.push(e.words().expect("a notice"));
        }
        said.sort_unstable();
        said.dedup();
        assert_eq!(said.len(), failures.len(), "each says its own");
    }

    #[test]
    fn a_window_that_moved_on_drops_it_and_nothing_is_pasted() {
        let g = gives();
        assert!(g.start("love".into(), 1, NO_WINDOW, |_| DONE));
        drop(written(&g));
        assert!(g.start("hate".into(), 2, NO_WINDOW, |_| DONE), "the next one may go");
        assert_eq!(written(&g).showing, 2, "no news of the first");
    }

    /// The clipboard was busy, and the person closed the panel meanwhile, with the window there as it was.
    #[test]
    fn one_the_person_called_off_is_written_and_not_pasted() {
        let g = gives();
        let (go, wait) = std::sync::mpsc::channel();
        assert!(g.start("love".into(), 1, NO_WINDOW, move |_| {
            wait.recv().unwrap();
            DONE
        }));
        g.clone().call_off();
        go.send(()).unwrap();
        let w = written(&g);
        assert!(!w.is_wanted());
        drop(w);
        assert!(g.start("hate".into(), 1, NO_WINDOW, |_| DONE));
        let w = written(&g);
        assert!(w.is_wanted(), "that was for the one before");
        g.call_off();
        assert!(!w.is_wanted(), "also between the write and the news of it");
    }

    #[test]
    fn a_second_one_is_left_out_until_the_first_ended() {
        let g = gives();
        assert!(g.start("first".into(), 1, NO_WINDOW, |_| DONE));
        let second = || g.start("second".into(), 1, NO_WINDOW, |_| panic!("takes the clipboard from under the first"));
        assert!(!second());
        let w = written(&g);
        assert!(!second(), "not while its paste is to come");
        w.paste(Some(THERE), || true);
        assert_eq!(ended(&g), Given::Pasted);
        assert!(g.start("third".into(), 1, NO_WINDOW, |_| DONE));
    }

    #[test]
    fn a_copy_that_panics_ends_as_a_failure_and_frees_the_turn() {
        let g = gives();
        assert!(g.start("love".into(), 1, NO_WINDOW, |_| panic!("the copy unwinds")));
        assert_eq!(ended(&g), Given::NotWritten(Failure::Refused));
        assert!(g.start("love".into(), 1, NO_WINDOW, |_| DONE));
    }

    /// The program's own copy at exit: the engine's slot is closed, so nothing is written.
    #[cfg(not(feature = "desktop-tests"))]
    #[test]
    fn at_exit_nothing_is_copied() {
        let engine = EngineSlot::new();
        engine.close();
        let g = gives();
        let copy = copying(Arc::new(ft_actions_win::Shell), engine, 1, Box::new(|_| ()));
        assert!(g.start("love".into(), 1, NO_WINDOW, copy));
        assert_eq!(ended(&g), Given::NotWritten(Failure::ClipboardBusy));
    }
}
