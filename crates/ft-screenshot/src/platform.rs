use crate::protocol::{self, CRASH_FRAME};
use ft_shot_core::wire::FromHelper;
use std::{
    fs::File,
    os::windows::io::{AsRawHandle, FromRawHandle},
    sync::{
        atomic::{AtomicU32, Ordering},
        Mutex, OnceLock,
    },
};
use windows::core::PCWSTR;
use windows::Win32::{
    Foundation::{HANDLE, HWND, LPARAM, WPARAM},
    Graphics::Gdi::{SetDIBitsToDevice, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HDC},
    Storage::FileSystem::{GetFileType, WriteFile, FILE_TYPE_PIPE},
    System::{
        Console::{GetStdHandle, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE},
        Diagnostics::Debug::{
            SetErrorMode, SetUnhandledExceptionFilter, EXCEPTION_POINTERS, SEM_NOGPFAULTERRORBOX,
        },
        LibraryLoader::GetModuleHandleW,
        Pipes::GetNamedPipeServerProcessId,
        Threading::{ExitProcess, GetCurrentProcess, TerminateProcess},
        WindowsProgramming::QueryUnbiasedInterruptTime,
    },
    UI::{
        HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi},
        Input::KeyboardAndMouse::{MapVirtualKeyW, MAPVK_VK_TO_VSC, VK_ESCAPE},
        WindowsAndMessaging::*,
    },
};

static OUTPUT: OnceLock<File> = OnceLock::new();
static WRITE: Mutex<()> = Mutex::new(());
/// The process that made the pipes, 0 if unknown.
static HOST: AtomicU32 = AtomicU32::new(0);

pub fn install() -> Option<(File, &'static File)> {
    // https://learn.microsoft.com/en-us/windows/win32/api/errhandlingapi/nf-errhandlingapi-seterrormode
    unsafe {
        SetErrorMode(SEM_NOGPFAULTERRORBOX);
        let input = GetStdHandle(STD_INPUT_HANDLE).ok()?;
        let output = GetStdHandle(STD_OUTPUT_HANDLE).ok()?;
        if input == output
            || GetFileType(input) != FILE_TYPE_PIPE
            || GetFileType(output) != FILE_TYPE_PIPE
        {
            return None;
        }
        // An anonymous pipe is a named one underneath.
        // https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-getnamedpipeserverprocessid
        let mut host = 0;
        if GetNamedPipeServerProcessId(input, &mut host).is_ok() {
            HOST.store(host, Ordering::Relaxed);
        }
        // The host transfers two distinct synchronous pipe ends. Only these Files own them.
        let input = File::from_raw_handle(input.0);
        OUTPUT.set(File::from_raw_handle(output.0)).ok()?;
        // https://learn.microsoft.com/en-us/windows/win32/api/errhandlingapi/nf-errhandlingapi-setunhandledexceptionfilter
        SetUnhandledExceptionFilter(Some(exception));
        std::panic::set_hook(Box::new(|_| crash()));
        Some((input, OUTPUT.get()?))
    }
}

/// Whether the user is in a window of the host.
pub fn host_in_front() -> bool {
    let mut process = 0;
    unsafe { GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut process)) };
    process != 0 && process == HOST.load(Ordering::Relaxed)
}

/// Hands the host an Esc that came here although it is in front.
// https://learn.microsoft.com/en-us/windows/win32/inputdev/wm-keydown
pub fn escape_to_host() {
    let mut info = GUITHREADINFO {
        cbSize: size_of::<GUITHREADINFO>() as u32,
        ..Default::default()
    };
    unsafe {
        let front = GetForegroundWindow();
        let mut process = 0;
        let thread = GetWindowThreadProcessId(front, Some(&mut process));
        if process == 0
            || process != HOST.load(Ordering::Relaxed)
            || GetGUIThreadInfo(thread, &mut info).is_err()
        {
            return;
        }
        let focus = if info.hwndFocus.is_invalid() {
            front
        } else {
            info.hwndFocus
        };
        let key = VK_ESCAPE.0;
        let press = MapVirtualKeyW(key.into(), MAPVK_VK_TO_VSC) << 16 | 1;
        for (message, bits) in [(WM_KEYDOWN, press), (WM_KEYUP, press | 0xc000_0000)] {
            let bits = LPARAM(bits as isize);
            let _ = PostMessageW(Some(focus), message, WPARAM(key.into()), bits);
        }
    }
}

pub fn now() -> u64 {
    let mut ticks = 0;
    if !unsafe { QueryUnbiasedInterruptTime(&mut ticks) }.as_bool() {
        crash();
    }
    ticks / 10_000
}

/// The icon of FinalTools in the title bar and the taskbar. The build puts it
/// into the executable as number 1. A test program has none.
// https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-loadimagew
pub fn set_icon(window: HWND) {
    unsafe {
        let Ok(module) = GetModuleHandleW(None) else {
            return;
        };
        let dpi = GetDpiForWindow(window);
        for (kind, width, height) in [
            (ICON_SMALL, SM_CXSMICON, SM_CYSMICON),
            (ICON_BIG, SM_CXICON, SM_CYICON),
        ] {
            let icon = LoadImageW(
                Some(module.into()),
                PCWSTR(std::ptr::without_provenance(1)),
                IMAGE_ICON,
                GetSystemMetricsForDpi(width, dpi),
                GetSystemMetricsForDpi(height, dpi),
                LR_SHARED,
            );
            if let Ok(icon) = icon {
                let (kind, icon) = (WPARAM(kind as usize), LPARAM(icon.0 as isize));
                SendMessageW(window, WM_SETICON, Some(kind), Some(icon));
            }
        }
    }
}

/// Copies top-down BGRA rows to the upper left corner of a window.
// https://learn.microsoft.com/en-us/windows/win32/api/wingdi/nf-wingdi-setdibitstodevice
pub fn draw_pixels(dc: HDC, width: i32, height: i32, bgra: &[u8]) {
    assert_eq!(bgra.len(), width as usize * height as usize * 4);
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
    // SAFETY: the buffer has exactly the pixels that the header describes.
    unsafe {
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
            bgra.as_ptr().cast(),
            &info,
            DIB_RGB_COLORS,
        );
    }
}

pub fn report(message: FromHelper) {
    let _guard = WRITE.lock().unwrap();
    if protocol::send(&mut OUTPUT.get().unwrap(), message).is_err() {
        unsafe { ExitProcess(0) }
    }
}

unsafe extern "system" fn exception(_: *const EXCEPTION_POINTERS) -> i32 {
    crash()
}

fn crash() -> ! {
    // Never take WRITE here: the faulting thread might own it. No formatting,
    // panic payload, exception data, or output from the default panic hook.
    unsafe {
        if let Some(output) = OUTPUT.get() {
            let mut written = 0;
            let _ = WriteFile(
                HANDLE(output.as_raw_handle()),
                Some(CRASH_FRAME),
                Some(&mut written),
                None,
            );
        }
        let _ = TerminateProcess(GetCurrentProcess(), 1);
        ExitProcess(1)
    }
}
