//! Desktop acceptance only. Run beside the matching helper under the desktop lock.
use ft_shot_core::{
    settings::{Context, Settings},
    wire::{body_len, Action, FromHelper, ToHelper, VERSION},
};
use std::{
    io::{Read, Write},
    os::windows::io::AsRawHandle,
    process::{Child, Command, Stdio},
    sync::mpsc::{self, Receiver},
    time::{Duration, Instant},
};
use windows::Win32::{
    Foundation::{HANDLE, HWND, LPARAM, WAIT_OBJECT_0, WPARAM},
    System::Threading::{TerminateProcess, WaitForSingleObject},
    UI::{
        Input::KeyboardAndMouse::VK_ESCAPE,
        WindowsAndMessaging::{
            AllowSetForegroundWindow, GetForegroundWindow, GetSystemMetrics,
            GetWindowThreadProcessId, IsWindow, PostMessageW, SM_CXSCREEN, SM_CYSCREEN,
            SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, WM_KEYDOWN, WM_LBUTTONUP,
        },
    },
};

mod region;

struct Host {
    child: Child,
    replies: Receiver<FromHelper>,
}

impl Drop for Host {
    fn drop(&mut self) {
        if self.child.try_wait().ok().flatten().is_none() {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

impl Host {
    fn spawn(args: &[&str]) -> Self {
        let exe = std::env::current_exe().unwrap();
        let helper = exe
            .parent()
            .unwrap()
            .parent()
            .unwrap()
            .join("ft-screenshot.exe");
        let (tx, replies) = mpsc::channel();
        let mut child = Command::new(helper)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let mut pipe = child.stdout.take().unwrap();
        let host = Self { child, replies };
        std::thread::spawn(move || {
            let mut header = [0; 4];
            while pipe.read_exact(&mut header).is_ok() {
                let mut bytes = vec![0; 4 + body_len(&header).unwrap()];
                bytes[..4].copy_from_slice(&header);
                pipe.read_exact(&mut bytes[4..]).unwrap();
                if tx.send(FromHelper::decode(&bytes).unwrap()).is_err() {
                    break;
                }
            }
        });
        host
    }

    fn ready() -> Self {
        let mut host = Self::spawn(&[]);
        host.send(ToHelper::Hello { version: VERSION });
        assert_eq!(host.next(), FromHelper::Ready {});
        host
    }

    fn send(&mut self, msg: ToHelper) {
        self.child
            .stdin
            .as_mut()
            .unwrap()
            .write_all(&msg.encode().unwrap())
            .unwrap();
    }

    fn next(&self) -> FromHelper {
        self.replies.recv_timeout(Duration::from_secs(5)).unwrap()
    }

    fn run(&mut self, action: Action) -> Instant {
        let mut settings = Settings::defaults(&Context {
            pictures: r"C:\Pictures",
            videos: r"C:\Videos",
            installed: &|_| false,
        });
        // Exact coordinates must not depend on other windows. The windows
        // walk is the one that turns this on.
        settings.detect_windows = false;
        let request = ToHelper::Run {
            action,
            trigger_window: unsafe { GetForegroundWindow() }.0 as u64,
            settings: Box::new(settings),
            ends: Vec::new(),
            program: None,
        };
        let _ = unsafe { AllowSetForegroundWindow(self.child.id()) };
        let bytes = request.encode().unwrap();
        let sent = Instant::now();
        self.child
            .stdin
            .as_mut()
            .unwrap()
            .write_all(&bytes)
            .unwrap();
        sent
    }

    fn overlay(&self) -> HWND {
        let FromHelper::State(state) = self.next() else {
            panic!("expected overlay")
        };
        assert!(state.overlay);
        let hwnd = HWND(state.overlay_window.unwrap() as *mut _);
        let mut pid = 0;
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
        assert_eq!(pid, self.child.id());
        hwnd
    }

    fn handle(&self) -> HANDLE {
        HANDLE(self.child.as_raw_handle())
    }

    fn wait(&self, millis: u32) {
        assert_eq!(
            unsafe { WaitForSingleObject(self.handle(), millis) },
            WAIT_OBJECT_0
        );
    }

    fn kill(&self, window: HWND) -> f64 {
        let start = Instant::now();
        unsafe { TerminateProcess(self.handle(), 1) }.unwrap();
        self.wait(1500);
        let elapsed = ms(start);
        assert!(!unsafe { IsWindow(Some(window)) }.as_bool());
        elapsed
    }
}

fn ms(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1000.0
}

fn measure() {
    let mut cold = Vec::new();
    let mut run = Vec::new();
    let mut stop = Vec::new();
    for i in 1..=20 {
        let start = Instant::now();
        let mut host = Host::ready();
        let sent = host.run(Action::TestOverlay);
        let window = host.overlay();
        let covered = Instant::now();
        cold.push((covered - start).as_secs_f64() * 1000.0);
        run.push((covered - sent).as_secs_f64() * 1000.0);
        stop.push(host.kill(window));
        println!(
            "{i}: cold={:.2} run={:.2} kill={:.2} ms",
            cold[i - 1],
            run[i - 1],
            stop[i - 1]
        );
    }
    for (label, mut values) in [("cold", cold), ("run", run), ("kill", stop)] {
        values.sort_by(f64::total_cmp);
        println!(
            "{label} n=20 median={:.2} p95={:.2} max={:.2} ms",
            (values[9] + values[10]) / 2.0,
            values[18],
            values[19]
        );
    }
}

fn export(window: HWND) {
    let (left, top, right, bottom) = ft_shot_core::wire::TEST_PIN_BUTTON;
    unsafe {
        let x = GetSystemMetrics(SM_CXSCREEN) / 2 - GetSystemMetrics(SM_XVIRTUALSCREEN)
            + (left + right) / 2;
        let y = GetSystemMetrics(SM_CYSCREEN) / 2 - GetSystemMetrics(SM_YVIRTUALSCREEN)
            + (top + bottom) / 2;
        let point = LPARAM(((y as isize) << 16) | x as isize);
        PostMessageW(Some(window), WM_LBUTTONUP, WPARAM(0), point).unwrap();
    }
}

fn lifecycle() {
    let host = Host::spawn(&["--crash-on-start"]);
    assert_eq!(host.next(), FromHelper::Crashing {});
    host.wait(2000);
    let mut host = Host::ready();
    host.run(Action::TestOverlay);
    export(host.overlay());
    let FromHelper::State(pinned) = host.next() else {
        panic!("missing pin")
    };
    assert_eq!(pinned.pins, 1);
    assert!(!pinned.overlay);
    host.run(Action::TestFailAllocation);
    let window = host.overlay();
    export(window);
    assert_eq!(
        host.next(),
        FromHelper::Notice(ft_shot_core::notice::Notice::OutOfMemory)
    );
    assert!(unsafe { IsWindow(Some(window)) }.as_bool());
    unsafe {
        PostMessageW(
            Some(window),
            WM_KEYDOWN,
            WPARAM(VK_ESCAPE.0 as usize),
            LPARAM(0),
        )
    }
    .unwrap();
    assert_eq!(host.next(), FromHelper::State(pinned));
    host.run(Action::TestCrash);
    host.overlay();
    assert_eq!(host.next(), FromHelper::Crashing {});
    host.wait(2000);
    let mut host = Host::ready();
    host.run(Action::TestHangProcess);
    let window = host.overlay();
    host.send(ToHelper::Ping {});
    assert_eq!(
        host.replies.recv_timeout(Duration::from_millis(1100)),
        Err(mpsc::RecvTimeoutError::Timeout)
    );
    host.kill(window);
    let mut host = Host::ready();
    host.run(Action::TestHangUi);
    let window = host.overlay();
    host.send(ToHelper::Ping {});
    assert_eq!(host.next(), FromHelper::Pong {});
    drop(host.child.stdin.take());
    host.wait(2000);
    assert!(!unsafe { IsWindow(Some(window)) }.as_bool());
    println!("startup crash, allocation failure, panic, heartbeat isolation and EOF passed");
}

fn main() {
    match std::env::args().nth(1).as_deref() {
        Some("region") => region::measure(false),
        Some("region-release") => region::measure(true),
        Some("outputs") => region::verify(false),
        Some("outputs-release") => region::verify(true),
        Some("windows") => region::windows(false),
        Some("windows-release") => region::windows(true),
        Some("measure") => measure(),
        Some("lifecycle") => lifecycle(),
        Some("idle") => {
            let host = Host::ready();
            println!("idle pid={}", host.child.id());
            let start = Instant::now();
            assert_eq!(
                host.replies.recv_timeout(Duration::from_secs(35)).unwrap(),
                FromHelper::IdleExit {}
            );
            host.wait(1500);
            println!("idle_exit after {:.2} ms", ms(start));
        }
        Some("probe") => {
            let mut host = Host::ready();
            host.run(Action::TestHangUi);
            let window = host.overlay();
            println!("overlay pid={} hwnd={}", host.child.id(), window.0 as usize);
            std::thread::sleep(Duration::from_secs(10));
            host.kill(window);
        }
        _ => panic!("expected measure, lifecycle, idle or probe"),
    }
}
