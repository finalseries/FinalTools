use super::*;
use crate::output::{dialog::Destination, tests::Sandbox, Cancellation};
use ft_shot_core::{
    output::LocalTime,
    region::{Input, Layout, Marks, Monitor, Point, Purpose},
    settings::Format,
};
use std::{
    cell::Cell,
    rc::Rc,
    sync::{mpsc, Arc},
};

const START: Point = Point { x: -10, y: 2 };
const END: Point = Point { x: -7, y: 4 };
const SAVE: Effect = Effect::Selected(Selection::Save);
const COPY: Effect = Effect::Selected(Selection::Copy);
const TIME: LocalTime = LocalTime {
    year: 2026,
    month: 12,
    day: 20,
    hour: 9,
    minute: 30,
    second: 0,
};

fn select(purpose: Purpose) -> (Region, Effect) {
    let layout = Layout::new(vec![Monitor {
        rect: DesktopRect {
            left: -100,
            top: 0,
            right: 100,
            bottom: 100,
        },
        dpi: 144,
    }])
    .unwrap();
    let mut region = Region::new(layout, purpose);
    region.input(Input::Down(START), Marks::default());
    let effect = region.input(Input::Up(END), Marks::default());
    (region, effect)
}

fn render(rect: DesktopRect) -> Option<Arc<[u8]>> {
    assert_eq!(
        (rect.left, rect.top, rect.width(), rect.height()),
        (-10, 2, 3, 2)
    );
    Some(Arc::from([7, 19, 47, 255].repeat(6)))
}

fn unused(_: DesktopRect) -> Option<Arc<[u8]>> {
    panic!("unexpected render")
}

// The test controls the point between launch and publication without running
// a Shell dialog or borrowing the desktop. Each launch gets a fresh receiver.
struct Work {
    options: SaveOptions,
    action: Action,
    rect: DesktopRect,
    bgra: Arc<[u8]>,
    cancel: Arc<Cancellation>,
    reply: mpsc::Sender<Result<(), Error>>,
}

impl Work {
    fn write(&self) -> Result<(), Error> {
        let dest = Destination::choose(
            &self.options,
            None,
            self.action,
            TIME,
            || None,
            |_| panic!(),
        )?;
        dest.write(
            Image {
                width: self.rect.width() as u32,
                height: self.rect.height() as u32,
                bgra: &self.bgra,
            },
            &self.cancel,
            &crate::output::tests::Linked,
        )
        .map(|_| ())
    }
}

struct Job(Arc<Cancellation>, mpsc::Receiver<Result<(), Error>>);

impl Drop for Job {
    fn drop(&mut self) {
        self.0.cancel();
    }
}

impl SaveJob for Job {
    type Owner = mpsc::Sender<Work>;
    type Pixels = Arc<[u8]>;

    fn launch(
        owner: &Self::Owner,
        options: SaveOptions,
        action: Action,
        rect: DesktopRect,
        bgra: Arc<[u8]>,
    ) -> io::Result<Self> {
        let cancel = Arc::new(Cancellation::default());
        let (reply, rx) = mpsc::channel();
        owner
            .send(Work {
                options,
                action,
                rect,
                bgra,
                cancel: Arc::clone(&cancel),
                reply,
            })
            .map_err(|_| io::Error::from(io::ErrorKind::BrokenPipe))?;
        Ok(Self(cancel, rx))
    }

    fn poll(&self) -> Result<Result<(), Error>, TryRecvError> {
        self.1.try_recv()
    }
}

fn overlay(
    dir: &Sandbox,
    mode: SaveMode,
    clipboard: Option<Clipboard>,
) -> (Capture<Job>, mpsc::Receiver<Work>) {
    let (tx, rx) = mpsc::channel();
    let settings = SaveOptions {
        save_mode: mode,
        folder: dir.0.to_str().unwrap().to_owned(),
        format: Format::Png,
        quality: 85,
    };
    (Capture::new(tx, settings, clipboard), rx)
}

#[test]
fn enter_double_click_toolbar_and_direct_copy_finish_only_once() {
    let dir = Sandbox::new();
    for trigger in 0..4 {
        let (mut region, selected) = select(Purpose::Capture(if trigger == 0 {
            Selection::Copy
        } else {
            Selection::Toolbar
        }));
        let effect = match trigger {
            0 => selected,
            1 => region.input(Input::Enter, Marks::default()),
            2 => region.input(Input::DoubleClick(START), Marks::default()),
            _ => COPY,
        };
        let (mut capture, jobs) = overlay(
            &dir,
            SaveMode::Ask,
            Some(Box::new(|dib| {
                assert_eq!(dib.as_bytes().len(), 124 + 24);
                Attempt::Committed
            })),
        );
        assert_eq!(capture.handle(effect, &region, render), Update::Poll);
        assert_eq!(capture.handle(SAVE, &region, unused), Update::Ignored);
        assert_eq!(
            capture.poll(0),
            Update::Finish {
                notice: Some(Notice::Copied)
            }
        );
        assert_eq!(capture.poll(1), Update::Ignored);
        assert_eq!(capture.handle(COPY, &region, unused), Update::Ignored);
        assert!(jobs.try_recv().is_err());
    }
    assert_eq!(dir.count(), 0);
}

