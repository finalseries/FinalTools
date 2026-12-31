use super::*;
use crate::ocr::{
    engine::{Engine, Failure, Installed, Picture, Stop},
    fake::{Fake, Outcome},
    pins::Entries,
};
use ft_screenshot::{output::copy::Attempt, pin::PinImage};
use ft_shot_core::{ocr::TIMEOUT, settings::Context};
use std::{
    sync::{atomic::Ordering, Arc, Mutex, MutexGuard},
    time::{Duration, Instant},
};

/// Coordinates as colours, on the screens of this computer: `finished`
/// compares with those. Nothing is read from them.
struct Pattern;

fn color(p: Point) -> [u8; 4] {
    [
        (p.x >> 8) as u8 ^ (p.y >> 4) as u8,
        p.y as u8,
        p.x as u8,
        255,
    ]
}

impl Background for Pattern {
    fn pixel(&self, p: Point) -> Option<[u8; 4]> {
        Some(color(p))
    }
    fn screens(&self) -> impl Iterator<Item = (DesktopRect, &[u8])> {
        std::iter::empty()
    }
    fn copy_rect(&self, rect: DesktopRect) -> Result<capture::Shot, Notice> {
        let rows = rect.top..rect.bottom;
        let points = rows.flat_map(|y| (rect.left..rect.right).map(move |x| Point { x, y }));
        Ok(capture::Shot {
            rect,
            bgra: points.flat_map(color).collect(),
        })
    }
}

/// Keeps what it was given.
struct Keeper(Fake, Mutex<Vec<(u32, u32, Vec<u8>)>>);

impl Engine for Keeper {
    fn installed(&self) -> Option<Installed> {
        self.0.installed()
    }
    fn recognize(
        &self,
        tag: &str,
        p: Picture,
        stop: &Arc<Stop>,
    ) -> Result<ft_shot_core::ocr::Page, Failure> {
        let (width, height) = p.size();
        let seen = (width, height, p.bgra().to_vec());
        self.1.lock().unwrap().push(seen);
        self.0.recognize(tag, p, stop)
    }
}

/// The part of the main loop that runs a capture.
struct Desk {
    engine: Arc<Keeper>,
    entries: Entries,
    board: PinBoard,
    overlay: Option<Overlay<Pattern>>,
    notices: Vec<Notice>,
    late: u64,
    _guard: MutexGuard<'static, ()>,
}

const TEXT: Outcome = Outcome::Text("文字");

fn fake(outcome: Outcome) -> Fake {
    Fake {
        outcome,
        ..Fake::default()
    }
}

impl Desk {
    fn new(engine: Fake) -> Self {
        let guard = (crate::pin_window::NATIVE_TEST.lock()).unwrap_or_else(|e| e.into_inner());
        let engine = Arc::new(Keeper(engine, Mutex::default()));
        let commit = Box::new(|_: &[u16]| -> Attempt<()> { panic!("clipboard") });
        let entries = Entries::new(engine.clone(), commit, HWND::default()).patient();
        let mut board = PinBoard::default();
        board.set_menu_provider(entries.provider());
        Self {
            engine,
            entries,
            board,
            overlay: None,
            notices: Vec::new(),
            late: 0,
            _guard: guard,
        }
    }

    /// An ordinary capture with a selection and its toolbar.
    fn capture(&mut self) -> DesktopRect {
        let settings = Settings::defaults(&Context {
            pictures: r"C:\Pictures",
            videos: r"C:\Videos",
            installed: &|_| true,
        });
        self.overlay = Some(Overlay::new(
            snapshot().unwrap(),
            Purpose::Capture(Selection::Toolbar),
            Pattern,
            HWND::default(),
            &settings,
            AnnotatePrefs::default(),
        ));
        let r = self.drag();
        assert!(self.overlay().toolbar.get().is_some());
        r
    }

