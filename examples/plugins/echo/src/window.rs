//! The least a window needs to be a plug-in's panel (`docs/08-plugins/panel.md`, section 5): top-level, without a frame, on
//! top, and never active, also when it is pressed. FinalTools places it, shows it and hides it. The same window is what a preview
//! beside the results is shown in, also as one of a program the plug-in started ([`alone`], [`of_a_child`]).

use std::ffi::c_void;
use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::{mpsc, OnceLock};

use ft_plugin_guest::core::protocol::Level;
use ft_plugin_guest::Remote;

type Handle = *mut c_void;
type Procedure = unsafe extern "system" fn(Handle, u32, usize, isize) -> isize;

#[repr(C)]
struct Class {
    style: u32,
    procedure: Procedure,
    extra: [i32; 2],
    instance: Handle,
    icon: Handle,
    cursor: Handle,
    background: Handle,
    menu: *const u16,
    name: *const u16,
}

#[link(name = "user32")]
extern "system" {
    fn RegisterClassW(class: *const Class) -> u16;
    fn CreateWindowExW(ex: u32, class: *const u16, title: *const u16, style: u32, x: i32, y: i32, width: i32, height: i32, parent: Handle, menu: Handle, instance: Handle, param: *const c_void) -> Handle;
    fn DefWindowProcW(window: Handle, message: u32, w: usize, l: isize) -> isize;
    fn GetMessageW(message: *mut [usize; 8], window: Handle, first: u32, last: u32) -> i32;
    fn DispatchMessageW(message: *const [usize; 8]) -> isize;
    fn SetProcessDpiAwarenessContext(context: isize) -> i32;
}

#[link(name = "gdi32")]
extern "system" {
    fn CreateSolidBrush(colour: u32) -> Handle;
}

static HOST: OnceLock<Remote> = OnceLock::new();

unsafe extern "system" fn procedure(window: Handle, message: u32, w: usize, l: isize) -> isize {
    const WM_MOUSEACTIVATE: u32 = 0x21;
    const MA_NOACTIVATE: isize = 3;
    const WM_LBUTTONDOWN: u32 = 0x201;
    match message {
        WM_MOUSEACTIVATE => return MA_NOACTIVATE,
        WM_LBUTTONDOWN => {
            if let Some(host) = HOST.get() {
                host.front();
                host.notify("pressed", Level::Info);
            }
            return 0;
        }
        _ => {}
    }
    // SAFETY: the message as it came.
    unsafe { DefWindowProcW(window, message, w, l) }
}

/// What the program is started with to be nothing but such a window: this, and after how many milliseconds it goes (0: it stays).
pub const ALONE: &str = "--window";

/// Such a window in a program of its own, which the plug-in starts: its handle is the line it prints.
pub fn alone(goes_after: u64) -> ! {
    let Some(window) = open(NEVER_ACTIVE) else { std::process::exit(1) };
    println!("{window}");
    if goes_after == 0 {
        loop {
            std::thread::park();
        }
    }
    std::thread::sleep(std::time::Duration::from_millis(goes_after));
    std::process::exit(0)
}

/// That program, started. It ends with this, or with the plug-in.
pub struct OfChild {
    child: Child,
    goes_after: u64,
    window: u64,
}

impl OfChild {
    fn start(goes_after: u64) -> Option<OfChild> {
        let child = Command::new(std::env::current_exe().ok()?).args([ALONE, &goes_after.to_string()]).stdin(Stdio::null()).stdout(Stdio::piped()).spawn().ok()?;
        let mut of = OfChild { child, goes_after, window: 0 };
        let mut line = String::new();
        BufReader::new(of.child.stdout.take()?).read_line(&mut line).ok()?;
        of.window = line.trim().parse().ok()?;
        Some(of)
    }
}

impl Drop for OfChild {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The window of that program: of the one in `last`, if it stays and is still there, or of a new one in its place.
pub fn of_a_child(last: &mut Option<OfChild>, goes_after: u64) -> Option<u64> {
    let stays = |of: &mut OfChild| goes_after == 0 && of.goes_after == 0 && matches!(of.child.try_wait(), Ok(None));
    if !last.as_mut().is_some_and(stays) {
        // The one before ends first.
        *last = None;
        *last = OfChild::start(goes_after);
    }
    last.as_ref().map(|of| of.window)
}

/// Makes the window, hidden, on a thread of its own that sees to it as long as the process lives. Its handle.
pub fn make(host: Remote) -> Option<u64> {
    let _ = HOST.set(host);
    open(NEVER_ACTIVE)
}

/// One that would take the keys once it is pressed, as FinalTools has none: made once, and in `last` from then on.
pub fn active(last: &mut Option<u64>) -> Option<u64> {
    *last = last.or_else(|| open(0));
    *last
}

const NEVER_ACTIVE: u32 = 0x0800_0000;

fn open(how: u32) -> Option<u64> {
    let (to, from) = mpsc::channel();
    std::thread::spawn(move || {
        const PER_MONITOR_V2: isize = -4;
        const TOPMOST_TOOL: u32 = 0x8 | 0x80;
        const WS_POPUP: u32 = 0x8000_0000;
        let name: Vec<u16> = "EchoPanel\0".encode_utf16().collect();
        let null = std::ptr::null_mut();
        // SAFETY: the texts and the class outlive the calls, and the window lives and dies on this thread.
        unsafe {
            SetProcessDpiAwarenessContext(PER_MONITOR_V2);
            // A teal, as 0x00BBGGRR.
            let class = Class { style: 0, procedure, extra: [0; 2], instance: null, icon: null, cursor: null, background: CreateSolidBrush(0x0080_8020), menu: std::ptr::null(), name: name.as_ptr() };
            RegisterClassW(&class);
            let window = CreateWindowExW(TOPMOST_TOOL | how, name.as_ptr(), name.as_ptr(), WS_POPUP, 0, 0, 100, 100, null, null, null, std::ptr::null());
            let _ = to.send(window as usize as u64);
            if window.is_null() {
                return;
            }
            // As long as a `MSG`, and as aligned.
            let mut message = [0usize; 8];
            while GetMessageW(&mut message, null, 0, 0) > 0 {
                DispatchMessageW(&message);
            }
        }
    });
    from.recv().ok().filter(|w| *w != 0)
}