#[test]
fn busy_copy_can_time_out_and_retry_without_losing_the_selection() {
    let dir = Sandbox::new();
    let (region, effect) = select(Purpose::Capture(Selection::Copy));
    let before = region.rect();
    let busy = Rc::new(Cell::new(true));
    let occupied = Rc::clone(&busy);
    let (mut capture, _) = overlay(
        &dir,
        SaveMode::Ask,
        Some(Box::new(move |dib| {
            if occupied.get() {
                Attempt::Busy(dib)
            } else {
                Attempt::Committed
            }
        })),
    );
    assert_eq!(capture.handle(effect, &region, render), Update::Poll);
    assert_eq!(capture.poll(8), Update::RetryAt(18));
    assert_eq!(
        capture.poll(1008),
        Update::Recover {
            save_as: false,
            notice: Some(Notice::CopyFailed)
        }
    );
    assert_eq!(region.rect(), before);
    busy.set(false);
    assert_eq!(capture.handle(COPY, &region, render), Update::Poll);
    assert_eq!(
        capture.poll(1010),
        Update::Finish {
            notice: Some(Notice::Copied)
        }
    );
}

#[test]
fn display_change_discards_queued_copy_or_save_before_publication() {
    let dir = Sandbox::new();
    let (region, effect) = select(Purpose::Capture(Selection::Save));
    let (mut capture, jobs) = overlay(&dir, SaveMode::Automatic, None);
    assert_eq!(capture.handle(effect, &region, render), Update::Poll);
    let old = jobs.try_recv().unwrap();
    capture.invalidate();
    assert_eq!(old.write(), Err(Error::Cancelled));
    assert!(old.reply.send(Ok(())).is_err());
    assert_eq!(capture.poll(0), Update::Ignored);
    assert_eq!(dir.count(), 0);

    let calls = Rc::new(Cell::new(0));
    let counter = Rc::clone(&calls);
    let (mut capture, _) = overlay(
        &dir,
        SaveMode::Ask,
        Some(Box::new(move |dib| {
            counter.set(counter.get() + 1);
            Attempt::Busy(dib)
        })),
    );
    assert_eq!(capture.handle(COPY, &region, render), Update::Poll);
    assert_eq!(capture.poll(0), Update::RetryAt(10));
    capture.invalidate();
    assert_eq!(capture.poll(10), Update::Ignored);
    assert_eq!(calls.get(), 1);
}

#[test]
fn failed_auto_save_offers_one_off_save_as_then_retries_original_request() {
    let dir = Sandbox::new();
    let (region, effect) = select(Purpose::Capture(Selection::Save));
    let (mut capture, jobs) = overlay(&dir, SaveMode::Automatic, None);
    assert_eq!(capture.save_as(&region, unused), Update::Ignored);
    assert_eq!(capture.handle(effect, &region, render), Update::Poll);
    let first = jobs.try_recv().unwrap();
    assert_eq!(capture.poll(0), Update::Poll);
    assert_eq!(capture.handle(COPY, &region, unused), Update::Ignored);
    first
        .reply
        .send(Err(Error::Failed(SaveError::DiskFull)))
        .unwrap();
    // The worker owns the failure notice, so the overlay must not send another.
    let recover = Update::Recover {
        save_as: true,
        notice: None,
    };
    assert_eq!(capture.poll(1), recover);
    assert_eq!(capture.save_as(&region, render), Update::Poll);
    let once = jobs.try_recv().unwrap();
    assert!(matches!(once.action, Action::SaveAs));
    once.reply.send(Err(Error::Cancelled)).unwrap();
    assert_eq!(capture.poll(2), recover);
    assert_eq!(dir.count(), 0);
    assert_eq!(capture.handle(SAVE, &region, render), Update::Poll);
    let retry = jobs.try_recv().unwrap();
    assert!(matches!(retry.action, Action::Save));
    assert_eq!(retry.options, first.options);
    retry.reply.send(retry.write()).unwrap();
    assert_eq!(capture.poll(3), Update::Finish { notice: None });
    assert_eq!(capture.poll(4), Update::Ignored);
    assert_eq!(dir.count(), 1);
    let saved = image::open(dir.0.join("截圖 20261220-093000.png")).unwrap();
    assert_eq!((saved.width(), saved.height()), (3, 2));
}