    fn open(&mut self, selection: Selection) -> bool {
        let mut settings = Settings::defaults(&Context {
            pictures: r"C:\Pictures",
            videos: r"C:\Videos",
            installed: &|_| true,
        });
        settings.selection = selection;
        let notices = &mut self.notices;
        let mut notify = |n| notices.push(n);
        if !self.entries.begin_capture(&mut notify) {
            return false;
        }
        self.overlay = Some(Overlay::new(
            snapshot().unwrap(),
            Purpose::Ocr,
            Pattern,
            HWND::default(),
            &settings,
            AnnotatePrefs::default(),
        ));
        true
    }

    fn overlay(&self) -> &Overlay<Pattern> {
        self.overlay.as_ref().unwrap()
    }

    fn turn(&mut self) {
        let now = crate::now() + self.late;
        let notices = &mut self.notices;
        let mut notify = |n| notices.push(n);
        if let Some(overlay) = &self.overlay {
            let mut output = Output::default();
            let mut result = overlay.finished(false, &mut output, &mut self.board, &mut [0; 16]);
            if result == Ok(false) && !overlay.paused() {
                result = self.entries.capture(overlay, now, &mut notify);
            }
            if result != Ok(false) {
                self.overlay = None;
                self.entries.end_capture();
                if let Err(notice) = result {
                    notify(notice);
                }
            }
        }
        self.entries.poll(&self.board, now, &mut notify);
    }

    fn until(&mut self, mut done: impl FnMut(&Self) -> bool) {
        let start = Instant::now();
        while !done(self) {
            assert!(start.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(1));
            self.turn();
        }
    }

    fn state(&self) -> (bool, u32) {
        let state = self.entries.merge_state(State::default());
        (state.recognizing, state.results)
    }

    fn calls(&self) -> usize {
        self.engine.0.calls.load(Ordering::Relaxed)
    }

    /// Inside the first screen, wherever that is.
    fn area(&self) -> DesktopRect {
        let region = self.overlay().region.borrow();
        let DesktopRect { left, top, .. } = region.layout().monitors()[0].rect;
        DesktopRect {
            left: left + 60,
            top: top + 80,
            right: left + 180,
            bottom: top + 140,
        }
    }

    fn drag(&self) -> DesktopRect {
        let r = self.area();
        self.overlay().input(Input::Down(Point {
            x: r.left,
            y: r.top,
        }));
        let end = Point {
            x: r.right,
            y: r.bottom,
        };
        self.overlay().input(Input::Move(end));
        // Nothing changes at the release, and it still counts.
        assert!(!self.overlay().recognizing());
        self.overlay().input(Input::Up(end));
        r
    }
}

#[test]
fn every_way_to_select_starts_at_once_with_the_frozen_pixels() {
    use ft_shot_core::region::{Kind, TopLevel};
    for way in ["drag", "click", "ctrl-a"] {
        let mut d = Desk::new(fake(Outcome::Never));
        assert!(d.open(Selection::Toolbar));
        let mut r = d.area();
        let inside = Point {
            x: r.left + 9,
            y: r.top + 9,
        };
        match way {
            "drag" => r = d.drag(),
            "click" => {
                let window = TopLevel {
                    frame: r,
                    kind: Kind::Window { maximized: false },
                };
                let overlay = d.overlay.as_mut().unwrap();
                overlay.detect_windows(&[window]).unwrap();
                overlay.input(Input::Down(inside));
                overlay.input(Input::Up(inside));
            }
            _ => {
                r = d.overlay().region.borrow().layout().monitors()[0].rect;
                d.overlay().input(Input::SelectAll(inside));
            }
        }
        assert!(d.overlay().recognizing(), "{way}");
        assert_eq!(d.overlay().region.borrow().rect(), Some(r), "{way}");
        d.until(|d| d.calls() == 1);
        let expected = Pattern.copy_rect(r).unwrap().bgra;
        let seen = std::mem::take(&mut *d.engine.1.lock().unwrap());
        assert!(
            seen == [(r.width() as u32, r.height() as u32, expected)],
            "{way}"
        );
        d.turn();
        assert_eq!((d.calls(), d.state()), (1, (true, 0)), "{way}");
        assert!(d.notices.is_empty());
    }
}

