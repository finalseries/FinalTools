//! Acceptance only. Run interactively (Esc to close), or pass --probe to
//! compare one frozen desktop to the generated pattern and exit.
#![cfg(feature = "shot-test-actions")]

pub mod capture;

use ft_shot_core::region::{DesktopRect, Point};
use std::{
    cell::Cell,
    process::ExitCode,
    time::{Duration, Instant},
};
use windows::{
    core::w,
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        Graphics::Gdi::*,
        System::LibraryLoader::GetModuleHandleW,
        UI::{HiDpi::*, Input::KeyboardAndMouse::VK_ESCAPE, WindowsAndMessaging::*},
    },
};

thread_local! {
    static ORIGIN: Cell<(i32, i32)> = const { Cell::new((0, 0)) };
    static FAILED: Cell<bool> = const { Cell::new(false) };
    static INVERT: Cell<bool> = const { Cell::new(false) };
}

fn color(x: u32, y: u32) -> [u8; 4] {
    [
        ((x >> 8) & 15 | (y >> 4) & 240) as u8,
        y as u8,
        x as u8,
        255,
    ]
}

fn paint(hwnd: HWND, dc: HDC) -> Option<()> {
    let mut rect = RECT::default();
    // SAFETY: our own borderless window, in physical pixels.
    unsafe { GetWindowRect(hwnd, &mut rect) }.ok()?;
    let (left, top) = ORIGIN.get();
    let x0 = rect.left.checked_sub(left)? as u32;
    let y0 = rect.top.checked_sub(top)? as u32;
    let width = rect.right.checked_sub(rect.left)?;
    let height = rect.bottom.checked_sub(rect.top)?;
    if width <= 0 || height <= 0 {
        return None;
    }
    let mut pixels = Vec::new();
    pixels
        .try_reserve_exact((width as usize).checked_mul(height as usize)?)
        .ok()?;
    let invert = INVERT.get();
    for y in 0..height as u32 {
        for x in 0..width as u32 {
            let mut pixel = color(x0.wrapping_add(x), y0.wrapping_add(y));
            if invert {
                for channel in &mut pixel[..3] {
                    *channel = !*channel;
                }
            }
            pixels.push(pixel);
        }
    }
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    // SAFETY: the array contains exactly height rows of width BGRA pixels.
    let lines = unsafe {
        SetDIBitsToDevice(
            dc,
            0,
            0,
            width as u32,
            height as u32,
            0,
            0,
            0,
            height as u32,
            pixels.as_ptr().cast(),
            &info,
            DIB_RGB_COLORS,
        )
    };
    (lines == height).then_some(())
}

unsafe extern "system" fn window(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // SAFETY: all messages belong to this thread's own pattern windows.
    unsafe {
        match msg {
            WM_APP => {
                INVERT.set(w.0 != 0);
                let _ = InvalidateRect(Some(hwnd), None, false);
                return LRESULT(UpdateWindow(hwnd).as_bool() as isize);
            }
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let dc = BeginPaint(hwnd, &mut ps);
                if dc.is_invalid() || paint(hwnd, dc).is_none() {
                    FAILED.set(true);
                    PostQuitMessage(1);
                }
                let _ = EndPaint(hwnd, &ps);
            }
            WM_KEYDOWN if w.0 == VK_ESCAPE.0 as usize => PostQuitMessage(0),
            WM_CLOSE | WM_DISPLAYCHANGE | WM_LBUTTONDOWN => PostQuitMessage(0),
            _ => return DefWindowProcW(hwnd, msg, w, l),
        }
    }
    LRESULT(0)
}

struct Pattern(HWND);
impl Drop for Pattern {
    fn drop(&mut self) {
        // SAFETY: created on this thread and never handed to another owner.
        let _ = unsafe { DestroyWindow(self.0) };
    }
}

// UpdateWindow paints the client area, but it does not guarantee that the
// new surface has replaced the preceding frame on the desktop. Check the
// fixture before triggering a single capture. Never retry a captured image.
// https://learn.microsoft.com/windows/win32/api/winuser/nf-winuser-updatewindow
// https://learn.microsoft.com/windows/win32/api/wingdi/nf-wingdi-getpixel
fn wait_for_pattern(windows: &[Pattern], rects: &[DesktopRect]) -> Option<()> {
    let (left, top) = ORIGIN.get();
    let started = Instant::now();
    loop {
        if !capture::input_desktop() {
            return None;
        }
        // SAFETY: pump only this thread's messages. Sample known positions
        // only after checking that they belong to our own pattern windows.
        unsafe {
            let mut message = MSG::default();
            while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                if message.message == WM_QUIT {
                    return None;
                }
                DispatchMessageW(&message);
            }
            if FAILED.get() || !GdiFlush().as_bool() {
                return None;
            }
            let dc = GetDC(None);
            if dc.is_invalid() {
                return None;
            }
            let mut covered = true;
            let ready = windows.iter().zip(rects).all(|(window, r)| {
                [
                    (r.left, r.top),
                    (r.left + r.width() / 2, r.top + r.height() / 2),
                    (r.right - 1, r.bottom - 1),
                ]
                .into_iter()
                .all(|(x, y)| {
                    if WindowFromPoint(POINT { x, y }) != window.0 {
                        covered = false;
                        return false;
                    }
                    let [b, g, red, _] = color(x.abs_diff(left), y.abs_diff(top));
                    GetPixel(dc, x, y).0 == u32::from_le_bytes([red, g, b, 0])
                })
            });
            ReleaseDC(None, dc);
            if ready {
                return Some(());
            }
            if started.elapsed() >= Duration::from_secs(2) {
                eprintln!("pattern not ready, covered={covered}");
                return None;
            }
        }
        std::thread::sleep(Duration::from_millis(16));
    }
}

