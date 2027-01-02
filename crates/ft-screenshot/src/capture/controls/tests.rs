//! Only windows made here are ever asked, never those of the user. They stay
//! outside every screen and never take the focus.
use super::*;
use ft_shot_core::region::Monitor;
use windows::{
    core::{w, PCWSTR},
    Win32::{
        Foundation::{LRESULT, WPARAM},
        System::LibraryLoader::GetModuleHandleW,
        UI::WindowsAndMessaging::*,
    },
};

const FAR: i32 = -20_000;

fn at(x: i32, y: i32, width: i32, height: i32) -> DesktopRect {
    DesktopRect {
        left: x,
        top: y,
        right: x + width,
        bottom: y + height,
    }
}

fn source(index: usize, program: u32) -> Source {
    Source {
        index,
        window: index,
        program: Program {
            id: program,
            started: 1,
        },
        frame: at(0, 0, 9, 9),
    }
}

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

/// Each window takes its time and tells its own number.
type Calls = Arc<Mutex<Vec<usize>>>;
type Ask = Box<dyn FnMut(&Source) -> Answer>;
fn slowly(calls: &Calls, times: &'static [u64]) -> impl FnOnce() -> Option<Ask> + Send + 'static {
    let calls = calls.clone();
    move || {
        Some(Box::new(move |s: &Source| {
            calls.lock().unwrap().push(s.index);
            std::thread::sleep(ms(times[s.index]));
            Answer::Told(vec![at(s.index as i32, 0, 50, 50)])
        }))
    }
}

fn wait_for_a_call(calls: &Calls) {
    while calls.lock().unwrap().is_empty() {
        std::thread::sleep(ms(1));
    }
}

/// Whatever comes until the thread is done.
fn all(reading: Reading) -> Vec<usize> {
    let told = reading.answers.iter();
    told.map(|(i, r)| {
        assert_eq!(r, [at(i as i32, 0, 50, 50)]);
        i
    })
    .collect()
}

#[test]
fn a_new_program_is_asked_once_more_and_a_known_one_is_not() {
    let (mut reader, calls) = (Reader::default(), Calls::default());
    let mut ask = || {
        let began = Instant::now();
        let windows = vec![source(0, 1), source(1, 2)];
        let reading = reader.ask(windows, began, slowly(&calls, &[1, 1])).unwrap();
        (all(reading), began.elapsed())
    };
    let (told, took) = ask();
    assert_eq!(told, [0, 1, 0, 1]);
    assert!(took >= AGAIN);
    assert_eq!(ask().0, [0, 1]);
    assert_eq!(*calls.lock().unwrap(), [0, 1, 0, 1, 0, 1]);
}

/// The time of a capture can be over for a window that is not slow at all.
#[test]
fn being_late_in_the_order_is_not_being_slow() {
    let (mut reader, calls) = (Reader::default(), Calls::default());
    let windows = || vec![source(0, 1), source(1, 2), source(2, 3)];
    let times = &[600, 600, 1];
    let first = reader.ask(windows(), Instant::now(), slowly(&calls, times));
    assert_eq!(all(first.unwrap()), [0]);
    assert_eq!(*calls.lock().unwrap(), [0, 1]);
    assert!(lock(&reader.memory).slow.is_empty());
    let second = vec![source(1, 2), source(2, 3)];
    let second = reader.ask(second, Instant::now(), slowly(&calls, times));
    assert_eq!(all(second.unwrap())[..2], [1, 2]);
}

#[test]
fn a_slow_program_is_not_asked_again_and_holds_nothing_up() {
    let (mut reader, calls) = (Reader::default(), Calls::default());
    let windows = || vec![source(0, 1), source(1, 1), source(2, 2)];
    let times = &[1400, 1, 1];
    let first = reader.ask(windows(), Instant::now(), slowly(&calls, times));
    wait_for_a_call(&calls);
    drop(first.unwrap());
    // It is being asked at this moment.
    let began = Instant::now();
    let second = reader.ask(windows(), began, slowly(&calls, times)).unwrap();
    let told = second.answers.recv_timeout(ms(500)).unwrap();
    assert_eq!(told.0, 2);
    assert!(lock(&reader.memory).slow.is_empty());
    drop(second);
    // Too long by now, and still not back.
    std::thread::sleep(ms(1000));
    assert!(reader
        .ask(vec![source(1, 1)], Instant::now(), slowly(&calls, times))
        .is_none());
    assert_eq!(lock(&reader.memory).slow, [source(0, 1).program]);
    std::thread::sleep(ms(500));
    assert!(lock(&reader.memory).open.is_empty());
    assert!(reader
        .ask(vec![source(1, 1)], Instant::now(), slowly(&calls, times))
        .is_none());
    // The same number, but another process.
    let mut other = source(1, 1);
    other.program.started = 2;
    assert!(reader
        .ask(vec![other], Instant::now(), slowly(&calls, times))
        .is_some());
}

#[test]
fn no_window_is_begun_once_nobody_waits() {
    let (mut reader, calls) = (Reader::default(), Calls::default());
    let windows = || vec![source(0, 1), source(1, 2)];
    let times = &[400, 1];
    let reading = reader.ask(windows(), Instant::now(), slowly(&calls, times));
    let reading = reading.unwrap();
    wait_for_a_call(&calls);
    reading.stop();
    // What was begun is still told.
    assert_eq!(all(reading), [0]);
    assert_eq!(*calls.lock().unwrap(), [0]);
    let late = Instant::now() - LIMIT;
    let reading = reader.ask(windows(), late, slowly(&calls, times));
    assert!(all(reading.unwrap()).is_empty());
}

#[test]
fn a_hung_program_is_left_alone_and_a_closed_window_is_not_held_against_it() {
    let mut reader = Reader::default();
    let connect = || {
        Some(|s: &Source| match s.index {
            0 => Answer::Hung,
            _ => Answer::Nothing,
        })
    };
    let windows = vec![source(0, 1), source(1, 2)];
    let reading = reader.ask(windows, Instant::now(), connect).unwrap();
    assert!(all(reading).is_empty());
    let memory = lock(&reader.memory);
    assert_eq!(memory.slow, [source(0, 1).program]);
    assert!(memory.known.is_empty());
}

#[test]
fn the_window_under_the_cursor_comes_first_and_hidden_ones_never() {
    let layout = Layout::new(vec![Monitor {
        rect: at(0, 0, 1000, 800),
        dpi: 96,
    }])
    .unwrap();
    let window = |frame| TopLevel {
        frame,
        kind: Kind::Window { maximized: false },
    };
    let windows = [
        window(at(0, 0, 400, 400)),
        window(at(100, 100, 100, 100)),
        window(at(300, 300, 400, 400)),
        window(at(600, 0, 100, 100)),
        TopLevel {
            frame: at(0, 0, 1000, 800),
            kind: Kind::Backdrop,
        },
    ];
    let from = |x, y| order(&layout, &windows, Some(Point { x, y }));
    assert_eq!(order(&layout, &windows, None), [0, 2, 3]);
    assert_eq!(from(150, 150), [0, 2, 3]);
    assert_eq!(from(350, 350), [0, 2, 3]);
    assert_eq!(from(650, 50), [3, 0, 2]);
    assert_eq!(from(450, 450), [2, 0, 3]);
    assert_eq!(from(900, 700), [0, 2, 3]);
}

const CLASS: PCWSTR = w!("FinalTools.Screenshot.ControlsTest");

unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    DefWindowProcW(h, m, w, l)
}

