use super::*;
use ft_screenshot::pin::PinImage;
use ft_shot_core::{
    pin::{PinId, PinPlacement, PinView},
    region::DesktopRect,
};
use std::time::{Duration, Instant};
use windows::Win32::{
    Foundation::{HWND, LPARAM, RECT, WPARAM},
    System::Threading::{GetCurrentProcess, GetGuiResources, GR_GDIOBJECTS},
    UI::WindowsAndMessaging::*,
};

fn gdi() -> u32 {
    unsafe { GetGuiResources(GetCurrentProcess(), GR_GDIOBJECTS) }
}
fn rect(h: HWND) -> RECT {
    let mut r = RECT::default();
    unsafe { GetWindowRect(h, &mut r) }.unwrap();
    r
}
fn style(h: HWND) -> WINDOW_EX_STYLE {
    WINDOW_EX_STYLE(unsafe { GetWindowLongW(h, GWL_EXSTYLE) } as u32)
}

#[test]
fn shot_preserves_origin_and_all_channels() {
    let rect = DesktopRect {
        left: -7,
        top: -1,
        right: -5,
        bottom: 0,
    };
    let (image, place) = pin_from_shot(crate::capture::Shot {
        rect,
        bgra: (0..8).collect(),
    })
    .unwrap();
    assert_eq!(place, PinPlacement::AtDesktop { left: -7, top: -1 });
    assert_eq!(image.as_output_image().bgra, [0, 1, 2, 3, 4, 5, 6, 7]);
}

// Keep process-wide resource measurements together. No input injection,
// clipboard or real screenshots. Only the tiny pin and the HUD ever show.
//
// Focus: the pin and the hint must never be the foreground window. The foreground is not compared with what it
// was before, because any other window of the session may take or lose it meanwhile (the CI runner begins with
// none), and that says nothing about our windows.
#[test]
fn native_lifetime_and_resources() {
    let _guard = NATIVE_TEST.lock().unwrap_or_else(|e| e.into_inner());
    let layout = enumerate_displays().unwrap();
    let work = monitor_work_at_cursor().unwrap();
    let placement = PinPlacement::AtDesktop {
        left: work.left + 4,
        top: work.top + 4,
    };
    let mut v = PinView::new(PinId(1), 10, 8, placement, true).unwrap();
    let image = PinImage::from_vec(10, 8, vec![0; 320]).unwrap();
    let pin = PinWindow::new(image, v, &layout, |_, _| {}).unwrap();
    let h = pin.hwnd();
    let common = WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
    assert!(style(h).contains(common | WS_EX_TOPMOST));
    assert_ne!(
        unsafe { GetForegroundWindow() },
        h,
        "the pin took the focus"
    );
    assert_eq!(unsafe { GetClassLongW(h, GCL_STYLE) } & CS_DBLCLKS.0, 0);
    let before = rect(h);
    assert_eq!(
        (before.right - before.left, before.bottom - before.top),
        (14, 12)
    );
    let suggested = RECT {
        left: 23,
        top: 23,
        right: 223,
        bottom: 223,
    };
    unsafe {
        SendMessageW(
            h,
            WM_DPICHANGED,
            Some(WPARAM(0x00c0_00c0)),
            Some(LPARAM(&suggested as *const _ as isize)),
        )
    };
    assert_eq!(rect(h), before);
    v.left += 7;
    pin.update(v, &layout).unwrap();
    assert_eq!(rect(h).left, before.left + 7);
    v.topmost = false;
    pin.update(v, &layout).unwrap();
    assert!(!style(h).contains(WS_EX_TOPMOST));
    pin.hide();
    assert!(!unsafe { IsWindowVisible(h) }.as_bool());
    pin.show().unwrap();
    assert!(unsafe { IsWindowVisible(h) }.as_bool());
    assert!(!style(h).contains(WS_EX_TOPMOST));
    for percent in (1..=10).rev().chain(2..=10) {
        v.opacity_percent = percent * 10;
        pin.update(v, &layout).unwrap();
    }
    assert_ne!(
        unsafe { GetForegroundWindow() },
        h,
        "the pin took the focus"
    );
    assert!(pin.image().as_output_image().bgra.iter().all(|b| *b == 0));
    drop(pin);
    assert!(!unsafe { IsWindow(Some(h)) }.as_bool());

    let baseline = gdi();
    let mut hud = Hud::acquire().unwrap();
    assert!(Hud::acquire().is_none());
    hud.show(v.content_rect(), &layout, 125, 1).unwrap();
    assert_eq!(gdi(), baseline);
    let hint = hud.hwnd();
    assert!(style(hint).contains(common | WS_EX_TOPMOST | WS_EX_TRANSPARENT));
    assert!(unsafe { IsWindowVisible(hint) }.as_bool());
    hud.show(v.content_rect(), &layout, 70, 101).unwrap();
    assert_eq!(gdi(), baseline);
    assert_eq!(hud.hwnd(), hint);
    assert_ne!(
        unsafe { GetForegroundWindow() },
        hint,
        "the hint took the focus"
    );
    hud.hide_if_expired(1000);
    assert!(unsafe { IsWindowVisible(hint) }.as_bool());
    hud.hide_if_expired(1001);
    assert!(!unsafe { IsWindowVisible(hint) }.as_bool());
    drop(hud);
    assert!(!unsafe { IsWindow(Some(hint)) }.as_bool());
    assert_eq!(gdi(), baseline);

    let mut pins = Vec::new();
    let mut slowest = Duration::ZERO;
    for id in 0..50 {
        let mut view = PinView::new(PinId(id), 1920, 1080, placement, false).unwrap();
        view.user_hidden = true;
        let start = Instant::now();
        let image = PinImage::from_vec(1920, 1080, vec![255; 1920 * 1080 * 4]).unwrap();
        pins.push(PinWindow::new(image, view, &layout, |_, _| {}).unwrap());
        slowest = slowest.max(start.elapsed());
    }
    let live = gdi();
    let start = Instant::now();
    drop(pins);
    let elapsed = start.elapsed();
    let after = gdi();
    eprintln!("50 pins: GDI {baseline} -> {live} -> {after}, slowest create {slowest:?}, close all {elapsed:?}");
    assert_eq!((live, after), (baseline, baseline));
    assert!(elapsed < Duration::from_secs(1));
}
