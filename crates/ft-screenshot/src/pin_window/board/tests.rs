use super::*;
use crate::pin_window::{window::FAIL_UPLOAD, NATIVE_TEST};
use ft_screenshot::output::copy::Attempt;
use ft_shot_core::{
    pin::{DisplayMonitor, WheelMode},
    region::Point,
    settings::{Format, SaveMode},
    wire::{Kind, Made, Out, ProgramName, SaveOptions},
};
use std::{
    cell::Cell,
    fs,
    path::PathBuf,
    sync::mpsc::{self, Receiver},
    time::{Duration, Instant},
};
use windows::Win32::{
    Foundation::{RECT, WPARAM},
    System::Threading::{GetCurrentProcess, GetGuiResources, GR_GDIOBJECTS},
    UI::{
        Input::{Ime::ImmDisableIME, KeyboardAndMouse::*},
        WindowsAndMessaging::*,
    },
};

struct Sandbox(PathBuf);

impl Drop for Sandbox {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

fn of(kind: Kind, program: &str) -> Taken {
    Taken {
        kind,
        program: Some(ProgramName(program.into())),
    }
}

fn context_id(rx: &Receiver<FromHelper>) -> u64 {
    let FromHelper::RequestSaveContext { id } = receive(rx) else {
        panic!("missing fresh context request")
    };
    id
}

#[test]
fn fresh_save_settings_and_original_png() {
    let (_guard, mut b, rx) = setup();
    let path = std::env::temp_dir().join(format!("ft-board-{}-{}", std::process::id(), now()));
    fs::create_dir(&path).unwrap();
    let dir = Sandbox(path);
    let bad = dir.0.join("not-a-directory");
    fs::write(&bad, b"keep").unwrap();
    let bgra: Vec<_> = (0..400 * 300)
        .flat_map(|i| [i as u8, (i / 400) as u8, 31, 255])
        .collect();
    let id = b
        .create_centered(
            PinImage::from_vec(400, 300, bgra.clone()).unwrap(),
            None,
            true,
        )
        .unwrap();
    let other = b.create_centered(image(20, 20), None, false).unwrap();
    zoom_and_fade(&mut b, id);
    let before = *b.pins.get(id).unwrap();
    for (folder, fails) in [(&bad, true), (&dir.0, false)] {
        command(&mut b, id, Command::Save);
        command(&mut b, id, Command::Save);
        save::receive(
            context_id(&rx),
            None,
            Some(SaveOptions {
                save_mode: SaveMode::Automatic,
                folder: folder.to_str().unwrap().to_owned(),
                format: Format::Png,
                quality: 85,
            }),
        );
        let result = receive(&rx);
        if fails {
            assert!(matches!(
                result,
                FromHelper::Notice(Notice::SaveFailed { .. })
            ));
        } else {
            assert!(matches!(result, FromHelper::Saved { .. }));
        }
        let start = Instant::now();
        while b.entries[&id].save.is_some() {
            assert!(start.elapsed() < Duration::from_secs(5));
            b.tick(now());
        }
        // Whether the save worked or not (SC-REQ-412).
        for pin in [id, other] {
            let options = b.entries[&pin].window.menu_options();
            assert!(options.enabled(Command::SaveAs));
        }
        assert_eq!(b.pins.get(id), Some(&before));
    }
    let path = fs::read_dir(&dir.0)
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|p| p != &bad)
        .unwrap();
    let decoded = image::open(path).unwrap().into_rgba8();
    assert_eq!(decoded.dimensions(), (400, 300));
    assert!(decoded
        .pixels()
        .zip(bgra.as_chunks::<4>().0)
        .all(|(p, x)| p.0 == [x[2], x[1], x[0], 255]));
    assert_eq!(fs::read(&bad).unwrap(), b"keep");
    assert!(rx.try_recv().is_err());
}

