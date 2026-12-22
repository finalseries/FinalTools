//! Only windows made here are ever queried, never those of the user. They
//! stay outside every screen and never take the focus.
use super::*;
use ft_shot_core::{
    region::{Monitor, Point, Purpose, Region},
    settings::Selection,
};
use std::{
    cell::{Cell, RefCell},
    sync::mpsc,
    time::Duration,
};
use windows::{
    core::{w, PCWSTR},
    Win32::{
        Foundation::{COLORREF, LPARAM, LRESULT, WPARAM},
        System::LibraryLoader::GetModuleHandleW,
    },
};

const CLASS: PCWSTR = w!("FinalTools.Screenshot.WindowsTest");
const CONTROL: u32 = WM_APP + 7;
const FAR: i32 = -20_000;

thread_local! {
    static SEEN: RefCell<Vec<u32>> = const { RefCell::new(Vec::new()) };
}

unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    SEEN.with_borrow_mut(|seen| seen.push(m));
    DefWindowProcW(h, m, w, l)
}

struct Window(HWND);
impl Drop for Window {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.0);
        }
    }
}

impl Window {
    fn new(ex: WINDOW_EX_STYLE, style: WINDOW_STYLE, r: DesktopRect, parent: Option<HWND>) -> Self {
        unsafe {
            let instance = GetModuleHandleW(None).unwrap();
            // Fails from the second window on, which is fine.
            RegisterClassW(&WNDCLASSW {
                hInstance: instance.into(),
                lpszClassName: CLASS,
                lpfnWndProc: Some(proc),
                ..Default::default()
            });
            let ex = ex | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
            let (width, height) = (r.width(), r.height());
            Self(
                CreateWindowExW(
                    ex,
                    CLASS,
                    None,
                    style,
                    r.left,
                    r.top,
                    width,
                    height,
                    parent,
                    None,
                    Some(instance.into()),
                    None,
                )
                .unwrap(),
            )
        }
    }

    fn popup(ex: WINDOW_EX_STYLE, r: DesktopRect) -> Self {
        let window = Self::new(ex, WS_POPUP, r, None);
        window.show(SW_SHOWNOACTIVATE);
        window
    }

    fn show(&self, how: SHOW_WINDOW_CMD) {
        unsafe {
            let _ = ShowWindow(self.0, how);
        }
    }
}

fn at(x: i32, y: i32, width: i32, height: i32) -> DesktopRect {
    DesktopRect {
        left: FAR + x,
        top: FAR + y,
        right: FAR + x + width,
        bottom: FAR + y + height,
    }
}

/// A made-up monitor where the test windows are.
fn far() -> Layout {
    Layout::new(vec![Monitor {
        rect: at(0, 0, 1000, 800),
        dpi: 96,
    }])
    .unwrap()
}

/// As if another process had made the test windows.
fn outside(layout: &Layout) -> Desktop<'_> {
    Desktop {
        layout,
        pins: &[],
        process: 0,
        shell: HWND::default(),
        shell_thread: 0,
    }
}

fn lock() -> std::sync::MutexGuard<'static, ()> {
    crate::pin_window::NATIVE_TEST
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

fn handle(n: usize) -> HWND {
    HWND(n as *mut _)
}

#[test]
fn a_walk_never_returns_a_partial_or_endless_list() {
    let list = |n: &[usize]| Some(n.iter().map(|&n| handle(n)).collect::<Vec<_>>());
    let run = |script: &[Result<usize, ()>]| {
        let mut left = script.iter();
        let step = |_| left.next().map(|r| r.map(handle)).transpose();
        walk(step).unwrap()
    };
    assert_eq!(run(&[]), list(&[]));
    assert_eq!(run(&[Ok(3), Ok(1), Ok(2)]), list(&[3, 1, 2]));
    assert_eq!(run(&[Ok(3), Ok(1), Err(())]), None);
    assert_eq!(run(&[Err(())]), None);
    assert_eq!(run(&[Ok(3), Ok(1), Ok(3)]), None);
    let count = Cell::new(0);
    let numbered = |up_to: usize| {
        count.set(0);
        walk(|above| {
            assert_eq!(above.map_or(0, |h| h.0 as usize), count.get());
            count.set(count.get() + 1);
            Ok((count.get() <= up_to).then(|| handle(count.get())))
        })
        .unwrap()
        .map(|list| list.len())
    };
    assert_eq!(numbered(LIMIT), Some(LIMIT));
    assert_eq!(numbered(usize::MAX), None);
    assert_eq!(count.get(), LIMIT + 1);
}

