//! Everything here runs on an unnamed window station with a clipboard and a
//! desktop of its own, never on those of the user. A test starts itself there,
//! and a process it starts in turn proves where it is before the program is.
#![allow(dead_code)]

use ft_shot_core::{
    settings::{Context, Settings},
    wire::{body_len, Action, FromHelper, ToHelper, VERSION},
};
use std::{
    ffi::c_void,
    io::{Read, Write},
    process::{Child, ChildStdin, Command, Stdio},
    sync::{mpsc, Mutex},
    time::Duration,
};
use windows::{
    core::{w, BOOL, PCWSTR, PWSTR},
    Win32::{
        Foundation::{CloseHandle, HANDLE},
        System::{
            StationsAndDesktops::*,
            Threading::{
                GetCurrentThreadId, GetExitCodeProcess, TerminateProcess, WaitForSingleObject,
                PROCESS_INFORMATION, STARTUPINFOW,
            },
        },
    },
};

// Declared here because the bindings want a feature that nothing else needs.
#[link(name = "user32")]
unsafe extern "system" {
    fn CreateWindowStationW(name: PCWSTR, flags: u32, access: u32, _: *const c_void) -> HWINSTA;
    fn CreateDesktopW(
        name: PCWSTR,
        _: *const c_void,
        _: *const c_void,
        flags: u32,
        access: u32,
        _: *const c_void,
    ) -> HDESK;
}
#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateProcessW(
        program: PCWSTR,
        line: PWSTR,
        _: *const c_void,
        _: *const c_void,
        inherit: BOOL,
        flags: u32,
        environment: *const c_void,
        folder: PCWSTR,
        startup: *const STARTUPINFOW,
        made: *mut PROCESS_INFORMATION,
    ) -> BOOL;
}

/// Names the station on the way into it.
const STATION: &str = "FT_SHOT_TEST_STATION";
pub const HELPER: &str = env!("CARGO_BIN_EXE_ft-screenshot");

fn name(object: HANDLE) -> String {
    let mut buf = [0u16; 128];
    unsafe {
        let size = size_of_val(&buf) as u32;
        GetUserObjectInformationW(object, UOI_NAME, Some(buf.as_mut_ptr().cast()), size, None)
            .unwrap();
    }
    let end = buf.iter().position(|&c| c == 0).unwrap();
    String::from_utf16_lossy(&buf[..end])
}

/// Station and desktop of this thread.
fn place() -> String {
    unsafe {
        let station = GetProcessWindowStation().unwrap();
        let desktop = GetThreadDesktop(GetCurrentThreadId()).unwrap();
        format!("{}\\{}", name(HANDLE(station.0)), name(HANDLE(desktop.0)))
    }
}

/// Panics on any process that is not on the private station.
pub fn check_station() {
    let expected = std::env::var(STATION).expect("started by its own test only");
    assert!(!expected.starts_with("WinSta0"));
    assert_eq!(place(), expected);
}

/// One at a time: within a logon session, every unnamed station is the same one.
static STATION_USE: Mutex<()> = Mutex::new(());