#[test]
fn extension_and_copy_use_original_alpha_and_retry_clock() {
    struct Extra(Rc<Cell<Option<(PinId, u32)>>>);
    impl MenuProvider for Extra {
        fn items(&self, _: PinId) -> &'static [MenuExtension] {
            const OCR: ft_common::lang::Text = ft_common::lang::Text::same("识别文字");
            &[MenuExtension {
                id: 8192,
                label: OCR,
                enabled: true,
            }]
        }
        fn selected(&mut self, id: PinId, cmd: u32) {
            self.0.set(Some((id, cmd)));
        }
    }
    let (_guard, mut b, rx) = setup();
    let id = b.create_centered(image(32, 32), None, false).unwrap();
    assert!(!b.entries[&id].window.menu_options().copy_available);
    command(&mut b, id, Command::Copy);
    b.tick(1);
    assert!(rx.try_recv().is_err());
    let selected = Rc::new(Cell::new(None));
    b.set_menu_provider(Box::new(Extra(selected.clone())));
    let pixels: Arc<[u8]> = [7, 9, 11, 0, 8, 2, 5, 90].repeat(16 * 32).into();
    let calls = Rc::new(Cell::new(0));
    b.clipboard = Some(Box::new({
        let expected = pixels.clone();
        let n = calls.clone();
        move |dib| {
            assert_eq!(DibV5::FORMAT, 17);
            assert_eq!(&dib.as_bytes()[124..], &*expected);
            n.set(n.get() + 1);
            match n.get() {
                2 => Attempt::Committed,
                3 => Attempt::OutOfMemory,
                _ => Attempt::Busy(dib),
            }
        }
    }));
    let id = b
        .create_centered(
            PinImage::from_arc(32, 32, pixels.clone()).unwrap(),
            None,
            true,
        )
        .unwrap();
    zoom_and_fade(&mut b, id);
    let before = *b.pins.get(id).unwrap();
    command(&mut b, id, Command::Extension(8192));
    assert_eq!(selected.get(), Some((id, 8192)));
    let (data, w, h, r) = b.pin_image(id).unwrap();
    assert!(Arc::ptr_eq(&data, &pixels));
    assert_eq!((w, h, r), (32, 32, before.content_rect()));
    command(&mut b, id, Command::Copy);
    b.tick(100);
    b.tick(109);
    assert_eq!(calls.get(), 1);
    b.tick(110);
    assert_eq!(receive(&rx), FromHelper::Notice(Notice::Copied));
    command(&mut b, id, Command::Copy);
    b.tick(200);
    assert_eq!(receive(&rx), FromHelper::Notice(Notice::OutOfMemory));
    command(&mut b, id, Command::Copy);
    b.tick(300);
    b.tick(1300);
    assert_eq!(receive(&rx), FromHelper::Notice(Notice::CopyFailed));
    assert_eq!(b.pins.get(id), Some(&before));
    command(&mut b, id, Command::Copy);
    b.tick(1400);
    command(&mut b, id, Command::Close);
    b.tick(1410);
    assert_eq!(calls.get(), 5);
    assert!(rx.try_recv().is_err());
}

#[test]
fn confirm_cancels_context_wait_and_pending_copy() {
    let (_guard, mut b, rx) = setup();
    b.clipboard = Some(Box::new(Attempt::Busy));
    let id = b.create_centered(image(40, 30), None, true).unwrap();
    let pixels = Arc::downgrade(&b.pin_image(id).unwrap().0);
    command(&mut b, id, Command::Copy);
    command(&mut b, id, Command::Save);
    let request = context_id(&rx);
    b.tick(0);
    assert!(b.entries[&id].copy.is_some());
    b.handle_run(Action::ClosePins, 0, false);
    answer(&mut b, confirm::CLOSE_ALL);
    let start = Instant::now();
    while pixels.strong_count() != 0 {
        assert!(start.elapsed() < Duration::from_secs(1));
        std::thread::sleep(Duration::from_millis(5));
    }
    save::receive(request, None, None);
    b.tick(2000);
    assert!(rx.try_recv().is_err());
    assert!(b.entries.is_empty());
}

#[test]
fn failed_capture_pin_preserves_hidden_sources_and_retry_is_pixel_exact() {
    let (_guard, mut board, rx) = setup();
    let area = monitor_work_at_cursor().unwrap();
    let rect = DesktopRect {
        left: area.left + 10,
        top: area.top + 10,
        right: area.left + 210,
        bottom: area.top + 160,
    };
    let pixels: Vec<_> = (0..150u8)
        .flat_map(|y| (0..200u8).flat_map(move |x| [x, y, x ^ y, 255]))
        .collect();
    let shot = || Shot {
        rect,
        bgra: pixels.clone(),
    };
    let first = board
        .create_from_shot(shot(), of(Kind::Shot, ""), true)
        .unwrap();
    let old = board.entries[&first].window.hwnd();
    let hidden = board.hide_visible_for_capture();
    assert_eq!(hidden, [first]);
    FAIL_UPLOAD.set(true);
    assert_eq!(
        board.create_from_shot(shot(), of(Kind::Shot, ""), false),
        Err(Notice::OutOfMemory)
    );
    assert_eq!(receive(&rx), FromHelper::Notice(Notice::OutOfMemory));
    assert_eq!(board.entries.len(), 1);
    assert!(!unsafe { IsWindowVisible(old) }.as_bool());
    let id = board
        .create_from_shot(shot(), of(Kind::Shot, ""), false)
        .unwrap();
    board.restore_after_capture(&hidden);
    let view = board.pins.get(id).unwrap();
    assert_eq!(
        (view.scale, view.opacity_percent, view.topmost),
        (1., 100, false)
    );
    let (image, width, height, content) = board.pin_image(id).unwrap();
    assert_eq!((width, height, content), (200, 150, rect));
    assert!(image.as_ref() == pixels);
    assert!(board.pins.get(first).unwrap().topmost);
    assert!(unsafe { IsWindowVisible(old) }.as_bool());
    assert_eq!(
        board.merge_state(State::default()),
        State {
            pins: 2,
            ..State::default()
        }
    );
    assert!(rx.try_recv().is_err());
}