#[test]
fn an_order_counts_once_two_walks_agree() {
    let list = |n: usize| Some(vec![handle(n)]);
    for (walks, expected, used) in [
        (vec![list(1), list(1)], list(1), 2),
        (vec![list(1), list(2), list(2)], list(2), 3),
        (vec![None, list(1), list(1)], list(1), 3),
        // A failed walk in between proves nothing about the order.
        (vec![list(1), None, list(1), list(2)], list(2), 4),
        (vec![list(1), None, list(1), list(1)], list(1), 4),
        // Still changing: the last complete one.
        (vec![list(1), list(2), list(3), list(4)], list(4), 4),
        (vec![list(1), list(2), None, None], list(2), 4),
        (vec![None, None, None, None], None, 4),
    ] {
        let mut calls = 0;
        let result = settle(|| {
            calls += 1;
            Ok(walks[calls - 1].clone())
        });
        assert_eq!((result, calls), (Ok(expected), used));
    }
    let failed = settle(|| Err(Notice::OutOfMemory));
    assert_eq!(failed, Err(Notice::OutOfMemory));
}

/// The same calls as for the desktop, inside one window of this test.
#[test]
fn the_system_order_is_front_to_back() {
    let _guard = lock();
    let parent = Window::new(WINDOW_EX_STYLE(0), WS_POPUP, at(0, 0, 90, 90), None);
    let read = || walk(|above| below(Some(parent.0), above)).unwrap();
    assert_eq!(read(), Some(vec![]));
    let [a, b, c] =
        [(); 3].map(|()| Window::new(WINDOW_EX_STYLE(0), WS_CHILD, at(0, 0, 9, 9), Some(parent.0)));
    for (front, order) in [
        (a.0, [a.0, b.0, c.0]),
        (c.0, [c.0, a.0, b.0]),
        (b.0, [b.0, c.0, a.0]),
    ] {
        let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
        if front == a.0 {
            for h in [c.0, b.0] {
                unsafe { SetWindowPos(h, Some(HWND_TOP), 0, 0, 0, 0, flags) }.unwrap();
            }
        }
        unsafe { SetWindowPos(front, Some(HWND_TOP), 0, 0, 0, 0, flags) }.unwrap();
        assert_eq!(read(), Some(order.to_vec()));
    }
    let gone = parent.0;
    drop(parent);
    assert_eq!(walk(|above| below(Some(gone), above)), Ok(None));
    assert_eq!(below(None, Some(a.0)), Err(()));
}