fn probe(rects: &[DesktopRect]) -> Option<()> {
    let mut cursor = POINT::default();
    // SAFETY: read only the current cursor position.
    unsafe { GetCursorPos(&mut cursor) }.ok()?;
    let start = Instant::now();
    let frozen = capture::freeze().ok()??;
    let elapsed = start.elapsed();
    if !frozen.screens().map(|(r, _)| r).eq(rects.iter().copied()) {
        return None;
    }
    let origin = frozen.bounds();
    let mut mismatches = 0usize;
    for &rect in rects {
        let shot = frozen.copy_rect(rect).ok()?;
        for (i, pixel) in shot.bgra.as_chunks::<4>().0.iter().enumerate() {
            let x = rect.left.abs_diff(origin.left) + (i % rect.width() as usize) as u32;
            let y = rect.top.abs_diff(origin.top) + (i / rect.width() as usize) as u32;
            mismatches += usize::from(*pixel != color(x, y));
        }
    }
    let p = Point {
        x: cursor.x,
        y: cursor.y,
    };
    let cursor_ok = rects.iter().any(|r| r.contains(p))
        && frozen.pixel(p) == Some(color(p.x.abs_diff(origin.left), p.y.abs_diff(origin.top)));
    println!(
        "screens={} freeze_us={} mismatches={mismatches} cursor_ok={cursor_ok}",
        rects.len(),
        elapsed.as_micros()
    );
    (mismatches == 0 && cursor_ok).then_some(())
}

fn run(auto: bool) -> Option<()> {
    // https://learn.microsoft.com/windows/win32/api/winuser/nf-winuser-setprocessdpiawarenesscontext
    // SAFETY: this example has no helper manifest. Set PMv2 before creating UI.
    unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) }.ok()?;
    if !capture::input_desktop() {
        return None;
    }
    let rects = capture::monitors().ok()?;
    ORIGIN.set((
        rects.iter().map(|r| r.left).min()?,
        rects.iter().map(|r| r.top).min()?,
    ));
    let mut windows = Vec::new();
    windows.try_reserve_exact(rects.len()).ok()?;
    // SAFETY: the class and all HWNDs live on this thread. UpdateWindow
    // synchronously paints each client area before the compositor wait.
    unsafe {
        let class = WNDCLASSW {
            hInstance: GetModuleHandleW(None).ok()?.into(),
            lpfnWndProc: Some(window),
            hCursor: LoadCursorW(None, IDC_ARROW).ok()?,
            lpszClassName: w!("FinalTools.ShotPattern"),
            ..Default::default()
        };
        if RegisterClassW(&class) == 0 {
            return None;
        }
        for &r in &rects {
            let hwnd = CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
                class.lpszClassName,
                w!("FT-SHOT-TEST-ACTIONS"),
                WS_POPUP,
                r.left,
                r.top,
                r.width(),
                r.height(),
                None,
                None,
                Some(class.hInstance),
                None,
            )
            .ok()?;
            windows.push(Pattern(hwnd));
            if auto {
                SetWindowPos(
                    hwnd,
                    Some(HWND_TOPMOST),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOSIZE | SWP_NOMOVE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
                )
                .ok()?;
            } else {
                let _ = ShowWindow(hwnd, SW_SHOW);
            }
            if !InvalidateRect(Some(hwnd), None, false).as_bool()
                || !UpdateWindow(hwnd).as_bool()
                || FAILED.get()
            {
                return None;
            }
        }
        if auto {
            wait_for_pattern(&windows, &rects)?;
            return probe(&rects);
        }
        if std::env::args_os().any(|arg| arg == "--fixture") {
            // The measurement host owns stdin. EOF tears down the fixture
            // even when that host terminates without an orderly shutdown.
            let _ = SetForegroundWindow(windows[0].0);
            let hwnd = (windows[0].0).0 as usize;
            std::thread::spawn(move || {
                let _ = std::io::stdin().read_line(&mut String::new());
                let _ = PostMessageW(Some(HWND(hwnd as *mut _)), WM_CLOSE, WPARAM(0), LPARAM(0));
            });
            wait_for_pattern(&windows, &rects)?;
            println!("{hwnd}");
        }
        let mut message = MSG::default();
        loop {
            match GetMessageW(&mut message, None, 0, 0).0 {
                -1 => return None,
                0 => return (!FAILED.get()).then_some(()),
                _ => {
                    DispatchMessageW(&message);
                }
            }
        }
    }
}

fn main() -> ExitCode {
    if run(std::env::args_os().any(|arg| arg == "--probe")).is_some() {
        ExitCode::SUCCESS
    } else {
        eprintln!("shot-pattern failed");
        ExitCode::FAILURE
    }
}