/// SC-REQ-805, whatever "确认选区后的动作" says.
#[test]
fn the_selection_is_locked_and_no_key_copies() {
    for action in [
        Selection::Toolbar,
        Selection::Copy,
        Selection::Save,
        Selection::Pin,
    ] {
        let mut d = Desk::new(fake(Outcome::Never));
        d.open(action);
        let o = d.overlay();
        o.pick.borrow_mut().commit = Some(Box::new(|_| panic!("colour")));
        o.point_at(Some(Point { x: 1, y: 1 }));
        o.update_loupe().unwrap();
        assert!(!o.pick_color(false, false));
        let r = d.drag();
        d.turn();
        let o = d.overlay();
        let middle = Point {
            x: r.left + 40,
            y: r.top + 30,
        };
        let outside = Point {
            x: r.right + 90,
            y: r.bottom + 90,
        };
        for start in [middle, outside] {
            o.input(Input::Down(start));
            o.input(Input::Move(Point {
                x: start.x + 25,
                y: start.y + 25,
            }));
            o.input(Input::Up(outside));
        }
        o.input(Input::DoubleClick(middle));
        o.input(Input::SelectAll(middle));
        for key in [VK_RETURN, VK_LEFT, VK_DOWN, VK_Z] {
            o.key(key, key == VK_Z, false);
        }
        assert!(!o.pick_color(false, false) && !o.picking());
        assert!(!o.allows_loupe());
        assert_eq!(o.region.borrow().rect(), Some(r));
        assert!(o.pending.get().is_none() && o.toolbar.get().is_none());
        assert!(!o.annotate.borrow().marks().tool_selected);
        d.turn();
        assert!(d.overlay().recognizing() && d.board.visible_content_rects().is_empty());
        d.until(|d| d.calls() == 1);
        assert!(d.notices.is_empty());
    }
}

#[test]
fn text_opens_a_result_that_takes_over_from_the_overlay() {
    let mut d = Desk::new(fake(TEXT));
    d.open(Selection::Copy);
    d.overlay.as_mut().unwrap().trigger = HWND(0x1234 as *mut _);
    let r = d.drag();
    let origin = d.overlay().origin();
    let middle = Point {
        x: r.left + 60,
        y: r.top + 30,
    };
    assert_eq!(origin.center, middle);
    assert_eq!(origin.back, HWND(0x1234 as *mut _));
    d.until(|d| d.overlay.is_none());
    assert_eq!(d.state(), (false, 1));
    // Another one gets a window of its own.
    d.open(Selection::Copy);
    d.drag();
    d.until(|d| d.overlay.is_none());
    assert_eq!(d.state(), (false, 2));
    assert!(d.notices.is_empty());
}

#[test]
fn no_text_closes_the_capture_with_a_notice() {
    let mut d = Desk::new(fake(Outcome::Text("")));
    d.open(Selection::Toolbar);
    d.drag();
    d.until(|d| d.overlay.is_none());
    assert_eq!(d.state(), (false, 0));
    assert_eq!(d.notices, [Notice::OcrNoText]);
}

#[test]
fn what_can_be_tried_again_returns_to_no_selection() {
    let small = Fake {
        max: 119,
        ..Fake::default()
    };
    for (engine, late, notice) in [
        (small, 0, Notice::OcrTooLarge { max: 119 }),
        (fake(Outcome::Fail(Failure::Failed)), 0, Notice::OcrFailed),
        (fake(Outcome::Fail(Failure::Memory)), 0, Notice::OutOfMemory),
        (fake(Outcome::Never), TIMEOUT + 250, Notice::OcrTimeout),
    ] {
        let mut d = Desk::new(engine);
        let large = matches!(notice, Notice::OcrTooLarge { .. });
        d.open(Selection::Toolbar);
        for tries in 1..=2 {
            d.late = 0;
            d.drag();
            d.turn();
            if late != 0 {
                // On a busy computer its thread may not have come so far yet.
                d.until(|d| d.calls() == tries);
            }
            d.late = late;
            d.until(|d| d.notices.len() == tries);
            assert_eq!(d.notices[tries - 1], notice);
            assert_eq!(d.state(), (false, 0));
            let o = d.overlay();
            assert_eq!(o.region.borrow().rect(), None);
            assert!(!o.recognizing() && o.region.borrow().aiming(Marks::default()));
            assert_eq!(d.calls(), if large { 0 } else { tries });
        }
        d.overlay().input(Input::Escape);
        d.turn();
        assert!(d.overlay.is_none());
        assert_eq!(d.notices.len(), 2);
    }
}