#[test]
fn only_windows_on_screen_that_take_clicks_are_reported() {
    let _guard = lock();
    let layout = far();
    let desktop = outside(&layout);
    let r = at(100, 50, 300, 200);
    let look = |w: &Window| desktop.look(w.0).map(|t| t.frame);
    let plain = Window::popup(WINDOW_EX_STYLE(0), r);
    assert_eq!(look(&plain), Some(r));
    plain.show(SW_HIDE);
    assert_eq!(look(&plain), None);
    plain.show(SW_SHOWNOACTIVATE);
    assert_eq!(look(&plain), Some(r));
    let cloak = |on: u32| unsafe {
        let value = std::ptr::addr_of!(on).cast();
        DwmSetWindowAttribute(plain.0, DWMWA_CLOAK, value, 4).unwrap();
    };
    cloak(1);
    assert_eq!(look(&plain), None);
    cloak(0);
    assert_eq!(look(&plain), Some(r));
    plain.show(SW_SHOWMINNOACTIVE);
    assert_eq!(look(&plain), None);

    for (width, height, reported) in [(3, 3, true), (2, 9, false), (9, 2, false)] {
        let r = at(0, 0, width, height);
        let tiny = Window::popup(WINDOW_EX_STYLE(0), r);
        assert_eq!(look(&tiny), reported.then_some(r));
    }
    for (ex, alpha, reported) in [
        (WS_EX_LAYERED, Some(255), true),
        (WS_EX_LAYERED, Some(1), true),
        (WS_EX_LAYERED, Some(0), false),
        // Never given any content, like a window drawn pixel by pixel.
        (WS_EX_LAYERED, None, true),
        (WS_EX_LAYERED | WS_EX_TRANSPARENT, Some(255), false),
        (WS_EX_TRANSPARENT, None, true),
    ] {
        let window = Window::popup(ex, r);
        if let Some(alpha) = alpha {
            unsafe { SetLayeredWindowAttributes(window.0, COLORREF(0), alpha, LWA_ALPHA) }.unwrap();
        }
        assert_eq!(look(&window), reported.then_some(r), "{ex:?} {alpha:?}");
    }
    let gone = plain.0;
    drop(plain);
    assert!(desktop.look(gone).is_none());
}

#[test]
fn the_frame_leaves_out_the_shadow_and_the_resize_borders() {
    let _guard = lock();
    let layout = far();
    let window = Window::new(
        WINDOW_EX_STYLE(0),
        WS_OVERLAPPEDWINDOW,
        at(100, 50, 400, 300),
        None,
    );
    window.show(SW_SHOWNOACTIVATE);
    let mut outer = RECT::default();
    unsafe { GetWindowRect(window.0, &mut outer) }.unwrap();
    let frame = outside(&layout).look(window.0).unwrap().frame;
    assert!(frame.left > outer.left && frame.right < outer.right);
    assert!(frame.top >= outer.top && frame.bottom < outer.bottom);
}

#[test]
fn own_windows_never_show_up_except_the_picture_of_a_pin() {
    let _guard = lock();
    let layout = far();
    let r = at(100, 50, 300, 200);
    let [pin, other] = [(); 2].map(|()| Window::popup(WS_EX_LAYERED, r));
    let picture = at(102, 52, 296, 196);
    let own = |pins| Desktop {
        pins,
        process: unsafe { GetCurrentProcessId() },
        ..outside(&layout)
    };
    let pins = [(pin.0, picture)];
    let desktop = own(&pins);
    assert!(desktop.look(pin.0).unwrap().frame == picture);
    assert!(desktop.look(other.0).is_none());
    pin.show(SW_HIDE);
    assert!(desktop.look(pin.0).is_none());
    pin.show(SW_SHOWNOACTIVATE);
    let pins = [(pin.0, at(102, 52, 2, 196))];
    assert!(own(&pins).look(pin.0).is_none());
}

#[test]
fn the_shell_and_its_wallpaper_are_the_backdrop() {
    let _guard = lock();
    let layout = far();
    let screen = layout.bounds();
    let shell = Window::popup(WINDOW_EX_STYLE(0), at(0, 0, 10, 10));
    let wallpaper = Window::popup(WINDOW_EX_STYLE(0), screen);
    let menu = Window::popup(WINDOW_EX_STYLE(0), at(0, 0, 999, 800));
    let thread = unsafe { GetWindowThreadProcessId(shell.0, None) };
    let desktop = Desktop {
        shell: shell.0,
        shell_thread: thread,
        ..outside(&layout)
    };
    let backdrop = |desktop: &Desktop, w: &Window| {
        let Some(found) = desktop.look(w.0) else {
            panic!("not reported");
        };
        found.kind == Kind::Backdrop
    };
    assert!(backdrop(&desktop, &shell));
    assert!(backdrop(&desktop, &wallpaper));
    assert!(!backdrop(&desktop, &menu));
    // A full-screen program is an ordinary window.
    let other = Desktop {
        shell: shell.0,
        shell_thread: thread + 1,
        ..outside(&layout)
    };
    assert!(!backdrop(&other, &wallpaper));
    assert!(!backdrop(&outside(&layout), &wallpaper));
}