/// UI Automation itself, on a window with one button that can be seen and one
/// that cannot.
#[test]
fn the_system_tells_where_the_buttons_are() {
    let _guard = crate::pin_window::NATIVE_TEST
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let button = |parent, x, style| unsafe {
        let style = WS_CHILD | style;
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("BUTTON"),
            w!("x"),
            style,
            x,
            30,
            120,
            40,
            Some(parent),
            None,
            None,
            None,
        )
        .unwrap()
    };
    let window = unsafe {
        let instance = GetModuleHandleW(None).unwrap();
        RegisterClassW(&WNDCLASSW {
            hInstance: instance.into(),
            lpszClassName: CLASS,
            lpfnWndProc: Some(proc),
            ..Default::default()
        });
        CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            CLASS,
            None,
            WS_POPUP,
            FAR,
            FAR,
            400,
            200,
            None,
            None,
            Some(instance.into()),
            None,
        )
        .unwrap()
    };
    button(window, 20, WS_VISIBLE);
    button(window, 200, WINDOW_STYLE(0));
    let _ = unsafe { ShowWindow(window, SW_SHOWNOACTIVATE) };
    let there = at(FAR, FAR, 400, 200);
    let ask = |frame| {
        let source = Source {
            window: window.0 as usize,
            frame,
            ..source(0, 1)
        };
        let asking = std::thread::spawn(move || System::connect().unwrap()(&source));
        // The window belongs to this thread, which has to answer.
        while !asking.is_finished() {
            let mut msg = MSG::default();
            while unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE) }.as_bool() {
                unsafe { DispatchMessageW(&msg) };
            }
            std::thread::sleep(ms(1));
        }
        asking.join().unwrap()
    };
    let Answer::Told(told) = ask(there) else {
        panic!("no answer");
    };
    let wanted = at(FAR + 20, FAR + 30, 120, 40);
    assert!(told.iter().all(|r| *r == wanted), "{told:?}");
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(matches!(ask(at(FAR, FAR, 401, 200)), Answer::Nothing));
    unsafe { DestroyWindow(window) }.unwrap();
    assert!(matches!(ask(there), Answer::Nothing));
}
