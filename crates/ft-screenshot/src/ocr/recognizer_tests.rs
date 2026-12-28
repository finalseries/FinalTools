use super::{
    engine::{Engine, Failure, Picture, Stop},
    fake::{blank, picture, Fake, Outcome},
    recognizer::{Ready, Recognizer, LOOKUP},
    winrt,
};
use ft_shot_core::{
    notice::Notice,
    ocr::{Layout, Page, Source, TIMEOUT},
};
use std::{
    sync::{
        atomic::{AtomicU64, AtomicUsize, Ordering},
        mpsc::{self, Receiver},
        Arc,
    },
    time::{Duration, Instant},
};

const PATIENCE: Duration = Duration::from_secs(10);

struct Rig {
    engine: Arc<Fake>,
    /// What the engine's thread sees when it finishes.
    clock: Arc<AtomicU64>,
    recognizer: Recognizer,
    woken: Receiver<()>,
}

impl Rig {
    fn new(fake: Fake) -> Self {
        let engine = Arc::new(fake);
        let (tx, woken) = mpsc::channel();
        let wake = move || _ = tx.send(());
        let clock = Arc::new(AtomicU64::new(0));
        let time = clock.clone();
        let now = move || time.load(Ordering::Relaxed);
        let mut recognizer = Recognizer::new(engine.clone(), now, wake);
        recognizer.lookup = PATIENCE;
        Self {
            recognizer,
            clock,
            engine,
            woken,
        }
    }

    fn prepare(&self, stored: Option<&str>) -> (Option<Ready>, Vec<Notice>) {
        let mut notices = Vec::new();
        let ready = self.recognizer.prepare(stored, &mut |n| notices.push(n));
        (ready, notices)
    }

    fn start(&mut self, source: Source, picture: Picture, now: u64) -> Result<bool, Notice> {
        let ready = self.prepare(None).0.unwrap();
        self.recognizer.start(source, ready, picture, now)
    }

    fn wait(&self) {
        self.woken.recv_timeout(PATIENCE).unwrap();
    }

    fn calls(&self) -> usize {
        self.engine.calls.load(Ordering::Relaxed)
    }
}

fn lines(page: &Page) -> String {
    String::from_utf16(&page.text(Layout::Lines).unwrap()).unwrap()
}

fn small() -> Picture {
    blank(2, 2).unwrap()
}

fn fake(outcome: Outcome) -> Rig {
    Rig::new(Fake {
        outcome,
        ..Fake::default()
    })
}

#[test]
fn a_language_is_settled_before_anything_starts() {
    let rig = Rig::new(Fake::default());
    assert!(matches!(rig.prepare(None), (Some(_), n) if n.is_empty()));
    assert!(matches!(rig.prepare(Some("EN-us")), (Some(_), n) if n.is_empty()));
    let (ready, notices) = rig.prepare(Some("ja"));
    assert!(ready.is_some());
    assert_eq!(notices, [Notice::OcrLanguageInvalid]);

    let gone = Rig::new(Fake {
        preferred: None,
        ..Fake::default()
    });
    let (ready, notices) = gone.prepare(Some("ja"));
    assert!(ready.is_none());
    assert_eq!(notices, [Notice::OcrLanguageInvalid, Notice::OcrNoLanguage]);
    // No other installed language stands in for the system's own.
    assert!(matches!(gone.prepare(None), (None, n) if n == [Notice::OcrNoLanguage]));

    // A list without any language is not the same as no list.
    for (tags, notice) in [
        (None, Notice::OcrUnavailable),
        (Some(&[][..]), Notice::OcrNoLanguage),
    ] {
        let rig = Rig::new(Fake {
            tags,
            preferred: None,
            ..Fake::default()
        });
        assert!(matches!(rig.prepare(None), (None, n) if n == [notice]));
        assert_eq!(rig.calls(), 0);
    }
}

#[test]
fn a_slow_lookup_goes_on_and_the_next_press_waits_for_it() {
    let mut rig = Rig::new(Fake {
        lookup: Duration::from_millis(1_500),
        ..Fake::default()
    });
    rig.recognizer.lookup = LOOKUP;
    let lookups = |rig: &Rig| rig.engine.lookups.load(Ordering::Relaxed);
    let start = Instant::now();
    assert!(matches!(rig.prepare(None), (None, n) if n == [Notice::OcrUnavailable]));
    assert!(start.elapsed() >= Duration::from_secs(1));
    assert!(matches!(rig.prepare(None), (Some(_), n) if n.is_empty()));
    assert_eq!(lookups(&rig), 1);
    // The answer counts once. Languages can be installed at any time.
    rig.recognizer.lookup = PATIENCE;
    assert!(rig.prepare(None).0.is_some());
    assert_eq!(lookups(&rig), 2);
}

