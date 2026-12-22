use super::*;
use crate::pin_window::NATIVE_TEST;
use ft_shot_core::{notice::PinError, wire::Action};
use std::{
    sync::{Mutex, MutexGuard},
    time::{Duration, Instant},
};
use windows::Win32::{
    Foundation::{HWND, WPARAM},
    UI::WindowsAndMessaging::*,
};

const NO_IMAGE: Notice = Notice::PinFailed {
    reason: PinError::NoImage,
};

const UNREADABLE: Notice = Notice::PinFailed {
    reason: PinError::ClipboardUnreadable,
};
/// `confirm::CLOSE_ALL`
const CLOSE_ALL: usize = 101;

type Read = Result<Pixels, Notice>;

/// Real pins. What is read comes from the test, never from a clipboard.
struct Bench {
    board: PinBoard,
    desk: Desk,
    give: Sender<Read>,
    woken: Receiver<()>,
    notices: Vec<Notice>,
    _guard: MutexGuard<'static, ()>,
}

impl Bench {
    fn new() -> Self {
        let guard = NATIVE_TEST.lock().unwrap_or_else(|e| e.into_inner());
        let (give, reads) = mpsc::channel::<Read>();
        let reads = Mutex::new(reads);
        let (wake, woken) = mpsc::channel();
        let wake = Mutex::new(wake);
        let read = move || reads.lock().unwrap().recv().unwrap();
        Self {
            board: PinBoard::default(),
            desk: Desk::new(Arc::new(read), move || {
                let _ = wake.lock().unwrap().send(());
            }),
            give,
            woken,
            notices: Vec::new(),
            _guard: guard,
        }
    }

    /// One reading ends with this.
    fn read(&self, read: Read) {
        self.give.send(read).unwrap();
        self.woken.recv_timeout(Duration::from_secs(5)).unwrap();
    }

    fn poll(&mut self, capturing: bool) {
        let notices = &mut self.notices;
        self.board.drain_inputs();
        self.desk
            .poll(&mut self.board, capturing, &mut |n| notices.push(n));
    }

    fn loading(&self) -> bool {
        self.desk.merge_state(State::default()).loading
    }

    fn pins(&self) -> Vec<HWND> {
        let rects = self.board.visible_content_rects();
        rects.into_iter().map(|(h, _)| h).collect()
    }
}

fn picture(reduced: bool) -> Read {
    let bgra = [9, 8, 7, 0, 1, 2, 3, 128].repeat(30 * 20);
    Ok(Pixels::new(60, 20, bgra, reduced).unwrap())
}

fn topmost(h: HWND) -> bool {
    let style = unsafe { GetWindowLongW(h, GWL_EXSTYLE) } as u32;
    WINDOW_EX_STYLE(style).contains(WS_EX_TOPMOST)
}

#[test]
fn two_presses_make_two_pins_in_one_place_and_take_no_focus() {
    let mut b = Bench::new();
    assert!(!b.loading());
    let foreground = unsafe { GetForegroundWindow() };
    b.desk.pin_clipboard(true, 0).unwrap();
    b.desk.pin_clipboard(true, 1).unwrap();
    assert!(b.loading());
    b.read(picture(false));
    b.poll(false);
    assert_eq!(b.pins().len(), 1);
    assert!(b.loading());
    b.read(picture(false));
    b.poll(false);
    assert!(!b.loading());
    let rects = b.board.visible_content_rects();
    assert_eq!(rects.len(), 2);
    assert_eq!(rects[0].1, rects[1].1);
    assert_eq!((rects[0].1.width(), rects[0].1.height()), (60, 20));
    assert_eq!(unsafe { GetForegroundWindow() }, foreground);
    assert!(b.notices.is_empty());
}

#[test]
fn the_setting_counts_as_it_was_at_the_press() {
    let mut b = Bench::new();
    for wanted in [true, false] {
        b.desk.pin_clipboard(wanted, 0).unwrap();
        let before = b.pins();
        b.read(picture(false));
        b.poll(false);
        let new = b.pins().into_iter().find(|h| !before.contains(h)).unwrap();
        assert_eq!(topmost(new), wanted);
    }
}