#[test]
fn escape_and_a_display_change_cancel_for_good() {
    for change in [false, true] {
        let mut d = Desk::new(Fake {
            delay: Duration::from_millis(150),
            ..fake(TEXT)
        });
        d.open(Selection::Toolbar);
        d.drag();
        d.until(|d| d.calls() == 1);
        if change {
            let mut monitors = snapshot().unwrap().monitors().to_vec();
            // The same layout first. A new refresh rate is no reason to stop.
            d.overlay().check_layout.set(true);
            d.turn();
            assert!(d.overlay().recognizing());
            monitors[0].dpi += 24;
            let region = &d.overlay().region;
            region.replace(Region::new(Layout::new(monitors).unwrap(), Purpose::Ocr));
            d.overlay().check_layout.set(true);
        } else {
            d.overlay().key(VK_ESCAPE, false, false);
        }
        d.turn();
        assert!(d.overlay.is_none());
        assert_eq!(d.state(), (false, 0));
        let until = Instant::now() + Duration::from_millis(400);
        d.until(|_| Instant::now() > until);
        assert_eq!(d.state(), (false, 0));
        let changed = Notice::DisplayChanged {
            discarded_marks: false,
        };
        assert_eq!(d.notices, if change { vec![changed] } else { vec![] });
    }
}

/// Such as a prompt for administrator rights.
#[test]
fn another_desktop_holds_back_the_start_and_the_result() {
    let mut d = Desk::new(fake(TEXT));
    d.open(Selection::Toolbar);
    let r = d.drag();
    d.overlay().away.set(true);
    let turns = |d: &mut Desk| {
        let until = Instant::now() + Duration::from_millis(100);
        d.until(|_| Instant::now() > until);
    };
    turns(&mut d);
    assert_eq!((d.calls(), d.state()), (0, (false, 0)));
    d.overlay().away.set(false);
    d.turn();
    d.overlay().away.set(true);
    d.until(|d| d.state() == (false, 0) && d.calls() == 1);
    turns(&mut d);
    assert_eq!(d.state(), (false, 0));
    assert_eq!(d.overlay().region.borrow().rect(), Some(r));
    d.overlay().away.set(false);
    d.turn();
    assert!(d.overlay.is_none() && d.notices.is_empty());
    assert_eq!(d.state(), (false, 1));
}

#[test]
fn without_a_language_there_is_no_capture() {
    for (tags, notice) in [
        (Some(&[][..]), Notice::OcrNoLanguage),
        (None, Notice::OcrUnavailable),
    ] {
        let mut d = Desk::new(Fake {
            tags,
            preferred: None,
            ..Fake::default()
        });
        assert!(!d.open(Selection::Toolbar));
        assert_eq!(d.notices, [notice]);
    }
}

#[test]
fn a_pin_that_ends_during_a_capture_still_gets_its_result() {
    let mut d = Desk::new(fake(TEXT));
    let image = PinImage::from_vec(2, 2, vec![255; 16]).unwrap();
    let id = d.board.create_centered(image, None, true).unwrap();
    d.open(Selection::Toolbar);
    d.entries.provider().selected(id, 1);
    d.until(|d| d.state() == (false, 1));
    assert!(d.overlay.is_some());
    d.entries.provider().selected(id, 1);
    d.drag();
    d.until(|d| d.state() == (false, 3));
    assert!(d.overlay.is_none() && d.notices.is_empty());
}

