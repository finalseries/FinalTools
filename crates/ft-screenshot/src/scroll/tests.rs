use super::{
    bar::{border, place, Button, Place},
    progress::{Progress, Status},
    *,
};
use ft_shot_core::{
    region::Monitor,
    stitch::{Error, Step},
};

fn rect(left: i32, top: i32, right: i32, bottom: i32) -> DesktopRect {
    DesktopRect {
        left,
        top,
        right,
        bottom,
    }
}

fn layout(screens: &[(DesktopRect, u32)]) -> Layout {
    let monitors = screens.iter().map(|&(rect, dpi)| Monitor { rect, dpi });
    Layout::new(monitors.collect()).unwrap()
}

#[test]
fn the_bar_stays_out_of_the_region_while_there_is_room() {
    let screen = rect(-1920, 40, 0, 1120);
    for dpi in [96, 120, 144, 192] {
        let layout = layout(&[(screen, dpi), (rect(0, 0, 1280, 720), 96)]);
        for region in [
            rect(-1500, 100, -700, 700),
            // Down to the edge, then up to it too, then only one side is free.
            rect(-1500, 300, -700, 1120),
            rect(-1920, 40, -900, 1120),
            rect(-1000, 40, 0, 1120),
        ] {
            let p = place(&layout, region).unwrap();
            assert!(!p.inside, "{region:?} at {dpi}");
            assert_eq!(p.dpi, dpi);
            assert_eq!(p.rect.intersection(screen), Some(p.rect));
            assert_eq!(p.rect.intersection(region), None);
            for strip in border(region, dpi) {
                assert_eq!(p.rect.intersection(strip), None);
            }
        }
        let p = place(&layout, screen).unwrap();
        assert!(p.inside);
        assert_eq!(p.rect.intersection(screen), Some(p.rect));
    }
}

#[test]
fn the_bar_follows_the_larger_part_and_needs_a_screen_wide_enough() {
    let left = rect(0, 0, 1000, 800);
    let right = rect(1000, 0, 2000, 800);
    let both = layout(&[(left, 96), (right, 144)]);
    let p = place(&both, rect(700, 100, 1900, 500)).unwrap();
    assert_eq!(p.dpi, 144);
    assert_eq!(p.rect.intersection(right), Some(p.rect));
    let narrow = layout(&[(rect(0, 0, 300, 800), 96)]);
    assert_eq!(place(&narrow, rect(0, 0, 200, 200)), None);
    assert!(!possible(&narrow, rect(0, 0, 200, 200)));
    assert!(possible(&both, rect(100, 100, 300, 100 + LEAST)));
    assert!(!possible(&both, rect(100, 100, 300, 99 + LEAST)));
    assert!(possible(&both, rect(100, 100, 100 + LEAST, 300)));
    assert!(!possible(&both, rect(100, 100, 99 + LEAST, 300)));
}

#[test]
fn the_border_surrounds_the_region_and_covers_none_of_it() {
    let region = rect(-30, 10, 170, 210);
    for dpi in [96, 144, 192] {
        let strips = border(region, dpi);
        let by = region.left - strips[0].left;
        assert!(by >= 3);
        let area = |r: DesktopRect| r.width() * r.height();
        let whole = (region.width() + 2 * by) * (region.height() + 2 * by);
        assert_eq!(strips.map(area).iter().sum::<i32>(), whole - area(region));
        for (i, a) in strips.iter().enumerate() {
            assert_eq!(a.intersection(region), None);
            for b in &strips[i + 1..] {
                assert_eq!(a.intersection(*b), None);
            }
        }
    }
}

fn a_place(dpi: u32) -> Place {
    let layout = layout(&[(rect(0, 0, 1920, 1080), dpi)]);
    place(&layout, rect(100, 100, 700, 700)).unwrap()
}

#[test]
fn the_bar_shows_every_text_beside_its_buttons() {
    let _guard = crate::pin_window::NATIVE_TEST
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    use ft_common::lang::{with, Lang};
    with(Lang::Zh, every_text_is_beside_the_buttons);
    with(Lang::En, every_text_is_beside_the_buttons);
}