#[test]
fn a_failure_changes_nothing_and_the_next_press_works() {
    let mut b = Bench::new();
    for notice in [NO_IMAGE, UNREADABLE, Notice::OutOfMemory] {
        b.desk.pin_clipboard(true, 0).unwrap();
        b.read(Err(notice.clone()));
        b.poll(false);
        assert_eq!(std::mem::take(&mut b.notices), [notice]);
        assert!(b.pins().is_empty() && !b.loading());
    }
    b.desk.pin_clipboard(true, 0).unwrap();
    b.read(picture(false));
    b.poll(false);
    assert_eq!(b.pins().len(), 1);
}

#[test]
fn a_capture_holds_up_new_pins_but_no_failure() {
    let mut b = Bench::new();
    b.desk.pin_clipboard(true, 0).unwrap();
    b.desk.pin_clipboard(true, 0).unwrap();
    b.read(picture(true));
    b.read(Err(NO_IMAGE));
    b.poll(true);
    assert_eq!(b.notices, [NO_IMAGE]);
    assert!(b.pins().is_empty() && b.loading());
    b.poll(false);
    assert_eq!(b.pins().len(), 1);
    // Only now is there a pin whose depth was reduced.
    assert_eq!(b.notices, [NO_IMAGE, Notice::PinReducedDepth]);
    assert!(!b.loading());
}

#[test]
fn a_pin_waits_for_the_prompt_to_close_all_and_survives_it() {
    let mut b = Bench::new();
    b.desk.pin_clipboard(true, 0).unwrap();
    b.read(picture(false));
    b.poll(false);
    let old = b.pins();
    b.desk.pin_clipboard(true, 0).unwrap();
    b.board.handle_run(Action::ClosePins, 0, false);
    b.read(picture(false));
    b.poll(false);
    assert_eq!(b.pins(), old);
    assert!(b.loading() && b.notices.is_empty());
    let prompt = b.board.confirm_hwnd().unwrap();
    unsafe { SendMessageW(prompt, WM_COMMAND, Some(WPARAM(CLOSE_ALL)), None) };
    b.poll(false);
    let new = b.pins();
    assert_eq!(new.len(), 1);
    assert!(!unsafe { IsWindow(Some(old[0])) }.as_bool());
    assert!(!b.loading() && b.notices.is_empty());
}

#[test]
fn collapsed_pins_stay_collapsed() {
    let mut b = Bench::new();
    b.desk.pin_clipboard(true, 0).unwrap();
    b.read(picture(false));
    b.poll(false);
    let old = b.pins();
    b.board.handle_run(Action::TogglePins, 0, false);
    assert!(b.pins().is_empty());
    b.desk.pin_clipboard(true, 0).unwrap();
    b.read(picture(false));
    b.poll(false);
    assert_eq!(b.pins().len(), 1);
    assert_ne!(b.pins(), old);
    let state = b.board.merge_state(State::default());
    assert_eq!((state.pins, state.hidden_pins), (2, 1));
}

#[test]
fn a_late_result_of_an_ended_job_makes_no_pin() {
    let mut b = Bench::new();
    b.desk.pin_clipboard(true, 0).unwrap();
    b.desk.jobs.cancel_all();
    b.read(picture(false));
    b.poll(false);
    assert!(b.pins().is_empty() && b.notices.is_empty() && !b.loading());
}

/// SC-REQ-912, without the process: that part is timed in `tests/clipboard.rs`.
#[test]
fn a_4k_picture_becomes_a_pin_in_good_time() {
    let mut b = Bench::new();
    let bgra = vec![200; 3840 * 2160 * 4];
    let pixels = Pixels::new(3840, 2160, bgra, false).unwrap();
    b.desk.pin_clipboard(true, 0).unwrap();
    let start = Instant::now();
    b.read(Ok(pixels));
    b.poll(false);
    let taken = start.elapsed();
    assert_eq!(b.pins().len(), 1);
    eprintln!("3840x2160 from pixels to pin: {taken:?}");
    assert!(taken < Duration::from_secs(1));
}