#[test]
fn fifty_full_hd_pins_and_failed_upload() {
    // Windows' Chinese input method keeps a device context as the focus changes, also for a bare window. None on this
    // thread, before its first window: what is counted below is the pins' own.
    assert!(unsafe { ImmDisableIME(0) }.as_bool());
    let (_guard, mut b, rx) = setup();
    let gdi = || unsafe { GetGuiResources(GetCurrentProcess(), GR_GDIOBJECTS) };
    // Warm class registration and native controls before measuring.
    b.create_centered(image(16, 16), None, false).unwrap();
    b.handle_run(Action::ClosePins, 0, false);
    answer(&mut b, confirm::CLOSE_ALL);
    let baseline = gdi();
    let mut slowest = Duration::ZERO;
    let start = Instant::now();
    let originals: Vec<_> = (0..50).map(|_| image(1920, 1080)).collect();
    let prepare = start.elapsed();
    let start = Instant::now();
    for original in originals {
        let t = Instant::now();
        b.create_centered(original, None, false).unwrap();
        slowest = slowest.max(t.elapsed());
    }
    let elapsed = start.elapsed();
    let before = b.visible_content_rects();
    assert_eq!(before.len(), 50);
    FAIL_UPLOAD.set(true);
    assert_eq!(
        b.create_centered(image(1920, 1080), None, true),
        Err(Notice::OutOfMemory)
    );
    assert_eq!(receive(&rx), FromHelper::Notice(Notice::OutOfMemory));
    assert_eq!(b.visible_content_rects(), before);
    assert_eq!(b.entries.len(), 50);
    let live = gdi();
    b.handle_run(Action::ClosePins, 0, false);
    let start = Instant::now();
    answer(&mut b, confirm::CLOSE_ALL);
    let close = start.elapsed();
    let after = gdi();
    eprintln!("50 full HD PinBoard windows: prepare {prepare:?}, create {elapsed:?}, slowest {slowest:?}, close {close:?}, GDI {baseline} -> {live} -> {after}");
    assert_eq!((live, after), (baseline, baseline));
    assert!(close < Duration::from_secs(1));
    assert!(slowest < Duration::from_millis(500));
    assert!(before
        .iter()
        .all(|(h, _)| !unsafe { IsWindow(Some(*h)) }.as_bool()));
    assert!(b.entries.is_empty());
}

fn setup() -> (
    std::sync::MutexGuard<'static, ()>,
    PinBoard,
    Receiver<FromHelper>,
) {
    let guard = NATIVE_TEST.lock().unwrap_or_else(|e| e.into_inner());
    let (tx, rx) = mpsc::channel();
    let board = PinBoard {
        reports: Some(tx),
        ..Default::default()
    };
    (guard, board, rx)
}

fn image(w: u32, h: u32) -> PinImage {
    PinImage::from_vec(w, h, vec![255; (w * h * 4) as usize]).unwrap()
}

fn command(board: &mut PinBoard, id: PinId, cmd: Command) {
    let options = board.entries[&id].window.menu_options();
    board
        .inputs
        .borrow_mut()
        .push_back((id, PinInput::Command(cmd, options)));
    board.drain_inputs();
}

fn zoom_and_fade(board: &mut PinBoard, id: PinId) {
    let v = board.pins.get(id).unwrap();
    let cursor = Point {
        x: v.left,
        y: v.top,
    };
    for (mode, delta) in [(WheelMode::Zoom, 240), (WheelMode::Opacity, -360)] {
        board.inputs.borrow_mut().push_back((
            id,
            PinInput::Wheel {
                mode,
                delta,
                cursor,
            },
        ));
    }
    board.drain_inputs();
    let v = board.pins.get(id).unwrap();
    assert_eq!((v.scale, v.opacity_percent), (1.5625, 70));
}

fn answer(board: &mut PinBoard, id: usize) {
    let h = board.confirm_hwnd().unwrap();
    unsafe { SendMessageW(h, WM_COMMAND, Some(WPARAM(id)), None) };
    assert!(unsafe { IsWindow(Some(h)) }.as_bool());
    board.drain_inputs();
    assert!(!board.dialog_open());
    assert!(!unsafe { IsWindow(Some(h)) }.as_bool());
}

fn receive(rx: &Receiver<FromHelper>) -> FromHelper {
    rx.recv_timeout(Duration::from_secs(5)).unwrap()
}