#[test]
fn a_lookup_that_fails_late_is_repeated_and_a_late_answer_is_used() {
    for (tags, again) in [(None, 2), (Some(&["en-US"][..]), 1)] {
        let mut rig = Rig::new(Fake {
            tags,
            preferred: Some(0),
            lookup: Duration::from_millis(200),
            ..Fake::default()
        });
        rig.recognizer.lookup = Duration::from_millis(1);
        assert!(rig.prepare(None).0.is_none());
        std::thread::sleep(Duration::from_millis(1_000));
        assert_eq!(rig.prepare(None).0.is_some(), tags.is_some());
        // The new one may only just have started.
        let start = Instant::now();
        while rig.engine.lookups.load(Ordering::Relaxed) < again {
            assert!(start.elapsed() < PATIENCE);
            std::thread::yield_now();
        }
        assert_eq!(rig.engine.lookups.load(Ordering::Relaxed), again);
    }
}

#[test]
fn outcomes_become_text_or_one_notice() {
    for (outcome, notice) in [
        (Outcome::Text(""), Notice::OcrNoText),
        (Outcome::Fail(Failure::Failed), Notice::OcrFailed),
        (Outcome::Fail(Failure::Memory), Notice::OutOfMemory),
    ] {
        let mut rig = fake(outcome);
        assert_eq!(rig.start(Source::Capture, small(), 0), Ok(true));
        assert!(rig.recognizer.active());
        rig.wait();
        let (source, result) = rig.recognizer.poll(1).unwrap();
        assert!(source == Source::Capture && result.err() == Some(notice));
        assert!(!rig.recognizer.active());
        assert!(rig.recognizer.poll(TIMEOUT * 2).is_none());
    }
}

#[test]
fn the_time_of_finishing_counts_and_not_the_time_of_polling() {
    for (finished, in_time) in [(100 + TIMEOUT, true), (101 + TIMEOUT, false)] {
        let mut rig = fake(Outcome::Text("字"));
        rig.clock.store(finished, Ordering::Relaxed);
        rig.start(Source::Capture, small(), 100).unwrap();
        rig.wait();
        let (_, result) = rig.recognizer.poll(TIMEOUT * 3).unwrap();
        if in_time {
            assert!(result.is_ok_and(|r| lines(&r.page) == "字"));
        } else {
            assert!(result.err() == Some(Notice::OcrTimeout));
        }
        assert!(!rig.recognizer.active());
        assert!(rig.recognizer.poll(TIMEOUT * 3).is_none());
    }
}

#[test]
fn no_timeout_slips_in_while_a_result_is_being_stored() {
    let (tx, reading) = mpsc::channel();
    let engine = Arc::new(Fake::default());
    let clock = move || {
        tx.send(()).unwrap();
        std::thread::sleep(Duration::from_millis(100));
        TIMEOUT
    };
    let mut recognizer = Recognizer::new(engine, clock, || ());
    recognizer.lookup = PATIENCE;
    let ready = recognizer.prepare(None, &mut |_| ()).unwrap();
    recognizer
        .start(Source::Capture, ready, small(), 0)
        .unwrap();
    reading.recv_timeout(PATIENCE).unwrap();
    // The engine finished in time, but its result is not stored yet.
    let (_, result) = recognizer.poll(TIMEOUT + 1).unwrap();
    assert!(result.is_ok());
}

#[test]
fn a_picture_over_the_limit_never_reaches_the_engine() {
    let mut rig = Rig::new(Fake {
        max: 8,
        ..Fake::default()
    });
    for (w, h) in [(9, 1), (1, 9)] {
        let result = rig.start(Source::Capture, blank(w, h).unwrap(), 0);
        assert_eq!(result, Err(Notice::OcrTooLarge { max: 8 }));
        assert!(!rig.recognizer.active());
    }
    assert_eq!(rig.calls(), 0);
    assert_eq!(
        rig.start(Source::Capture, blank(8, 8).unwrap(), 0),
        Ok(true)
    );
    rig.wait();
    assert_eq!(rig.calls(), 1);
}