fn every_text_is_beside_the_buttons() {
    for dpi in [96, 120, 144, 192] {
        let p = a_place(dpi);
        let width = p.rect.width() as usize;
        let blank = p.paint(" ", true).unwrap();
        assert_eq!(blank.len(), width * p.rect.height() as usize * 4);
        // Outside the round corner, and in the middle.
        assert_eq!(blank[3], 0);
        let middle = p.rect.height() as usize / 2 * width + width / 2;
        assert_eq!(blank[middle * 4 + 3], 255);
        // It names the key only while that works.
        assert!(p.paint(" ", false).unwrap() != blank);
        for status in [
            Status::Wait,
            Status::Start,
            Status::Size(12_345, 123_456),
            Status::Behind,
            Status::Lost,
            Status::Covered,
            Status::Full,
        ] {
            let painted = p.paint(&status.text(), true).unwrap();
            let differs = |i: &usize| painted[i * 4..][..4] != blank[i * 4..][..4];
            let columns: Vec<_> = (0..blank.len() / 4)
                .filter(differs)
                .map(|i| i % width)
                .collect();
            let (first, last) = (columns.iter().min(), columns.iter().max());
            assert!(*first.unwrap() > 0, "{status:?} at {dpi}");
            let y = p.rect.height() / 2;
            let x = *last.unwrap() as i32 + 1;
            assert!(p.hit(Point { x, y }).is_none(), "{status:?} at {dpi}");
            let mut left_of = 0..x;
            assert!(left_of.all(|x| p.hit(Point { x, y }).is_none()));
        }
    }
}

#[test]
fn a_button_acts_on_a_whole_click_and_escape_cancels() {
    let _guard = crate::pin_window::NATIVE_TEST
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    static REGISTERED: Class = Class::new();
    REGISTERED
        .register(w!("FinalTools.Screenshot.ScrollTest"), Some(proc))
        .unwrap();
    let window = Window::new(w!("FinalTools.Screenshot.ScrollTest"), WS_EX_TOPMOST).unwrap();
    let p = a_place(96);
    PLACE.set(Some(p));
    CHOICE.set(None);
    let y = p.rect.height() / 2;
    let of = |b| {
        let at = |x: &i32| p.hit(Point { x: *x, y }) == Some(b);
        (0..p.rect.width()).find(at).unwrap() + 5
    };
    let send = |m, x: i32| unsafe {
        let at = LPARAM(((y << 16) | (x & 0xffff)) as isize);
        SendMessageW(window.hwnd(), m, None, Some(at)).0
    };
    let click = |from, to| {
        send(WM_LBUTTONDOWN, from);
        send(WM_LBUTTONUP, to);
        CHOICE.take()
    };
    let (finish, cancel) = (of(Button::Finish), of(Button::Cancel));
    assert_eq!(click(finish, finish), Some(Button::Finish));
    assert_eq!(click(cancel, cancel), Some(Button::Cancel));
    assert_eq!(click(finish, cancel), None);
    assert_eq!(click(finish, -40), None);
    send(WM_LBUTTONUP, finish);
    assert_eq!(CHOICE.take(), None);
    assert_eq!(send(WM_MOUSEACTIVATE, 0), MA_NOACTIVATE as isize);
    let key = Some(WPARAM(crate::escape::ID as usize));
    unsafe { SendMessageW(window.hwnd(), WM_HOTKEY, key, None) };
    assert_eq!(CHOICE.take(), Some(Button::Cancel));
    PLACE.set(None);
}