#[test]
fn dialog_keyboard_and_title_bar_cancel() {
    let (_guard, mut b, _rx) = setup();
    let id = b.create_centered(image(32, 24), None, true).unwrap();
    let before = *b.pins.get(id).unwrap();
    for key in [Some(VK_ESCAPE), Some(VK_SPACE), None] {
        b.handle_run(Action::ClosePins, 0, false);
        let h = b.confirm_hwnd().unwrap();
        if let Some(key) = key {
            for message in [WM_KEYDOWN, WM_KEYUP] {
                let msg = MSG {
                    hwnd: unsafe { GetFocus() },
                    message,
                    wParam: WPARAM(key.0 as usize),
                    ..Default::default()
                };
                if !unsafe { IsDialogMessageW(h, &msg) }.as_bool() {
                    unsafe {
                        DispatchMessageW(&msg);
                    }
                }
            }
        } else {
            unsafe { SendMessageW(h, WM_CLOSE, None, None) };
        }
        b.drain_inputs();
        assert!(!b.dialog_open());
        assert_eq!(b.pins.get(id), Some(&before));
    }
    b.handle_run(Action::ClosePins, 0, false);
    let h = b.confirm_hwnd().unwrap();
    for key in [VK_TAB, VK_RETURN] {
        let msg = MSG {
            hwnd: unsafe { GetFocus() },
            message: WM_KEYDOWN,
            wParam: WPARAM(key.0 as usize),
            ..Default::default()
        };
        assert!(unsafe { IsDialogMessageW(h, &msg) }.as_bool());
        b.drain_inputs();
    }
    assert!(b.entries.is_empty());
}

#[test]
fn toggle_capture_and_modeless_confirmation() {
    let (_guard, mut b, rx) = setup();
    for action in [Action::TogglePins, Action::ClosePins] {
        b.handle_run(action, 0, false);
        assert_eq!(receive(&rx), FromHelper::Notice(Notice::NoPins));
        assert!(b.confirm_hwnd().is_none());
    }
    let work = monitor_work_at_cursor().unwrap();
    let r = DesktopRect {
        left: work.left + 8,
        top: work.top + 8,
        right: work.left + 48,
        bottom: work.top + 38,
    };
    let a = b
        .create_from_shot(
            Shot {
                rect: r,
                bgra: vec![255; 40 * 30 * 4],
            },
            of(Kind::Shot, ""),
            true,
        )
        .unwrap();
    let hwnd = b.entries[&a].window.hwnd();
    assert_eq!(b.visible_content_rects(), [(hwnd, r)]);
    let mut outer = RECT::default();
    unsafe { GetWindowRect(hwnd, &mut outer) }.unwrap();
    assert_eq!((outer.left, outer.top), (r.left - 2, r.top - 2));
    zoom_and_fade(&mut b, a);
    let original = *b.pins.get(a).unwrap();
    save::with_dialog(|| {
        b.handle_run(Action::TogglePins, 0, false);
        assert_eq!(receive(&rx), FromHelper::Notice(Notice::DialogOpen));
        assert!(b.merge_state(State::default()).dialog);
        assert!(b.pins.get(a).unwrap().visible());
    });
    b.handle_run(Action::TogglePins, 0, true);
    b.handle_run(Action::ClosePins, 0, true);
    assert!(!b.dialog_open());
    assert_eq!(b.pins.get(a), Some(&original));
    b.handle_run(Action::TogglePins, 0, false);
    let c = b.create_centered(image(32, 24), None, false).unwrap();
    let other = *b.pins.get(c).unwrap();
    let ids = b.hide_visible_for_capture();
    assert_eq!(ids, [c]);
    assert!(b.pins.get(c).unwrap().capture_hidden);
    assert!(b.visible_content_rects().is_empty());
    b.restore_after_capture(&ids);
    assert_eq!(b.visible_content_rects().len(), 1);
    assert!(b.pins.get(a).unwrap().user_hidden);
    b.handle_run(Action::ClosePins, 0, false);
    let h = b.confirm_hwnd().unwrap();
    let state = b.merge_state(State {
        pins: 3,
        hidden_pins: 2,
        ..Default::default()
    });
    assert_eq!((state.pins, state.hidden_pins, state.dialog), (5, 3, true));
    let mut label = [0; 64];
    let len = unsafe { GetDlgItemTextW(h, confirm::TITLE as i32, &mut label) };
    assert_eq!(
        String::from_utf16_lossy(&label[..len as usize]),
        "关闭全部 2 张贴图？"
    );
    b.handle_run(Action::ClosePins, 0, false);
    assert!(rx.try_recv().is_err());
    b.handle_run(Action::TogglePins, 0, false);
    assert_eq!(receive(&rx), FromHelper::Notice(Notice::DialogOpen));
    command(&mut b, c, Command::Close);
    assert!(b.create_centered(image(1, 1), None, true).is_err());
    assert!(rx.try_recv().is_err());
    assert_eq!(b.confirm_hwnd(), Some(h));
    let cancel = unsafe { GetDlgItem(Some(h), 2) }.unwrap();
    assert_eq!(unsafe { GetFocus() }, cancel);
    let msg = MSG {
        hwnd: cancel,
        message: WM_KEYDOWN,
        wParam: WPARAM(VK_RETURN.0 as usize),
        ..Default::default()
    };
    assert!(unsafe { IsDialogMessageW(h, &msg) }.as_bool());
    b.drain_inputs();
    assert!(!b.dialog_open());
    assert_eq!(b.pins.get(c), Some(&other));
    assert_eq!(b.pins.user_hidden_count(), 1);
    b.handle_run(Action::TogglePins, 0, false);
    assert_eq!(b.pins.user_hidden_count(), 2);
    b.handle_run(Action::TogglePins, 0, false);
    for v in [original, other] {
        assert_eq!(b.pins.get(v.id), Some(&v));
        let h = b.entries[&v.id].window.hwnd();
        assert!(unsafe { IsWindowVisible(h) }.as_bool());
        assert_eq!(
            (unsafe { GetWindowLongW(h, GWL_EXSTYLE) } as u32 & WS_EX_TOPMOST.0) != 0,
            v.topmost
        );
    }
    b.handle_run(Action::ClosePins, 0, false);
    answer(&mut b, 2);
    assert_eq!(b.pins.total_count(), 2);
    b.handle_run(Action::ClosePins, 0, false);
    answer(&mut b, confirm::CLOSE_ALL);
    assert!(b.entries.is_empty());
    assert!(b.merge_state(State::default()).idle());
}