/// Runs `test` of this file on a station of its own and expects it to pass.
pub fn on_private_station(test: &str) {
    let _guard = STATION_USE.lock().unwrap_or_else(|e| e.into_inner());
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    unsafe {
        let own = GetProcessWindowStation().unwrap();
        let station = CreateWindowStationW(PCWSTR::null(), 0, 0x37f, std::ptr::null());
        assert!(!station.is_invalid());
        // The desktop goes to the station of the process. No thread moves.
        SetProcessWindowStation(station).unwrap();
        let null = std::ptr::null;
        let desktop = CreateDesktopW(w!("ft-shot"), null(), null(), 0, 0x1000_0000, null());
        SetProcessWindowStation(own).unwrap();
        assert!(!desktop.is_invalid());
        let place = format!("{}\\ft-shot", name(HANDLE(station.0)));
        // Inherited by the new process.
        std::env::set_var(STATION, &place);
        let program = std::env::current_exe().unwrap();
        let program = program.to_str().unwrap();
        let mut line = wide(&format!(
            "\"{program}\" --exact {test} --ignored --nocapture --test-threads=1"
        ));
        let mut place = wide(&place);
        let startup = STARTUPINFOW {
            cb: size_of::<STARTUPINFOW>() as u32,
            lpDesktop: PWSTR(place.as_mut_ptr()),
            ..Default::default()
        };
        let mut made = PROCESS_INFORMATION::default();
        CreateProcessW(
            PCWSTR(wide(program).as_ptr()),
            PWSTR(line.as_mut_ptr()),
            null(),
            null(),
            true.into(),
            0,
            null(),
            PCWSTR::null(),
            &startup,
            &mut made,
        )
        .unwrap();
        WaitForSingleObject(made.hProcess, 60_000);
        let mut code = 0;
        GetExitCodeProcess(made.hProcess, &mut code).unwrap();
        let _ = TerminateProcess(made.hProcess, 1);
        let _ = CloseHandle(made.hThread);
        let _ = CloseHandle(made.hProcess);
        assert_eq!(code, 0, "{test}");
    }
}

/// The whole program and the host's side of the protocol.
pub struct Helper {
    pub child: Child,
    input: Option<ChildStdin>,
    pub said: mpsc::Receiver<FromHelper>,
}

impl Helper {
    pub fn new(args: &[&str]) -> Self {
        let mut child = Command::new(HELPER)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let mut pipe = child.stdout.take().unwrap();
        let (tx, said) = mpsc::channel();
        std::thread::spawn(move || {
            let mut header = [0; 4];
            while pipe.read_exact(&mut header).is_ok() {
                let mut bytes = header.to_vec();
                bytes.resize(4 + body_len(&header).unwrap(), 0);
                pipe.read_exact(&mut bytes[4..]).unwrap();
                if tx.send(FromHelper::decode(&bytes).unwrap()).is_err() {
                    break;
                }
            }
        });
        let input = child.stdin.take();
        let mut helper = Self { child, input, said };
        helper.send(ToHelper::Hello { version: VERSION });
        assert_eq!(helper.next(), FromHelper::Ready {});
        helper
    }

    pub fn send(&mut self, message: ToHelper) {
        let bytes = message.encode().unwrap();
        self.input.as_mut().unwrap().write_all(&bytes).unwrap();
    }

    pub fn run(&mut self, action: Action) {
        self.send(ToHelper::Run {
            action,
            trigger_window: 0,
            settings: Box::new(Settings::defaults(&Context {
                pictures: r"C:\Pictures",
                videos: r"C:\Videos",
                installed: &|_| false,
            })),
            ends: Vec::new(),
            program: None,
        });
    }

    #[track_caller]
    pub fn next(&self) -> FromHelper {
        self.said.recv_timeout(Duration::from_secs(5)).unwrap()
    }

    /// The picture was read. It waits for a desktop with a user, which this
    /// station does not have.
    pub fn waits(&self, time: Duration) {
        let said = self.said.recv_timeout(time);
        assert_eq!(said, Err(mpsc::RecvTimeoutError::Timeout));
    }

    /// The host is gone.
    pub fn end(mut self) {
        self.input = None;
        assert!(self.child.wait().unwrap().success());
    }
}

impl Drop for Helper {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The program is started in the same way as this probe.
pub fn check_children() {
    check_station();
    let probe = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "probe", "--ignored"])
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(probe.status.success(), "a child process left the station");
}

/// Each `station::<name>` runs only there, started by the test `<name>`.
macro_rules! on_private_stations {
    ($($name:ident)+) => {
        $(#[test]
        fn $name() {
            crate::kit::on_private_station(concat!("station::", stringify!($name)));
        })+

        #[test]
        #[ignore = "started by the other tests on a private station"]
        fn probe() {
            crate::kit::check_station();
        }

        mod station {
            $(#[test]
            #[ignore = "started by its own test on a private station"]
            fn $name() {
                crate::kit::check_children();
                super::on_station::$name();
            })+
        }
    };
}

pub(crate) use on_private_stations;
