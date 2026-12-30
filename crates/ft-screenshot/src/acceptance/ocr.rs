//! Recognition with the engine and faults named on the command line. With
//! `--ocr-capture`, `Action::Ocr` opens the real capture. Otherwise it starts
//! at once, on a synthetic picture.
use crate::{
    ocr::{
        engine::{Engine, Failure, Picture},
        fake::{blank, picture, Fake, Outcome},
        pins::Entries,
        recognizer::Recognizer,
        wake, winrt,
    },
    pin_window::PinBoard,
    report,
    result_window::{adapter, Commit, Origin, Results},
};
use ft_screenshot::{output::copy::Attempt, pin::PinImage};
use ft_shot_core::{
    notice::Notice,
    ocr::Source,
    region::Point,
    settings::Settings,
    wire::{FromHelper, State},
};
use std::{sync::Arc, time::Duration};
use windows::Win32::{Foundation::HWND, UI::WindowsAndMessaging::*};

/// Posted to the control window by the acceptance program.
pub const CANCEL: u32 = WM_APP + 60;

pub struct Walk {
    recognizer: Recognizer,
    results: Results,
    origin: HWND,
    image: Option<PinImage>,
}

fn option(name: &str) -> String {
    let find = |arg: String| arg.strip_prefix(name)?.strip_prefix('=').map(str::to_owned);
    std::env::args().find_map(find).unwrap_or_default()
}

fn engine() -> Arc<dyn Engine> {
    let fake = |outcome| Fake {
        outcome,
        ..Fake::default()
    };
    Arc::new(match option("--ocr").as_str() {
        "real" => return Arc::new(winrt::System),
        "large" => fake(Outcome::Lines(5_000)),
        "slow" => Fake {
            delay: Duration::from_secs(10),
            ..Fake::default()
        },
        "late" => Fake {
            delay: Duration::from_secs(2),
            ..Fake::default()
        },
        "never" => fake(Outcome::Never),
        "stuck" => fake(Outcome::Stuck),
        "failed" => fake(Outcome::Fail(Failure::Failed)),
        "memory" => fake(Outcome::Fail(Failure::Memory)),
        "empty" => fake(Outcome::Text("")),
        "none" => Fake {
            tags: Some(&[]),
            preferred: None,
            ..Fake::default()
        },
        "broken" => Fake {
            tags: None,
            ..Fake::default()
        },
        _ => Fake::default(),
    })
}

fn synthetic(name: &str, max: u32) -> Option<Picture> {
    match name {
        "over" => blank(max + 1, 1),
        "tiny" => blank(1, 1),
        "blank" => blank(300, 300),
        _ => picture("Clean Room 2026\n离线辨识测试", 40),
    }
}

fn commit(control: HWND) -> Commit {
    match option("--ocr-copy").as_str() {
        "busy" => Box::new(|_| Attempt::Busy(())),
        "refused" => Box::new(|_| Attempt::Failed),
        "cleared" => Box::new(|_| Attempt::Cleared),
        _ => adapter(control),
    }
}

pub fn captures() -> bool {
    std::env::args().any(|arg| arg == "--ocr-capture")
}

/// The real entries, with one pin for each picture named in `--ocr-pins`.
pub fn entries(control: HWND, board: &mut PinBoard) -> Entries {
    let entries = Entries::new(engine(), commit(control), control);
    board.set_menu_provider(entries.provider());
    // Nothing may warm the engine up for the walks without pins.
    if option("--ocr-pins").is_empty() {
        return entries;
    }
    // Off the UI thread, as in `Recognizer`.
    let limit = std::thread::spawn(|| engine().installed().map_or(1, |i| i.max));
    let max = limit.join().expect("limit");
    for name in option("--ocr-pins").split(',').filter(|n| !n.is_empty()) {
        let picture = synthetic(name, max).expect("picture");
        let (width, height) = picture.size();
        let image = PinImage::from_vec(width, height, picture.bgra().to_vec()).expect("image");
        board.create_centered(image, None, true).expect("pin");
    }
    entries
}

fn notify(notice: Notice) {
    report(FromHelper::Notice(notice));
}

impl Walk {
    pub fn new(control: HWND) -> Self {
        Self {
            recognizer: Recognizer::new(engine(), crate::now, wake(control)),
            results: Results::new(commit(control)),
            origin: HWND::default(),
            image: None,
        }
    }

    pub fn run(&mut self, origin: u64, settings: &Settings) {
        let ready = self
            .recognizer
            .prepare(settings.language.as_deref(), &mut notify);
        let Some(ready) = ready else { return };
        let Some(picture) = synthetic(&option("--ocr-picture"), ready.max()) else {
            return notify(Notice::OutOfMemory);
        };
        let (width, height) = picture.size();
        let Ok(image) = PinImage::from_vec(width, height, picture.bgra().to_vec()) else {
            return notify(Notice::OutOfMemory);
        };
        let started = self
            .recognizer
            .start(Source::Capture, ready, picture, crate::now());
        match started {
            Ok(true) => {
                self.origin = HWND(origin as *mut _);
                self.image = Some(image);
            }
            // The one that is running keeps the window it came from.
            Ok(false) => {}
            Err(notice) => notify(notice),
        }
    }

    pub fn cancel(&mut self) {
        self.recognizer.cancel(Source::Capture);
    }

    pub fn prompt_message(&self, msg: &MSG) -> bool {
        self.results.prompt_message(msg)
    }

    pub fn poll(&mut self, now: u64) -> bool {
        while let Some((_, result)) = self.recognizer.poll(now) {
            let origin = Origin {
                center: unsafe {
                    Point {
                        x: GetSystemMetrics(SM_CXSCREEN) / 2,
                        y: GetSystemMetrics(SM_CYSCREEN) / 2,
                    }
                },
                from: self.origin,
                back: self.origin,
            };
            let opened = result.and_then(|read| {
                let image = self.image.take().ok_or(Notice::OcrFailed)?;
                self.results.open(read, image, &origin)
            });
            if let Err(notice) = opened {
                notify(notice);
            }
        }
        self.results.poll(now, &mut notify)
    }

    pub fn merge_state(&self, mut state: State) -> State {
        state.recognizing |= self.recognizer.active();
        self.results.merge_state(state)
    }
}