#[test]
fn finishing_without_the_last_view_says_so_first() {
    let mut p = Progress::new(rect(0, 0, SIDE as i32, SIDE as i32));
    p.frame(&page(500), 0).unwrap();
    p.frame(&page(560), 10).unwrap();
    let grown = Status::Size(SIDE, SIDE + 60);
    // The bar may be one frame behind with the size. That is no loss.
    assert!(p.settled([Some(&Status::Start), None]));
    p.frame(&page(9_000), 20).unwrap();
    assert_eq!(p.status(), &grown);
    assert!(!p.settled([Some(&grown), None]));
    assert_eq!(p.status(), &Status::Lost);
    // The second press means it, also if the bar could not say so. Going back
    // is still possible.
    assert!(p.settled([Some(&grown), Some(&Status::Lost)]));
    p.frame(&page(9_000), 30).unwrap();
    assert!(p.settled([Some(&Status::Lost), None]));
    p.frame(&page(600), 40).unwrap();
    assert_eq!(p.status(), &Status::Size(SIDE, SIDE + 100));
    assert!(p.settled([Some(&Status::Lost), None]));
    // As if the lock screen came up just then.
    p.missed(50);
    assert!(!p.settled([Some(&Status::Size(SIDE, SIDE + 100)), None]));
    assert!(p.settled([Some(&Status::Lost), None]));
    p.frame(&page(600), 60).unwrap();
    p.fill_up();
    assert!(!p.settled([Some(&grown), None]));
    assert!(p.settled([Some(&Status::Full), None]));
}

#[test]
fn finishing_with_a_part_of_the_page_covered_says_so_first() {
    // Something stays in the middle, and is higher than the way it goes.
    let over = page(5_000);
    let view = |top: usize| {
        let mut view = page(top);
        let part = 100 * SIDE * 4..160 * SIDE * 4;
        view[part.clone()].copy_from_slice(&over[part]);
        view
    };
    let mut p = Progress::new(rect(0, 0, SIDE as i32, SIDE as i32));
    p.frame(&view(500), 0).unwrap();
    // The first view is as the user saw it.
    assert!(p.settled([Some(&Status::Start), None]));
    p.frame(&view(530), 10).unwrap();
    let grown = Status::Size(SIDE, SIDE + 30);
    assert_eq!(p.status(), &grown);
    assert!(!p.settled([Some(&grown), None]));
    assert_eq!(p.status(), &Status::Covered);
    // It stays so until there is something new, and the second press means it.
    for top in [530, 510, 530] {
        p.frame(&view(top), 20).unwrap();
        assert_eq!(p.status(), &Status::Covered);
        assert!(p.settled([Some(&grown), Some(&Status::Covered)]));
    }
    // All of it came up above.
    p.frame(&view(590), 30).unwrap();
    let grown = Status::Size(SIDE, SIDE + 90);
    assert_eq!(p.status(), &grown);
    assert!(p.settled([Some(&grown), None]));
}

const SIDE: usize = 240;

/// Rows of a page where no two places look alike.
fn page(top: usize) -> Vec<u8> {
    let mut bgra = Vec::new();
    for y in top..top + SIDE {
        for x in 0..SIDE {
            let mut n = (y as u64 * 0x9e37_79b9 + x as u64 / 3).wrapping_mul(0xff51_afd7_ed55_8ccd);
            n ^= n >> 33;
            bgra.extend([n as u8, (n >> 8) as u8, (n >> 16) as u8, 255]);
        }
    }
    bgra
}