#[test]
fn centered_oversize_and_class_registration() {
    let (_guard, mut b, _rx) = setup();
    #[cfg(feature = "shot-test-actions")]
    crate::acceptance::init().unwrap();
    let work = monitor_work_at_cursor().unwrap();
    let id = b.create_centered(image(5000, 3000), None, true).unwrap();
    let v = b.pins.get(id).unwrap();
    assert_eq!(v.display_size(), (5000, 3000));
    if work.width() < 5000 || work.height() < 3000 {
        assert_eq!((v.left, v.top), (work.left, work.top));
    }
    let h = b.entries[&id].window.hwnd();
    unsafe { SendMessageW(h, WM_CLOSE, None, None) };
    assert!(unsafe { IsWindow(Some(h)) }.as_bool());
    b.drain_inputs();
    assert!(b.pin_image(id).is_none());
    assert!(!unsafe { IsWindow(Some(h)) }.as_bool());
}

#[test]
fn unplug_updates_both_origins_without_showing_hidden_windows() {
    let (_guard, mut b, _rx) = setup();
    let actual = enumerate_displays().unwrap();
    let work = actual.primary_work();
    let left = actual.bounds().right + 100;
    let monitor = DesktopRect {
        left,
        top: 0,
        right: left + 1000,
        bottom: 800,
    };
    let mut displays = actual.monitors().to_vec();
    displays.push(DisplayMonitor {
        monitor,
        work: monitor,
        primary: false,
        dpi: 96,
    });
    b.on_display_change(DisplayLayout::new(displays).unwrap());
    let place = PinPlacement::AtDesktop { left, top: 5 };
    let a = b
        .create_pin(image(40, 30), place, of(Kind::LongShot, ""), false)
        .unwrap();
    b.handle_run(Action::TogglePins, 0, false);
    let c = b
        .create_pin(image(40, 30), place, of(Kind::LongShot, ""), true)
        .unwrap();
    zoom_and_fade(&mut b, c);
    let start = Instant::now();
    b.on_display_change(actual);
    assert!(start.elapsed() < Duration::from_secs(2));
    for id in [a, c] {
        let v = b.pins.get(id).unwrap();
        assert_eq!((v.left, v.top), (work.left, work.top));
        assert_eq!(
            unsafe { IsWindowVisible(b.entries[&id].window.hwnd()) }.as_bool(),
            id == c
        );
    }
    b.handle_run(Action::TogglePins, 0, false);
    b.handle_run(Action::TogglePins, 0, false);
    for id in [a, c] {
        let mut r = RECT::default();
        unsafe { GetWindowRect(b.entries[&id].window.hwnd(), &mut r) }.unwrap();
        assert_eq!((r.left, r.top), (work.left - 2, work.top - 2));
    }
    let v = b.pins.get(c).unwrap();
    assert_eq!((v.scale, v.opacity_percent), (1.5625, 70));
}

