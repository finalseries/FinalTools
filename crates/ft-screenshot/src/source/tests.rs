use super::*;
use crate::pin_window::NATIVE_TEST;
use ft_shot_core::{
    notice::PinError,
    wire::{Action, Kind, ProgramName},
};
use std::{
    sync::{atomic::AtomicU64, Mutex, MutexGuard},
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
    now: Arc<AtomicU64>,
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
        let mut desk = Desk::new(Arc::new(read), dialog::Setup::default(), move || {
            let _ = wake.lock().unwrap().send(());
        });
        let now = Arc::new(AtomicU64::new(0));
        let clock = now.clone();
        desk.clock = Arc::new(move || clock.load(Ordering::SeqCst));
        Self {
            board: PinBoard::default(),
            desk,
            now,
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

    fn pass(&self, time: u64) {
        self.now.fetch_add(time, Ordering::SeqCst);
    }

    fn poll(&mut self, capturing: bool) {
        let now = self.now.load(Ordering::SeqCst);
        let notices = &mut self.notices;
        self.board.drain_inputs();
        self.desk
            .poll(&mut self.board, capturing, now, &mut |n| notices.push(n));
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
    // Not compared with the foreground before the presses: any other window may take or lose it meanwhile.
    assert!(
        !b.pins().contains(&unsafe { GetForegroundWindow() }),
        "a pin took the focus"
    );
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

/// What the dialog does next, and what then becomes of the file.
enum Step {
    Enter(Stage),
    End(Read),
}

/// Neither a dialog nor a file. Both threads wait for the test.
struct Fakes {
    opened: Receiver<isize>,
    window: Receiver<Arc<dialog::Window>>,
    close: Sender<Chosen>,
    refuse: Receiver<Refused>,
    steps: Sender<Step>,
}

impl Fakes {
    fn install(desk: &mut Desk) -> Self {
        let (open, opened) = mpsc::channel();
        let (window_tx, window) = mpsc::channel();
        let (close, closed) = mpsc::channel::<Chosen>();
        let (refuse_tx, refuse) = mpsc::channel();
        let (steps, next) = mpsc::channel::<Step>();
        let dialog = Mutex::new((open, closed, refuse_tx, window_tx));
        let next = Mutex::new(next);
        let load: Arc<Load> = Arc::new(move |path, _, enter| {
            assert_eq!(path, Path::new("a.png"));
            loop {
                match next.lock().unwrap().recv().unwrap() {
                    Step::Enter(stage) => enter(stage),
                    Step::End(read) => return read,
                }
            }
        });
        desk.files = Files {
            choose: Arc::new(move |window, back, refused| {
                let dialog = dialog.lock().unwrap();
                dialog.3.send(window).unwrap();
                dialog.0.send(back.0 as isize).unwrap();
                dialog.2.send(refused).unwrap();
                dialog.1.recv().unwrap()
            }),
            load_found: load.clone(),
            load,
            load_pixels: Arc::new(|path, _, _| {
                assert_eq!(path, Path::new("7.px"));
                picture(false)
            }),
        };
        Self {
            opened,
            window,
            close,
            refuse,
            steps,
        }
    }
}

impl Bench {
    fn wait(&mut self) {
        self.woken.recv_timeout(Duration::from_secs(5)).unwrap();
        self.poll(false);
    }

    fn dialog(&self) -> bool {
        self.desk.merge_state(State::default()).dialog
    }

    /// Asks for a file and chooses one.
    fn choose(&mut self, fakes: &Fakes) {
        self.desk.pin_file(true, HWND::default()).unwrap();
        fakes.close.send(Ok(Some("a.png".into()))).unwrap();
        self.wait();
        assert!(self.loading() && !self.dialog());
    }
}

fn unreadable() -> Notice {
    Notice::PinFailed {
        reason: PinError::Unreadable,
    }
}

#[test]
fn a_chosen_file_becomes_a_pin_and_there_is_one_dialog_at_a_time() {
    let mut b = Bench::new();
    let fakes = Fakes::install(&mut b.desk);
    let back = HWND(1234 as *mut _);
    b.desk.pin_file(false, back).unwrap();
    // The setting and the window of the first press count.
    b.desk.pin_file(true, HWND::default()).unwrap();
    assert_eq!(fakes.opened.recv().unwrap(), 1234);
    b.poll(false);
    assert!(b.dialog() && !b.loading());
    // The clipboard works meanwhile.
    b.desk.pin_clipboard(true, 0).unwrap();
    b.read(picture(false));
    b.poll(false);
    let old = b.pins();
    assert_eq!(old.len(), 1);
    fakes.close.send(Ok(Some("a.png".into()))).unwrap();
    b.wait();
    assert!(!b.dialog() && b.loading());
    fakes.steps.send(Step::End(picture(true))).unwrap();
    b.wait();
    let new = b.pins().into_iter().find(|h| !old.contains(h)).unwrap();
    assert!(!topmost(new) && !b.loading());
    assert_eq!(b.notices, [Notice::PinReducedDepth]);
    assert!(fakes.opened.try_recv().is_err());
    // Now there can be another one.
    b.desk.pin_file(true, back).unwrap();
    fakes.opened.recv_timeout(Duration::from_secs(5)).unwrap();
    fakes.close.send(Ok(None)).unwrap();
    b.wait();
}

/// 15's REQ-1523.
#[test]
fn a_given_picture_becomes_a_pin_without_a_dialog_and_keeps_what_it_is() {
    let mut b = Bench::new();
    let fakes = Fakes::install(&mut b.desk);
    let path = |name: &str| name.encode_utf16().collect();
    let file = || {
        wire::Picture(Source::File {
            path: path("a.png"),
        })
    };
    let pixels = wire::Picture(Source::Pixels { path: path("7.px") });
    let ours = Some(Taken {
        kind: Kind::LongShot,
        program: Some(ProgramName("Browser".into())),
    });
    b.desk.pin_picture(file(), None, false, 0).unwrap();
    assert!(b.loading() && !b.dialog());
    fakes.steps.send(Step::End(picture(true))).unwrap();
    b.wait();
    assert!(!topmost(b.pins()[0]));
    assert_eq!(b.board.taken(), [None]);
    assert_eq!(std::mem::take(&mut b.notices), [Notice::PinReducedDepth]);

    // During a capture it waits.
    b.desk.pin_picture(pixels, ours.clone(), true, 0).unwrap();
    b.woken.recv_timeout(Duration::from_secs(5)).unwrap();
    b.poll(true);
    assert!(b.pins().len() == 1 && b.loading());
    b.poll(false);
    assert_eq!(b.pins().len(), 2);
    let taken = b.board.taken();
    assert!(taken.contains(&None) && taken.contains(&ours));

    b.desk.pin_picture(file(), ours, true, 0).unwrap();
    fakes.steps.send(Step::End(Err(unreadable()))).unwrap();
    b.wait();
    assert_eq!(b.notices, [unreadable()]);
    assert!(b.pins().len() == 2 && !b.loading());
    assert!(fakes.opened.try_recv().is_err());
}

#[test]
fn a_cancelled_dialog_leaves_nothing_behind() {
    let mut b = Bench::new();
    let fakes = Fakes::install(&mut b.desk);
    b.desk.pin_file(true, HWND::default()).unwrap();
    fakes.close.send(Ok(None)).unwrap();
    b.wait();
    assert!(!b.dialog() && !b.loading());
    assert!(b.pins().is_empty() && b.notices.is_empty());
    // It could not be shown at all.
    b.desk.pin_file(true, HWND::default()).unwrap();
    fakes.close.send(Err(unreadable())).unwrap();
    b.wait();
    assert!(!b.dialog() && !b.loading());
    assert_eq!(b.notices, [unreadable()]);
}

#[test]
fn a_web_address_is_reported_while_the_dialog_stays() {
    let mut b = Bench::new();
    let fakes = Fakes::install(&mut b.desk);
    b.desk.pin_file(true, HWND::default()).unwrap();
    let refused = fakes.refuse.recv().unwrap();
    for times in 1..=2 {
        refused();
        b.wait();
        assert!(b.dialog());
        assert_eq!(b.notices.len(), times);
    }
    let reason = PinError::WebAddress;
    assert_eq!(b.notices[0], Notice::PinFailed { reason });
    fakes.close.send(Ok(None)).unwrap();
    b.wait();
}

#[test]
fn a_file_is_given_up_only_when_nothing_more_arrives() {
    let mut b = Bench::new();
    let fakes = Fakes::install(&mut b.desk);
    b.choose(&fakes);
    for _ in 0..3 {
        b.pass(29_999);
        fakes.steps.send(Step::Enter(Stage::Loading)).unwrap();
        b.wait();
    }
    b.pass(29_999);
    b.poll(false);
    assert!(b.loading() && b.notices.is_empty());
    b.pass(1);
    b.poll(false);
    assert!(!b.loading());
    assert_eq!(b.notices, [unreadable()]);
    // It does arrive after all.
    fakes.steps.send(Step::End(picture(false))).unwrap();
    b.wait();
    assert!(b.pins().is_empty() && b.notices.len() == 1);
    // Decoding may take its time.
    b.choose(&fakes);
    fakes.steps.send(Step::Enter(Stage::Decoding)).unwrap();
    b.wait();
    b.pass(1_000_000);
    b.poll(false);
    assert!(b.loading());
    fakes.steps.send(Step::End(picture(false))).unwrap();
    b.wait();
    assert_eq!(b.pins().len(), 1);
}

#[test]
fn a_file_that_cannot_be_used_is_reported_and_the_next_one_works() {
    let mut b = Bench::new();
    let fakes = Fakes::install(&mut b.desk);
    for reason in [
        PinError::Unsupported,
        PinError::Damaged,
        PinError::NotFound,
        PinError::Unreadable,
        PinError::PathTooLong,
    ] {
        let notice = Notice::PinFailed { reason };
        b.choose(&fakes);
        fakes.steps.send(Step::End(Err(notice.clone()))).unwrap();
        b.wait();
        assert_eq!(std::mem::take(&mut b.notices), [notice]);
        assert!(b.pins().is_empty() && !b.loading());
    }
    // During a capture the failure would be told, but the pin waits.
    b.choose(&fakes);
    fakes.steps.send(Step::End(picture(false))).unwrap();
    b.woken.recv_timeout(Duration::from_secs(5)).unwrap();
    b.poll(true);
    assert!(b.pins().is_empty() && b.loading());
    b.poll(false);
    assert_eq!(b.pins().len(), 1);
}

#[test]
fn a_press_while_the_dialog_goes_away_opens_the_next_one() {
    let mut b = Bench::new();
    let fakes = Fakes::install(&mut b.desk);
    let opened = || fakes.opened.recv_timeout(Duration::from_secs(5)).unwrap();
    b.desk.pin_file(true, HWND(10 as *mut _)).unwrap();
    assert_eq!(opened(), 10);
    // It is hidden, but its end was not heard of yet.
    fakes.window.recv().unwrap().close();
    b.desk.pin_file(false, HWND(20 as *mut _)).unwrap();
    b.desk.pin_file(false, HWND(30 as *mut _)).unwrap();
    fakes.close.send(Ok(None)).unwrap();
    b.woken.recv_timeout(Duration::from_secs(5)).unwrap();
    // Not on top of a capture.
    b.poll(true);
    assert!(b.dialog() && fakes.opened.try_recv().is_err());
    // Still the same request.
    b.desk.pin_file(false, HWND(40 as *mut _)).unwrap();
    b.poll(false);
    assert_eq!(opened(), 20);
    assert!(b.dialog());
    fakes.close.send(Ok(None)).unwrap();
    b.wait();
    assert!(!b.dialog() && fakes.opened.try_recv().is_err());
    assert!(b.notices.is_empty());
}

#[test]
fn the_time_limit_counts_from_the_arrival_and_not_from_when_it_is_heard_of() {
    let mut b = Bench::new();
    let fakes = Fakes::install(&mut b.desk);
    let enter = |b: &Bench| {
        fakes.steps.send(Step::Enter(Stage::Loading)).unwrap();
        b.woken.recv_timeout(Duration::from_secs(5)).unwrap();
    };
    for (late, given_up) in [(20_000, false), (39_000, true)] {
        b.choose(&fakes);
        b.pass(1_000);
        enter(&b);
        // This thread is busy, and the next part arrives in the meantime.
        b.pass(19_000);
        if late > 20_000 {
            b.poll(false);
            assert!(b.loading() && b.notices.is_empty());
            b.pass(late - 19_000);
        }
        enter(&b);
        b.poll(false);
        assert_eq!(b.loading(), !given_up);
        assert_eq!(b.notices.len(), usize::from(given_up));
        fakes.steps.send(Step::End(picture(false))).unwrap();
        b.wait();
        assert_eq!(b.pins().len(), 1);
    }
}

#[test]
fn files_that_load_together_do_not_end_each_others_time() {
    let mut b = Bench::new();
    let mut start = |now| {
        let request = Request {
            topmost: true,
            taken: None,
            _loading: None,
        };
        b.desk.jobs.start(request, Stage::Loading, now).unwrap()
    };
    let (first, second) = (start(0), start(1_000));
    // The first one was in time, but the second one was quicker to say so.
    for (id, at) in [(second, 30_001), (first, 29_999)] {
        let entered = Event::Entered(id, Stage::Loading, at);
        b.desk.events.0.send(entered).unwrap();
    }
    b.pass(30_001);
    b.poll(false);
    assert!(b.notices.is_empty());
    assert!(b.desk.jobs.finish(first).is_some() && b.desk.jobs.finish(second).is_some());
}