#[test]
fn progress_says_what_to_do_and_keeps_the_picture_until_it_is_pinned() {
    let mut p = Progress::new(rect(0, 0, SIDE as i32, SIDE as i32));
    assert_eq!(p.finish(|_| panic!("nothing to pin")), Ok(false));
    assert!(!p.started());
    assert_eq!(p.status(), &Status::Wait);
    p.frame(&page(500), 0).unwrap();
    assert!(p.started());
    assert_eq!(p.status(), &Status::Start);
    p.frame(&page(500), 10).unwrap();
    assert_eq!(p.status(), &Status::Start);
    p.frame(&page(560), 20).unwrap();
    assert_eq!(p.status(), &Status::Size(SIDE, SIDE + 60));

    // One frame in the middle of a redraw is no reason to say anything.
    p.frame(&page(9_000), 1_000).unwrap();
    assert_eq!(p.status(), &Status::Size(SIDE, SIDE + 60));
    p.frame(&page(9_000), 1_300).unwrap();
    assert_eq!(p.status(), &Status::Size(SIDE, SIDE + 60));
    p.missed(1_400);
    assert_eq!(p.status(), &Status::Lost);
    p.frame(&page(560), 1_500).unwrap();
    assert_eq!(p.status(), &Status::Size(SIDE, SIDE + 60));
    // The patience starts anew.
    p.frame(&page(9_000), 1_600).unwrap();
    assert_eq!(p.status(), &Status::Size(SIDE, SIDE + 60));

    p.frame(&page(520), 1_700).unwrap();
    assert_eq!(p.status(), &Status::Behind);
    p.frame(&page(600), 1_800).unwrap();
    assert_eq!(p.status(), &Status::Size(SIDE, SIDE + 100));

    // No pin came of it. Nothing is lost, and it can go on.
    assert_eq!(p.finish(|_| false), Ok(false));
    p.frame(&page(650), 1_900).unwrap();
    assert_eq!(p.status(), &Status::Size(SIDE, SIDE + 150));

    let mut pinned = None;
    let take = |image| {
        pinned = Some(image);
        true
    };
    assert_eq!(p.finish(take), Ok(true));
    let image = pinned.unwrap();
    let output = image.as_output_image();
    let size = (output.width as usize, output.height as usize);
    assert_eq!(size, (SIDE, SIDE + 150));
    assert!(output.bgra[..SIDE * SIDE * 4] == page(500));
    assert!(output.bgra[150 * SIDE * 4..] == page(650));
}

#[test]
fn the_preview_is_beside_the_region_or_over_a_wide_one() {
    let screen = rect(0, 0, 2560, 1440);
    for dpi in [96, 120, 144] {
        let layout = layout(&[(screen, dpi)]);
        for (region, inside) in [
            (rect(400, 200, 1600, 1100), false),
            // Up to the right edge, then low, then all of it.
            (rect(700, 200, 2560, 1100), false),
            (rect(700, 900, 1500, 980), false),
            (screen, true),
        ] {
            let bar = place(&layout, region).unwrap().rect;
            let p = preview::place(&layout, region, bar).unwrap();
            assert_eq!(p.inside, inside, "{region:?} at {dpi}");
            assert_eq!(p.rect.intersection(screen), Some(p.rect));
            assert_eq!(p.rect.intersection(bar), None);
            assert_eq!(p.rect.intersection(region).is_some(), inside);
        }
    }
    // No room beside it, and it would hide most of it.
    let narrow = layout(&[(rect(0, 0, 480, 900), 96)]);
    let region = rect(20, 0, 460, 800);
    let bar = place(&narrow, region).unwrap().rect;
    assert_eq!(preview::place(&narrow, region, bar), None);
}

#[test]
fn the_preview_shows_the_end_of_the_picture_and_where_to_go_back_to() {
    let _guard = crate::pin_window::NATIVE_TEST
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let place = preview::Place {
        rect: rect(0, 0, 200, 400),
        dpi: 96,
        inside: false,
    };
    // Red, and green from row 9_000 on.
    let picture = |rows: usize| -> Vec<u8> {
        let row = |y| {
            if y < 9_000 {
                [0, 0, 255, 255]
            } else {
                [0, 255, 0, 255]
            }
        };
        (0..rows).flat_map(|y| row(y).repeat(1_000)).collect()
    };
    let paint = |bgra: &[u8], lost| {
        let picture = preview::Picture { width: 1_000, bgra };
        place.paint(picture, lost).unwrap()
    };
    let at = |of: &[u8], x: usize, y: usize| -> [u8; 4] {
        of[(y * 200 + x) * 4..][..4].try_into().unwrap()
    };
    let long = paint(&picture(10_000), false);
    // 188 pixels for 1000, so the last 1000 rows are the last 188 of 388.
    assert_eq!(at(&long, 100, 390), [0, 255, 0, 255]);
    assert_eq!(at(&long, 100, 210), [0, 255, 0, 255]);
    assert_eq!(at(&long, 100, 202), [0, 0, 255, 255]);
    assert_eq!(at(&long, 0, 0)[3], 0);
    // A short one begins at the top, and nothing is below it.
    let short = paint(&picture(500), false);
    assert_eq!(at(&short, 100, 50), [0, 0, 255, 255]);
    assert_eq!(at(&short, 100, 200), at(&short, 100, 300));
    for rows in [1, 500, 10_000] {
        assert!(paint(&picture(rows), true) != paint(&picture(rows), false));
    }
}