#[test]
fn a_waiting_copy_asks_for_wakeups_and_a_cleared_clipboard_keeps_the_pin() {
    let (_guard, mut b, rx) = setup();
    let calls = Rc::new(Cell::new(0));
    b.clipboard = Some(Box::new({
        let n = calls.clone();
        move |dib| {
            n.set(n.get() + 1);
            match n.get() {
                1 | 2 => Attempt::Busy(dib),
                3 => Attempt::Cleared,
                _ => Attempt::Committed,
            }
        }
    }));
    let id = b.create_centered(image(32, 32), None, true).unwrap();
    assert!(b.entries[&id].window.menu_options().copy_available);
    let before = *b.pins.get(id).unwrap();
    assert!(!b.poll_copies(0));
    command(&mut b, id, Command::Copy);
    assert!(b.poll_copies(100));
    // The regular tick shares the retry clock.
    b.tick(105);
    assert_eq!(calls.get(), 1);
    assert!(b.poll_copies(110));
    assert!(!b.poll_copies(120));
    assert_eq!(receive(&rx), FromHelper::Notice(Notice::CopyFailedCleared));
    assert_eq!(b.pins.get(id), Some(&before));
    assert!(!b.poll_copies(130));
    assert_eq!(calls.get(), 3);
    command(&mut b, id, Command::Copy);
    assert!(!b.poll_copies(140));
    assert_eq!(receive(&rx), FromHelper::Notice(Notice::Copied));
    assert_eq!(b.pins.get(id), Some(&before));
    assert!(rx.try_recv().is_err());
}

/// SC-REQ-913. From a bitmap with alpha to every way out of the pin.
#[test]
fn a_transparent_clipboard_picture_keeps_its_alpha_on_every_way_out() {
    use ft_shot_core::source::dib::{from_clipboard, Alpha};
    let (_guard, mut b, rx) = setup();
    let (width, height) = (24, 18);
    let bgra: Vec<_> = (0..width * height)
        .flat_map(|i| [i as u8, 90, 200, [0, 1, 128, 254, 255][i as usize % 5]])
        .collect();
    let source = ft_screenshot::output::Image {
        width,
        height,
        bgra: &bgra,
    };
    let mut dib = Vec::new();
    let Progress::Finished(Notice::Copied) = copy::prepare(&source).unwrap().poll(0, |d| {
        dib = d.as_bytes().to_vec();
        Attempt::Committed
    }) else {
        panic!("not copied")
    };
    let pixels = from_clipboard(&dib, Alpha::AsDeclared).unwrap();
    let pinned = PinImage::from_vec(width, height, pixels.into_bgra()).unwrap();
    let id = b.create_centered(pinned, None, true).unwrap();
    assert!(b.pin_image(id).unwrap().0[..] == bgra);

    let copied = Rc::new(RefCell::new(Vec::new()));
    let sink = copied.clone();
    b.clipboard = Some(Box::new(move |dib| {
        sink.replace(dib.as_bytes().to_vec());
        Attempt::Committed
    }));
    b.refresh_menu(id);
    command(&mut b, id, Command::Copy);
    b.tick(1);
    assert_eq!(receive(&rx), FromHelper::Notice(Notice::Copied));
    assert!(*copied.borrow() == dib);

    let path = std::env::temp_dir().join(format!("ft-alpha-{}-{}", std::process::id(), now()));
    fs::create_dir(&path).unwrap();
    let dir = Sandbox(path);
    for format in [Format::Png, Format::Jpeg] {
        command(&mut b, id, Command::Save);
        save::receive(
            context_id(&rx),
            None,
            Some(SaveOptions {
                save_mode: SaveMode::Automatic,
                folder: dir.0.to_str().unwrap().to_owned(),
                format,
                quality: 100,
            }),
        );
        assert!(matches!(receive(&rx), FromHelper::Saved { .. }));
        let start = Instant::now();
        while b.entries[&id].save.is_some() {
            assert!(start.elapsed() < Duration::from_secs(5));
            b.tick(now());
        }
    }
    let saved = |extension: &str| {
        let file = fs::read_dir(&dir.0)
            .unwrap()
            .map(|e| e.unwrap().path())
            .find(|p| p.extension().is_some_and(|e| e == extension));
        image::open(file.unwrap()).unwrap()
    };
    let png = saved("png").into_rgba8();
    let straight = |p: &[u8; 4]| [p[2], p[1], p[0], p[3]];
    assert!(png
        .pixels()
        .map(|p| p.0)
        .eq(bgra.as_chunks::<4>().0.iter().map(straight)));
    // Only the size here. The colours are compared where nothing is lossy.
    let jpeg = saved("jpg");
    assert_eq!((jpeg.width(), jpeg.height()), (width, height));
    assert!(!jpeg.color().has_alpha());
}