#[test]
fn a_time_limit_or_a_cancellation_drops_the_late_result() {
    let mut rig = fake(Outcome::Never);
    rig.start(Source::Capture, small(), 100).unwrap();
    // The same source again changes nothing.
    assert_eq!(rig.start(Source::Capture, small(), 200), Ok(false));
    assert!(rig.recognizer.poll(100 + TIMEOUT - 1).is_none());
    let (_, result) = rig.recognizer.poll(100 + TIMEOUT).unwrap();
    assert!(result.err() == Some(Notice::OcrTimeout));
    // The engine was asked to stop, and what it says then is of no interest.
    rig.wait();
    assert!(rig.recognizer.poll(100 + TIMEOUT).is_none());

    let mut rig = fake(Outcome::Never);
    rig.start(Source::Capture, small(), 0).unwrap();
    assert!(rig.recognizer.cancel(Source::Capture));
    assert!(!rig.recognizer.active());
    assert!(!rig.recognizer.cancel(Source::Capture));
    rig.wait();
    assert!(rig.recognizer.poll(TIMEOUT * 2).is_none());
}

#[test]
fn engines_that_never_stop_are_limited() {
    let mut rig = fake(Outcome::Stuck);
    for _ in 0..4 {
        assert_eq!(rig.start(Source::Capture, small(), 0), Ok(true));
        assert!(rig.recognizer.cancel(Source::Capture));
    }
    assert_eq!(
        rig.start(Source::Capture, small(), 0),
        Err(Notice::OcrFailed)
    );
}

#[test]
fn a_stuck_engine_keeps_no_text_of_others() {
    let mut rig = fake(Outcome::Stuck);
    rig.start(Source::Capture, small(), 0).unwrap();
    let stored = rig.recognizer.stored();
    assert!(stored.upgrade().is_some());
    drop(rig);
    assert!(stored.upgrade().is_none());
}

#[test]
fn a_picture_is_released_and_must_match_its_size() {
    struct Pixels(Arc<AtomicUsize>);
    impl AsRef<[u8]> for Pixels {
        fn as_ref(&self) -> &[u8] {
            &[0; 16]
        }
    }
    impl Drop for Pixels {
        fn drop(&mut self) {
            self.0.fetch_add(1, Ordering::Relaxed);
        }
    }
    let freed = Arc::new(AtomicUsize::new(0));
    for (w, h) in [(0, 0), (2, 1), (u32::MAX, u32::MAX)] {
        assert!(Picture::new(w, h, Pixels(freed.clone())).is_none());
    }
    let picture = Picture::new(2, 2, Pixels(freed.clone())).unwrap();
    let mut rig = Rig::new(Fake::default());
    rig.start(Source::Capture, picture, 0).unwrap();
    rig.wait();
    assert_eq!(freed.load(Ordering::Relaxed), 4);
}

/// Needs a recognition language for Chinese. Reads a synthetic picture only.
#[test]
#[ignore = "real engine, depends on the installed languages"]
fn real_engine() {
    let system = winrt::System;
    let installed = system.installed().expect("languages");
    let tags: Vec<_> = installed.languages.iter().map(|l| l.tag.as_str()).collect();
    println!(
        "{tags:?}, preferred {:?}, max {}",
        installed.preferred, installed.max
    );
    let Some(tag) = tags.iter().find(|t| t.starts_with("zh-Hans")) else {
        println!("NOT RUN: no Chinese recognition language");
        return;
    };
    let read = |picture| {
        let start = Instant::now();
        let text = system
            .recognize(tag, picture, &Arc::default())
            .map(|t| lines(&t));
        println!(
            "{:?} after {:?}",
            text.as_ref().map(String::len),
            start.elapsed()
        );
        text
    };
    let text = read(picture("Clean Room 2026\n离线辨识测试\n你好，世界", 40).unwrap());
    assert_eq!(
        text.unwrap(),
        "Clean Room 2026\r\n离线辨识测试\r\n你好，世界"
    );
    for (w, h) in [(1, 1), (300, 300), (installed.max, 1)] {
        assert_eq!(read(blank(w, h).unwrap()).unwrap(), "");
    }

    let mut threads = Vec::new();
    for _ in 0..2 {
        let stop = Arc::new(Stop::default());
        let (asked, tag) = (stop.clone(), (*tag).to_owned());
        let work = move || winrt::System.recognize(&tag, blank(8000, 8000).unwrap(), &asked);
        threads.push((stop, std::thread::spawn(work)));
    }
    std::thread::sleep(Duration::from_millis(200));
    let start = Instant::now();
    for (stop, _) in &threads {
        stop.request();
    }
    for (_, thread) in threads {
        println!(
            "cancelled: {:?}",
            thread.join().unwrap().map(|t| lines(&t).len())
        );
    }
    println!("both threads left after {:?}", start.elapsed());
}
