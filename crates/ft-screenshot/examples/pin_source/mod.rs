//! "从剪贴板贴图" in the real event loop, on synthetic pictures. The helper of
//! these walks has no code to read a clipboard.
use super::{ocr_capture::Backdrop, *};

impl Host {
    /// The state that ends a run of reports, and everything before it.
    fn until(&self, end: impl Fn(&State) -> bool) -> Vec<FromHelper> {
        let mut seen = Vec::new();
        loop {
            let message = self.next();
            let last = matches!(&message, FromHelper::State(s) if end(s));
            seen.push(message);
            if last {
                return seen;
            }
        }
    }

    fn pins(&self) -> usize {
        let pins = self.windows(PIN);
        pins.into_iter().filter(|h| visible(*h)).count()
    }

    /// Nothing else has to change, but there is an answer.
    fn answered(&self) -> State {
        let FromHelper::State(state) = self.next() else {
            panic!("no answer")
        };
        state
    }
}

const LOADED: fn(&State) -> bool = |s| !s.loading;

pub fn run(user: HWND) {
    press(user);
    failures(user);
    capture();
}

fn press(user: HWND) {
    let mut times = Vec::new();
    for _ in 0..5 {
        let mut host = Host::new(&[]);
        activate(user);
        let start = host.run(Action::PinClipboard, user, None);
        assert!(host.answered().loading);
        host.until(LOADED);
        wait("pin", || host.pins() == 1);
        times.push(start.elapsed());
        assert_eq!(front(), user);
        let r = rect(host.windows(PIN)[0]);
        assert_eq!((r.right - r.left, r.bottom - r.top), (404, 304));
        // Twice at once, and a file, which has no picture yet.
        host.run(Action::PinClipboard, user, None);
        host.run(Action::PinClipboard, user, None);
        host.until(|s| s.pins == 3 && !s.loading);
        for h in host.windows(PIN) {
            assert_eq!(rect(h), r);
        }
        host.run(Action::PinFile, user, None);
        assert_eq!(host.answered().pins, 3);
        host.quiet(200);
        assert_eq!(front(), user);
    }
    times.sort();
    println!(
        "pin-source: first pin median {:?}, max {:?}",
        times[2], times[4]
    );
}

fn failures(user: HWND) {
    use ft_shot_core::notice::PinError::*;
    for (fault, notice, pins) in [
        ("none", Notice::PinFailed { reason: NoImage }, 0),
        (
            "busy",
            Notice::PinFailed {
                reason: ClipboardUnreadable,
            },
            0,
        ),
        ("deep", Notice::PinReducedDepth, 1),
    ] {
        let mut host = Host::new(&[&format!("--clipboard={fault}")]);
        activate(user);
        // The next press works at once.
        for round in 1..=3 {
            host.run(Action::PinClipboard, user, None);
            assert!(host.answered().loading);
            let seen = host.until(LOADED);
            assert!(
                seen.contains(&FromHelper::Notice(notice.clone())),
                "{fault}"
            );
            assert_eq!(host.pins(), pins * round, "{fault}");
        }
        assert_eq!(front(), user);
    }
    println!("pin-source: every failure has its notice, and the next press works");
}

/// A picture that arrives during a capture appears after it.
fn capture() {
    let backdrop = Backdrop::new();
    let mut host = Host::new(&["--clipboard=slow"]);
    host.run(Action::PinClipboard, front(), None);
    assert!(host.answered().loading);
    host.run(Action::Capture, front(), None);
    let seen = host.until(|s| s.overlay_window.is_some());
    let Some(FromHelper::State(state)) = seen.last() else {
        unreachable!()
    };
    let overlay = HWND(state.overlay_window.unwrap() as *mut _);
    host.quiet(2_300);
    // Neither action runs now, and both are answered.
    for action in [Action::PinClipboard, Action::PinFile] {
        host.run(action, front(), None);
        assert_eq!(host.answered(), *state);
    }
    assert_eq!(host.pins(), 0);
    unsafe {
        let escape = WPARAM(VK_ESCAPE.0 as usize);
        PostMessageW(Some(overlay), WM_KEYDOWN, escape, LPARAM(1)).unwrap();
    }
    host.until(|s| !s.overlay && !s.loading && s.pins == 1);
    assert_eq!(host.pins(), 1);
    drop(backdrop);
    println!("pin-source: a picture waits for the end of a capture");
}