fn monitor(left: i32, top: i32, dpi: u32) -> Monitor {
    Monitor {
        rect: DesktopRect {
            left,
            top,
            right: left + 1000,
            bottom: top + 800,
        },
        dpi,
    }
}

#[test]
fn the_hint_is_beside_the_selection_and_clear_of_the_dimensions() {
    for dpi in [96, 120, 144, 192] {
        let screen = monitor(-1000, -40, dpi);
        let below = Monitor {
            rect: DesktopRect {
                top: 760,
                bottom: 1560,
                ..screen.rect
            },
            dpi: 96,
        };
        let layout = Layout::new(vec![screen, monitor(0, 0, 96), below]).unwrap();
        let s = screen.rect;
        let rect = |left, top, right, bottom| DesktopRect {
            left: s.left + left,
            top: s.top + top,
            right: s.left + right,
            bottom: s.top + bottom,
        };
        for (r, place) in [
            (rect(100, 200, 300, 400), "below"),
            (rect(100, 0, 300, 5), "below"),
            (rect(995, 200, 1000, 201), "below"),
            (rect(100, 200, 300, 800), "inside"),
            (rect(100, 200, 1500, 900), "inside"),
            (rect(0, 0, 1000, 800), "inside"),
            (rect(100, 790, 300, 800), "above"),
            (rect(0, 799, 1, 800), "above"),
        ] {
            let label = frame::dimensions(&layout, r).unwrap();
            let hint = frame::hint(&layout, r).unwrap();
            assert_eq!(hint.monitor, screen);
            assert_eq!(hint.rect.intersection(s), Some(hint.rect));
            assert_eq!(hint.rect.intersection(label.rect), None, "{dpi} {r:?}");
            let actual = match hint.rect {
                h if h.top == r.bottom.max(label.rect.bottom) => "below",
                h if h.bottom == s.bottom => "inside",
                h if h.bottom == label.rect.top => "above",
                _ => "elsewhere",
            };
            assert_eq!(actual, place, "{dpi} {r:?}");
        }
    }
}

#[test]
fn the_hint_is_drawn_whole_and_leaves_nothing_behind() {
    let _guard = (crate::pin_window::NATIVE_TEST.lock()).unwrap_or_else(|e| e.into_inner());
    for dpi in [96, 144, 192] {
        let m = monitor(0, 0, dpi);
        let layout = Layout::new(vec![m]).unwrap();
        let src = [44, 80, 160, 255].repeat(800_000);
        let mut frame = Frame::new(m, &src).unwrap();
        let pixels = |frame: &Frame| unsafe {
            let mut info = BITMAPINFO::default();
            info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
            (info.bmiHeader.biWidth, info.bmiHeader.biHeight) = (1000, -800);
            (info.bmiHeader.biPlanes, info.bmiHeader.biBitCount) = (1, 32);
            let mut bits = std::ptr::null_mut();
            let bitmap = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0);
            let bitmap = windows::core::Owned::new(bitmap.unwrap());
            let dc = CreateCompatibleDC(None);
            let old = SelectObject(dc, (*bitmap).into());
            assert!(frame.present(dc, frame::local(m.rect, m.rect)));
            assert!(GdiFlush().as_bool());
            // SAFETY: 1000 × 800 pixels of four bytes, alive until the end of this block.
            let out = std::slice::from_raw_parts(bits.cast::<[u8; 4]>(), 800_000);
            let out: Vec<_> = out.iter().map(|[b, g, r, _]| [*b, *g, *r]).collect();
            SelectObject(dc, old);
            let _ = DeleteDC(dc);
            out
        };
        let untouched = pixels(&frame);
        for bottom in [400, 800] {
            let r = DesktopRect {
                left: 100,
                top: 200,
                right: 300,
                bottom,
            };
            let mut draw = |old, new, outline| {
                let area = frame.render(&src, &layout, old, new, None, outline);
                (area.unwrap().unwrap(), pixels(&frame))
            };
            let (_, plain) = draw(None, Some(r), Outline::Locked);
            let hint = frame::hint(&layout, r).unwrap().rect;
            let (area, shown) = draw(Some(r), Some(r), Outline::Recognizing);
            assert!(area.left <= hint.left && area.right >= hint.right);
            assert!(area.top <= hint.top && area.bottom >= hint.bottom);
            let margin = frame::px(dpi, 6);
            let mut text = 0;
            for (i, (now, before)) in shown.iter().zip(&plain).enumerate() {
                let (x, y) = (i as i32 % 1000, i as i32 / 1000);
                if !hint.contains(Point { x, y }) {
                    assert_eq!(now, before, "{dpi} {x} {y}");
                } else if now.iter().all(|c| *c > 150) {
                    text += 1;
                    // Room on both sides, so no character is cut off.
                    assert!((hint.left + margin..hint.right - margin).contains(&x));
                }
            }
            assert!(text > 100);
            let (_, again) = draw(Some(r), Some(r), Outline::Locked);
            assert!(again == plain);
            draw(Some(r), Some(r), Outline::Recognizing);
            let (_, gone) = draw(Some(r), None, Outline::Candidate);
            assert!(gone == untouched, "{dpi}");
        }
    }
}