#[test]
fn the_manager_lists_every_pin_and_works_on_hidden_ones() {
    use crate::pin_window::manager::Event;
    let (_guard, mut b, rx) = setup();
    // Without pins it opens too, and keeps the helper running.
    b.handle_run(Action::ManagePins, 0, true);
    assert!(b.manager.is_none());
    b.handle_run(Action::ManagePins, 0, false);
    let h = b.manager.as_ref().unwrap().hwnd();
    let state = b.merge_state(State::default());
    assert!(state.manager && !state.idle() && !state.needs_confirmation());
    b.handle_run(Action::ManagePins, 0, false);
    assert_eq!(b.manager.as_ref().unwrap().hwnd(), h);

    let first = b.create_centered(image(20, 20), None, true).unwrap();
    let second = b.create_centered(image(24, 20), None, true).unwrap();
    b.drain_inputs();
    let key = |b: &mut PinBoard, vk: VIRTUAL_KEY| {
        unsafe { SendMessageW(h, WM_KEYDOWN, Some(WPARAM(vk.0 as usize)), None) };
        b.drain_inputs();
    };
    // The newest is on top of the list.
    key(&mut b, VK_SPACE);
    assert!(b.view(second).user_hidden && !b.view(first).user_hidden);
    // What the pin itself no longer takes, the list still does.
    command(&mut b, second, Command::ToggleTopmost);
    assert!(b.view(second).topmost);
    key(&mut b, VK_T);
    assert!(!b.view(second).topmost && b.view(second).user_hidden);
    key(&mut b, VK_RETURN);
    assert!(b.view(second).visible());
    // The pin, which is not on top, can come over the list. The list is on top
    // again when the person returns to it.
    let on_top = || unsafe { GetWindowLongW(h, GWL_EXSTYLE) } as u32 & WS_EX_TOPMOST.0 != 0;
    assert!(!on_top());
    let active = WPARAM(WA_ACTIVE as usize);
    unsafe { SendMessageW(h, WM_ACTIVATE, Some(active), None) };
    assert!(on_top());
    key(&mut b, VK_DOWN);
    key(&mut b, VK_SPACE);
    assert!(b.view(first).user_hidden);
    b.manage(Event::Hide(None, false));
    assert_eq!(b.visible_content_rects().len(), 2);
    b.manage(Event::Hide(None, true));
    assert!(b.visible_content_rects().is_empty());

    // Closing everything asks first, and nothing works meanwhile.
    b.manage(Event::CloseAll);
    b.manage(Event::Hide(None, false));
    key(&mut b, VK_DELETE);
    assert!(b.visible_content_rects().is_empty() && b.contains(first));
    answer(&mut b, 2);
    key(&mut b, VK_DELETE);
    assert!(!b.contains(first) && b.contains(second));
    // The neighbour takes its place.
    key(&mut b, VK_DELETE);
    assert!(!b.contains(second));

    // Also from the menu of a pin.
    key(&mut b, VK_ESCAPE);
    assert!(b.manager.is_none() && !unsafe { IsWindow(Some(h)) }.as_bool());
    let id = b.create_centered(image(20, 20), None, true).unwrap();
    command(&mut b, id, Command::Manage);
    assert!(b.manager.is_some());
    assert!(rx.try_recv().is_err());
}

#[test]
fn a_new_pin_has_a_light_until_it_is_touched_or_time_is_up() {
    use ft_shot_core::pin::glow::LASTS_MS;
    let (_guard, mut b, rx) = setup();
    let lit = |b: &PinBoard, id: PinId| match &b.entries[&id].glow {
        Light::On(glow) => glow.windows(),
        _ => Vec::new(),
    };
    let id = b.create_centered(image(200, 120), None, true).unwrap();
    assert!(lit(&b, id).is_empty());
    b.glow(0);
    let windows = lit(&b, id);
    assert_eq!(windows.len(), 4);
    let through = WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOPMOST;
    for &h in &windows {
        assert!(unsafe { IsWindowVisible(h) }.as_bool());
        let style = WINDOW_EX_STYLE(unsafe { GetWindowLongW(h, GWL_EXSTYLE) } as u32);
        assert!(style.contains(through));
        assert_ne!(unsafe { GetForegroundWindow() }, h);
    }
    // It is no window that keeps the helper running, or a pin.
    assert_eq!(b.merge_state(State::default()).pins, 1);
    assert_eq!(b.visible_content_rects().len(), 1);
    let out = |b: &PinBoard| {
        lit(b, id).is_empty()
            && windows
                .iter()
                .all(|&h| !unsafe { IsWindow(Some(h)) }.as_bool())
    };
    b.inputs.borrow_mut().push_back((id, PinInput::Raise));
    b.drain_inputs();
    assert!(out(&b) && !b.glow(10) && out(&b));

    // 定位 in the list shows it again.
    b.manage(manager::Event::Locate(id));
    b.glow(100);
    assert_eq!(lit(&b, id).len(), 4);
    b.glow(100 + LASTS_MS - 1);
    assert_eq!(lit(&b, id).len(), 4);
    assert!(!b.glow(100 + LASTS_MS) && lit(&b, id).is_empty());

    // Another capture, hiding and closing put it out too.
    let relight = |b: &mut PinBoard| {
        b.entries.get_mut(&id).unwrap().glow = Light::Due;
        b.glow(0);
        assert_eq!(lit(b, id).len(), 4);
    };
    relight(&mut b);
    b.put_out_glows();
    assert!(lit(&b, id).is_empty());
    relight(&mut b);
    b.handle_run(Action::TogglePins, 0, false);
    assert!(lit(&b, id).is_empty() && !b.glow(1) && lit(&b, id).is_empty());
    b.handle_run(Action::TogglePins, 0, false);
    relight(&mut b);
    let windows = lit(&b, id);
    command(&mut b, id, Command::Close);
    assert!(windows
        .iter()
        .all(|&h| !unsafe { IsWindow(Some(h)) }.as_bool()));
    assert!(rx.try_recv().is_err());
}