/// Lets other threads go on, and fails if what a test waits for does not come.
fn in_time() -> impl Fn() {
    let end = std::time::Instant::now() + std::time::Duration::from_secs(60);
    move || {
        assert!(std::time::Instant::now() < end, "waited too long");
        std::thread::yield_now();
    }
}

/// What a reader makes of `views`, which fail when there are no more. Up to and
/// with the first failure at the end.
fn read_all(views: Vec<Result<Option<u8>, Notice>>) -> String {
    let mut views = views.into_iter();
    let read = move || match views.next() {
        Some(view) => Ok(view?.map(|n| vec![n; 12])),
        None => Err(Notice::OutOfMemory),
    };
    let reader = Reader::with(read).unwrap();
    let mut seen = String::new();
    let in_time = in_time();
    while !seen.contains('!') {
        in_time();
        for frame in reader.waiting() {
            match frame {
                Frame::New(pixels) => seen += &pixels[0].to_string(),
                Frame::Same => seen.push('='),
                Frame::Away => seen.push('-'),
                Frame::Failed(Notice::OutOfMemory) => seen.push('!'),
                Frame::Failed(_) => seen.push('F'),
            }
        }
    }
    // It waits for room by now, and must not wait for ever.
    drop(reader);
    seen
}

#[test]
fn the_reader_hands_over_every_frame_in_order_and_ends() {
    let views = [Some(1), Some(1), None, Some(2), Some(2), Some(3)]
        .map(Ok)
        .into();
    let seen = read_all(views);
    assert!(seen.starts_with("1=-2=3!"), "{seen}");
}

/// Else nothing would say that all is well again.
#[test]
fn a_view_after_a_gap_is_new_also_if_it_is_as_before() {
    let failed = Err(Notice::CaptureFailed);
    let views = vec![Ok(Some(1)), failed, Ok(Some(1)), Ok(None), Ok(Some(1))];
    let seen = read_all(views);
    assert!(seen.starts_with("1F1-1!"), "{seen}");

    let mut p = Progress::new(rect(0, 0, SIDE as i32, SIDE as i32));
    follow(&mut p, Frame::New(page(500)), false).unwrap();
    follow(&mut p, Frame::Failed(Notice::CaptureFailed), false).unwrap();
    assert!(!p.settled([None, None]));
    follow(&mut p, Frame::New(page(500)), false).unwrap();
    follow(&mut p, Frame::Same, false).unwrap();
    assert_eq!(p.status(), &Status::Start);
    assert!(p.settled([None, None]));
}

#[test]
fn only_the_first_frame_ends_it_if_it_fails() {
    let mut p = Progress::new(rect(0, 0, SIDE as i32, SIDE as i32));
    follow(&mut p, Frame::Away, false).unwrap();
    assert_eq!(p.status(), &Status::Wait);
    let failed = || Frame::Failed(Notice::CaptureFailed);
    assert_eq!(follow(&mut p, failed(), false), Err(Notice::CaptureFailed));
    follow(&mut p, Frame::New(page(500)), false).unwrap();
    assert_eq!(follow(&mut p, failed(), false), Ok(()));
}