/// What a redaction covers must not come back as text.
#[test]
fn the_toolbar_recognizes_the_picture_with_its_marks() {
    use ft_shot_core::annotate::Tool;
    let mut d = Desk::new(fake(TEXT));
    let r = d.capture();
    let o = d.overlay();
    o.annotate.borrow_mut().set_tool(Some(Tool::Mosaic));
    o.input(Input::Down(Point {
        x: r.left + 10,
        y: r.top + 10,
    }));
    o.input(Input::Up(Point {
        x: r.right - 10,
        y: r.bottom - 10,
    }));
    let expected = o.flatten(r).unwrap().bgra;
    assert!(expected != Pattern.copy_rect(r).unwrap().bgra);
    // The marks end with the capture, so this asks first.
    o.queue(Button::Recognize);
    d.turn();
    let o = d.overlay();
    assert!(!o.recognizing() && o.dialog_open());
    let confirm = o.confirm_hwnd().unwrap();
    unsafe { SendMessageW(confirm, WM_COMMAND, Some(WPARAM(101)), None) };
    d.until(|d| d.overlay.is_none());
    assert_eq!(d.state(), (false, 1));
    assert_eq!(d.calls(), 1);
    assert!(d.engine.1.lock().unwrap()[0].2 == expected);
    assert!(d.notices.is_empty());
}

#[test]
fn a_toolbar_recognition_that_ends_without_text_goes_back_to_the_marks() {
    for (engine, notice) in [
        (fake(Outcome::Text("")), Some(Notice::OcrNoText)),
        (
            fake(Outcome::Fail(Failure::Failed)),
            Some(Notice::OcrFailed),
        ),
        (
            Fake {
                tags: Some(&[]),
                preferred: None,
                ..Fake::default()
            },
            Some(Notice::OcrNoLanguage),
        ),
        (fake(Outcome::Never), None),
    ] {
        let mut d = Desk::new(engine);
        let r = d.capture();
        let bar = d.overlay().toolbar.get();
        d.overlay().queue(Button::Recognize);
        d.turn();
        if notice.is_none() {
            // Nothing else works until it ends, and Escape ends only this.
            d.until(|d| d.calls() == 1);
            let o = d.overlay();
            assert!(o.recognizing() && o.toolbar.get().is_none());
            o.key(VK_RETURN, false, false);
            o.input(Input::SelectAll(Point {
                x: r.left,
                y: r.top,
            }));
            assert!(o.pending.get().is_none());
            o.dismiss();
        }
        d.until(|d| !d.overlay().recognizing());
        d.turn();
        assert_eq!(d.notices, Vec::from_iter(notice));
        assert_eq!(d.state(), (false, 0));
        let o = d.overlay();
        assert_eq!(o.region.borrow().rect(), Some(r));
        assert_eq!(o.toolbar.get(), bar);
        o.dismiss();
        assert!(o.close.get());
    }
}