#[test]
fn a_maximized_window_is_told_apart() {
    let _guard = lock();
    let layout = far();
    let window = Window::popup(WINDOW_EX_STYLE(0), at(0, 0, 90, 90));
    let maximized = || {
        let kind = outside(&layout).look(window.0).unwrap().kind;
        kind == Kind::Window { maximized: true }
    };
    assert!(!maximized());
    // Only the state. Really maximizing would cover a screen of the user.
    unsafe {
        let style = GetWindowLongPtrW(window.0, GWL_STYLE);
        SetWindowLongPtrW(window.0, GWL_STYLE, style | WS_MAXIMIZE.0 as isize);
    }
    assert!(maximized());
}

#[test]
fn later_moves_do_not_change_what_was_read() {
    let _guard = lock();
    let layout = far();
    let r = at(100, 100, 200, 100);
    let window = Window::popup(WINDOW_EX_STYLE(0), r);
    let list = [outside(&layout).look(window.0).unwrap()];
    let purpose = Purpose::Capture(Selection::Toolbar);
    let region = Region::with_windows(layout, purpose, &list).unwrap();
    unsafe { MoveWindow(window.0, FAR + 600, FAR + 600, 200, 100, false) }.unwrap();
    let inside = Point {
        x: FAR + 150,
        y: FAR + 150,
    };
    assert_eq!(region.candidate(inside), Some(r));
    drop(window);
    assert_eq!(region.candidate(inside), Some(r));
}

fn pump() {
    let mut msg = MSG::default();
    while unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE) }.as_bool() {
        unsafe { DispatchMessageW(&msg) };
    }
}

/// A sent message would block here, and a posted one would be seen later.
#[test]
fn a_window_that_answers_nothing_is_read_without_a_message() {
    let _guard = lock();
    let (ready, window) = mpsc::channel();
    let (release, wait) = mpsc::channel::<()>();
    let owner = std::thread::spawn(move || {
        let r = at(100, 50, 300, 200);
        let window = Window::popup(WS_EX_LAYERED, r);
        unsafe { SetLayeredWindowAttributes(window.0, COLORREF(0), 255, LWA_ALPHA) }.unwrap();
        let parent = Window::new(WINDOW_EX_STYLE(0), WS_POPUP, r, None);
        let _child = Window::new(WINDOW_EX_STYLE(0), WS_CHILD, r, Some(parent.0));
        for _ in 0..10 {
            pump();
            std::thread::sleep(Duration::from_millis(10));
        }
        SEEN.take();
        ready
            .send((window.0 .0 as usize, parent.0 .0 as usize))
            .unwrap();
        // Alive, but without a message loop.
        let _ = wait.recv();
        pump();
        SEEN.take()
    });
    let (window, parent) = window.recv().unwrap();
    let (done, result) = mpsc::channel();
    std::thread::spawn(move || {
        let layout = far();
        let desktop = outside(&layout);
        let found = (0..200).all(|_| {
            let children = settle(|| walk(|above| below(Some(handle(parent)), above)));
            children.unwrap().unwrap().len() == 1 && desktop.look(handle(window)).is_some()
        });
        // Shows that a message would have been noticed.
        unsafe { SendNotifyMessageW(handle(window), CONTROL, WPARAM(0), LPARAM(0)) }.unwrap();
        done.send(found).unwrap();
    });
    let found = result.recv_timeout(Duration::from_secs(10));
    drop(release);
    assert_eq!(found, Ok(true));
    assert_eq!(owner.join().unwrap(), [CONTROL]);
}