/// Every frame up to the last one, however slowly they are taken.
#[test]
fn the_last_view_comes_after_all_that_were_read_before_it() {
    use std::sync::{
        atomic::{AtomicU32, Ordering},
        Arc,
    };
    let count = Arc::new(AtomicU32::new(0));
    let reads = count.clone();
    let read = move || {
        let n = reads.fetch_add(1, Ordering::SeqCst);
        Ok(Some(n.to_le_bytes().to_vec()))
    };
    let reader = Reader::with(read).unwrap();
    let mut next = 0;
    let mut take = |frame: Frame| {
        let Frame::New(pixels) = frame else {
            panic!("all are new");
        };
        assert_eq!(pixels, u32::to_le_bytes(next));
        next += 1;
        next
    };
    for _ in 0..50 {
        for frame in reader.waiting() {
            take(frame);
        }
        // Begun after this, and so with a higher number.
        let before = count.load(Ordering::SeqCst);
        let mut end = 0;
        let each = |frame, last| {
            assert_eq!(end, 0);
            let next = take(frame);
            if last {
                end = next;
            }
            Ok::<(), ()>(())
        };
        assert_eq!(reader.last(each), Ok(true));
        assert!(end > before, "{end} {before}");
    }
}

/// Up over several views at once, and then the screen rests: the reader says
/// only once what is there.
#[test]
fn a_view_far_above_is_found_from_one_frame() {
    let mut p = Progress::new(rect(0, 0, SIDE as i32, SIDE as i32));
    for top in (0..=1200).step_by(100) {
        follow(&mut p, Frame::New(page(top)), false).unwrap();
    }
    follow(&mut p, Frame::New(page(130)), false).unwrap();
    for _ in 0..20 {
        follow(&mut p, Frame::Same, false).unwrap();
    }
    assert_eq!(p.status(), &Status::Behind);
    assert!(!p.lost());
}

/// A frame that waits for a better one can be the one that has no room, and
/// nothing comes after it.
#[test]
fn a_view_that_rests_at_the_limit_says_so() {
    let mut p = Progress::new(rect(0, 0, SIDE as i32, SIDE as i32));
    p.frame(&page(500), 0).unwrap();
    p.rested(Some(Ok(Step::Full)), 10);
    assert_eq!(p.status(), &Status::Full);
    p.same(20);
    assert_eq!(p.status(), &Status::Full);
    p.rested(Some(Err(Error::OutOfMemory)), 30);
    assert_eq!(p.status(), &Status::Full);
}

/// The bar is below it, and nothing is above.
#[test]
fn the_preview_goes_further_down_beside_a_low_region() {
    let screen = rect(0, 0, 1920, 1080);
    for dpi in [96, 144] {
        let layout = layout(&[(screen, dpi)]);
        for region in [
            rect(600, 0, 1200, LEAST),
            rect(600, 0, 600 + LEAST, LEAST),
            rect(0, 0, LEAST, LEAST),
            rect(1920 - LEAST, 0, 1920, LEAST),
        ] {
            let bar = place(&layout, region).unwrap().rect;
            let p = preview::place(&layout, region, bar).unwrap();
            assert!(!p.inside);
            assert_eq!(p.rect.intersection(screen), Some(p.rect));
            assert_eq!(p.rect.intersection(bar), None);
            assert_eq!(p.rect.intersection(region), None);
        }
    }
}

/// Each can take many megabytes, so no more are read while one is added.
#[test]
fn only_so_many_frames_are_held_at_a_time() {
    use std::sync::{
        atomic::{AtomicU32, Ordering},
        Arc,
    };
    let count = Arc::new(AtomicU32::new(0));
    let reads = count.clone();
    let read = move || {
        let n = reads.fetch_add(1, Ordering::SeqCst);
        Ok(Some(n.to_le_bytes().to_vec()))
    };
    let reader = Reader::with(read).unwrap();
    let in_time = in_time();
    let mut taken = 0;
    while taken < 7 {
        in_time();
        for _ in reader.waiting() {
            taken += 1;
            // Three that wait, and one that is to be handed over.
            while count.load(Ordering::SeqCst) < taken + 4 {
                in_time();
            }
            // Time for one too many.
            std::thread::sleep(std::time::Duration::from_millis(5));
            assert_eq!(count.load(Ordering::SeqCst), taken + 4);
        }
    }
}