#[test]
fn cancelling_a_dialog_restores_the_toolbar_and_escape_cancels_the_source() {
    let dir = Sandbox::new();
    let (mut region, effect) = select(Purpose::Capture(Selection::Save));
    let (mut capture, jobs) = overlay(&dir, SaveMode::Ask, None);
    assert_eq!(capture.handle(effect, &region, render), Update::Poll);
    jobs.try_recv()
        .unwrap()
        .reply
        .send(Err(Error::Cancelled))
        .unwrap();
    assert_eq!(
        capture.poll(0),
        Update::Recover {
            save_as: false,
            notice: None
        }
    );
    assert_eq!(capture.handle(SAVE, &region, render), Update::Poll);
    let work = jobs.try_recv().unwrap();
    let esc = region.input(Input::Escape, Marks::default());
    assert_eq!(
        capture.handle(esc, &region, unused),
        Update::Pass(Effect::Close)
    );
    assert!(work.cancel.is_cancelled());
    assert_eq!(capture.handle(esc, &region, unused), Update::Ignored);
    assert_eq!(dir.count(), 0);
}

#[test]
fn missing_adapter_and_unrelated_effects_never_render_or_claim_success() {
    let dir = Sandbox::new();
    let (mut capture, jobs) = overlay(&dir, SaveMode::Ask, None);
    for purpose in [
        Purpose::Ocr,
        Purpose::Capture(Selection::Toolbar),
        Purpose::Capture(Selection::Pin),
    ] {
        let (mut region, effect) = select(purpose);
        assert_eq!(
            capture.handle(effect, &region, unused),
            Update::Pass(effect)
        );
        let ime = Marks {
            composing: true,
            ..Marks::default()
        };
        let enter = region.input(Input::Enter, ime);
        assert_eq!(capture.handle(enter, &region, unused), Update::Ignored);
    }
    let (region, effect) = select(Purpose::Capture(Selection::Copy));
    assert_eq!(
        capture.handle(effect, &region, unused),
        Update::CopyUnavailable
    );
    assert_eq!(
        capture.handle(SAVE, &region, |_| None),
        Update::Recover {
            save_as: false,
            notice: Some(Notice::OutOfMemory)
        }
    );
    assert_eq!(
        capture.handle(SAVE, &region, |_| Some(Arc::from([0; 4]))),
        Update::Recover {
            save_as: false,
            notice: Some(Notice::CaptureFailed)
        }
    );
    assert!(jobs.try_recv().is_err());
    assert_eq!(dir.count(), 0);
}

#[test]
fn interrupted_save_workers_allow_another_attempt_without_duplicate_notices() {
    let dir = Sandbox::new();
    let (region, effect) = select(Purpose::Capture(Selection::Save));
    let (mut capture, jobs) = overlay(&dir, SaveMode::Automatic, None);
    assert_eq!(
        capture.handle(effect, &region, |_| None),
        Update::Recover {
            save_as: true,
            notice: Some(Notice::OutOfMemory)
        }
    );
    assert_eq!(capture.handle(SAVE, &region, render), Update::Poll);
    assert!(capture.busy());
    drop(jobs.try_recv().unwrap());
    let failed = Update::Recover {
        save_as: true,
        notice: Some(Notice::SaveFailed {
            reason: SaveError::Write,
        }),
    };
    assert_eq!(capture.poll(0), failed);
    assert!(!capture.busy());
    assert_eq!(capture.poll(1), Update::Ignored);
    drop(jobs);
    assert_eq!(capture.handle(SAVE, &region, render), failed);
    assert!(!capture.busy());
    assert_eq!(dir.count(), 0);
}

#[test]
fn a_cleared_clipboard_keeps_the_source_for_another_copy() {
    let dir = Sandbox::new();
    let (region, effect) = select(Purpose::Capture(Selection::Copy));
    let before = region.rect();
    let calls = Rc::new(Cell::new(0));
    let counter = Rc::clone(&calls);
    let (mut capture, _) = overlay(
        &dir,
        SaveMode::Ask,
        Some(Box::new(move |_| {
            counter.set(counter.get() + 1);
            if counter.get() == 1 {
                Attempt::Cleared
            } else {
                Attempt::Committed
            }
        })),
    );
    assert_eq!(capture.handle(effect, &region, render), Update::Poll);
    assert_eq!(
        capture.poll(0),
        Update::Recover {
            save_as: false,
            notice: Some(Notice::CopyFailedCleared)
        }
    );
    // Only the user can start another copy.
    assert_eq!(capture.poll(10), Update::Ignored);
    assert_eq!((calls.get(), region.rect()), (1, before));
    assert_eq!(capture.handle(COPY, &region, render), Update::Poll);
    assert_eq!(
        capture.poll(20),
        Update::Finish {
            notice: Some(Notice::Copied)
        }
    );
}
