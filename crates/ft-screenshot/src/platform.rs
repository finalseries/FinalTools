use crate::protocol::{self, CRASH_FRAME};
use ft_shot_core::wire::FromHelper;
use std::{
    fs::File,
    os::windows::io::{AsRawHandle, FromRawHandle},
    sync::{Mutex, OnceLock},
};
use windows::Win32::{
    Foundation::HANDLE,
    Storage::FileSystem::{GetFileType, WriteFile, FILE_TYPE_PIPE},
    System::{
        Console::{GetStdHandle, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE},
        Diagnostics::Debug::{
            SetErrorMode, SetUnhandledExceptionFilter, EXCEPTION_POINTERS, SEM_NOGPFAULTERRORBOX,
        },
        Threading::{ExitProcess, GetCurrentProcess, TerminateProcess},
        WindowsProgramming::QueryUnbiasedInterruptTime,
    },
};

static OUTPUT: OnceLock<File> = OnceLock::new();
static WRITE: Mutex<()> = Mutex::new(());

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
        // The host transfers two distinct synchronous pipe ends. Only these Files own them.
        let input = File::from_raw_handle(input.0);
        OUTPUT.set(File::from_raw_handle(output.0)).ok()?;
        // https://learn.microsoft.com/en-us/windows/win32/api/errhandlingapi/nf-errhandlingapi-setunhandledexceptionfilter
        SetUnhandledExceptionFilter(Some(exception));
        std::panic::set_hook(Box::new(|_| crash()));
        Some((input, OUTPUT.get()?))
    }
}

pub fn now() -> u64 {
    let mut ticks = 0;
    if !unsafe { QueryUnbiasedInterruptTime(&mut ticks) }.as_bool() {
        crash();
    }
    ticks / 10_000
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