/// 15's REQ-1505: a pin keeps where its picture is from, and one from the
/// clipboard or a file is not told.
#[test]
fn only_a_pin_of_the_screen_is_told_and_with_its_own_program() {
    let (_guard, mut b, rx) = setup();
    let free = Rc::new(Cell::new(true));
    let committed = free.clone();
    b.clipboard = Some(Box::new(move |_| match committed.get() {
        true => Attempt::Committed,
        false => Attempt::Failed,
    }));
    let number = Rc::new(Cell::new(Some(7)));
    let next = number.clone();
    b.number = Box::new(move || {
        let now = next.get();
        next.set(now.map(|n| n + 1));
        now
    });
    let area = monitor_work_at_cursor().unwrap();
    let (left, top) = (area.left + 10, area.top + 10);
    let shot = Shot {
        rect: DesktopRect {
            left,
            top,
            right: left + 40,
            bottom: top + 30,
        },
        bgra: vec![255; 40 * 30 * 4],
    };
    let place = PinPlacement::AtDesktop { left, top };
    let ours = [
        b.create_from_shot(shot, of(Kind::Shot, "Browser"), true),
        b.create_pin(image(40, 90), place, of(Kind::LongShot, "Editor"), true),
    ]
    .map(Result::unwrap);
    let foreign = b.create_centered(image(20, 20), None, true).unwrap();
    let expected = [(Kind::Shot, "Browser"), (Kind::LongShot, "Editor")];
    let check = |message, (kind, program): (Kind, &str)| -> Out {
        let FromHelper::Made(Made {
            kind: is,
            program: from,
            length_ms: None,
            out,
            ..
        }) = message
        else {
            panic!("{message:?}")
        };
        assert_eq!((is, from.unwrap().0.as_str()), (kind, program));
        out
    };

    // The newest first, so that no pin takes the program of another.
    for i in [1, 0] {
        command(&mut b, ours[i], Command::Copy);
        b.tick(1);
        assert_eq!(receive(&rx), FromHelper::Notice(Notice::Copied));
        let out = check(receive(&rx), expected[i]);
        assert_eq!(out, Out::Copied(8 - i as u32));
    }
    command(&mut b, foreign, Command::Copy);
    b.tick(1);
    assert_eq!(receive(&rx), FromHelper::Notice(Notice::Copied));
    assert!(rx.try_recv().is_err());
    // Another program was there since, or nothing was copied.
    number.set(None);
    command(&mut b, ours[0], Command::Copy);
    b.tick(1);
    assert_eq!(receive(&rx), FromHelper::Notice(Notice::Copied));
    number.set(Some(1));
    free.set(false);
    command(&mut b, ours[0], Command::Copy);
    b.tick(1);
    assert_eq!(receive(&rx), FromHelper::Notice(Notice::CopyFailed));
    assert!(rx.try_recv().is_err());

    let path = std::env::temp_dir().join(format!("ft-told-{}-{}", std::process::id(), now()));
    fs::create_dir(&path).unwrap();
    let dir = Sandbox(path);
    let expected = expected.map(Some).into_iter().chain([None]);
    for (id, expected) in ours.into_iter().chain([foreign]).zip(expected) {
        command(&mut b, id, Command::Save);
        save::receive(
            context_id(&rx),
            None,
            Some(SaveOptions {
                save_mode: SaveMode::Automatic,
                folder: dir.0.to_str().unwrap().to_owned(),
                format: Format::Png,
                quality: 85,
            }),
        );
        let FromHelper::Saved { file_name, .. } = receive(&rx) else {
            panic!("not saved")
        };
        if let Some(expected) = expected {
            let file = dir.0.join(file_name.as_str());
            let path = file.to_str().unwrap().encode_utf16().collect();
            assert!(file.is_file());
            assert_eq!(check(receive(&rx), expected), Out::Saved(path));
        }
        let start = Instant::now();
        while b.entries[&id].save.is_some() {
            assert!(start.elapsed() < Duration::from_secs(5));
            b.tick(now());
        }
    }
    assert!(rx.try_recv().is_err());
}
