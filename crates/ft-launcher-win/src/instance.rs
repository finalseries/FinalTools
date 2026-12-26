//! One running launcher per data folder (REQ-07). A second start hands over to the first and exits.

use std::path::{Path, PathBuf};

use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE, LPARAM, WPARAM};
use windows::Win32::Security::SECURITY_ATTRIBUTES;
use windows::Win32::System::Threading::{CreateMutexW, OpenMutexW, SYNCHRONIZATION_SYNCHRONIZE};
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, FindWindowW, GetWindowThreadProcessId, PostMessageW,
};

/// The window class of the launcher window.
pub const CLASS: &str = "FinalTools.Launcher";

/// Asks the running launcher to come to the front.
pub const WM_SECOND_INSTANCE: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 1;

/// The data folder as the file system names it: links, `.` and `..` resolved and the spelling of each part
/// as stored, so every spelling of one folder gives one name. Falls back to the path as given when the folder
/// cannot be resolved.
pub fn canonical(data_dir: &Path) -> PathBuf {
    let c = std::fs::canonicalize(data_dir).unwrap_or_else(|_| data_dir.to_path_buf());
    let s = c.to_string_lossy().to_string();
    match s.strip_prefix(r"\\?\") {
        Some(rest) if !rest.starts_with(r"UNC\") => PathBuf::from(rest),
        _ => c,
    }
}

/// FNV-1a over the lower-cased canonical data folder: the same folder gives the same name in every process.
fn tag(data_dir: &Path) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in canonical(data_dir).to_string_lossy().to_lowercase().bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{h:016x}")
}

/// The title of the launcher window for this data folder; the second instance finds the first by it.
pub fn window_title(data_dir: &Path) -> String {
    format!("FinalTools launcher {}", tag(data_dir))
}

pub struct Instance(HANDLE);

impl Drop for Instance {
    fn drop(&mut self) {
        // SAFETY: the mutex handle is ours and closed once.
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

/// How long a second start waits for the first one's window.
const HANDOVER_WAIT: std::time::Duration = std::time::Duration::from_secs(10);

pub enum Acquired {
    /// The first launcher on this data folder.
    First(Instance),
    /// Another launcher runs on this data folder and was asked to come to the front.
    HandedOver,
    /// Neither: the reason, for the user.
    Failed(String),
}

/// The name of the single-instance mutex for a data folder.
pub fn mutex_name(data_dir: &Path) -> String {
    format!(r"Local\FinalTools.launcher.{}", tag(data_dir))
}

/// What a second start asks of the first (04-preferences' REQ-410).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Handover {
    /// Bring the input window to the front (REQ-07).
    Summon,
    /// A start from the system's startup entry (`--autostart`): the first keeps running, nothing is posted, its window
    /// is not waited for and no dialog can show.
    Silent,
    /// A start for an `ms-screenclip:` address: the first takes a capture (`snip`).
    Capture,
}

/// wParam of [`WM_SECOND_INSTANCE`]: bring the input window up.
pub const FOR_SUMMON: usize = 0;
/// Take a capture.
pub const FOR_CAPTURE: usize = 1;

/// The mutex by its name: ours, or `None` when another process has it.
fn claim(name: &HSTRING) -> windows::core::Result<Option<Instance>> {
    // SAFETY: creating or opening a named mutex; the handle is closed by `Instance`.
    unsafe {
        let handle = CreateMutexW(None, false, name)?;
        let another = GetLastError() == ERROR_ALREADY_EXISTS;
        let instance = Instance(handle);
        Ok((!another).then_some(instance))
    }
}

pub fn acquire(data_dir: &Path, handover: Handover) -> Acquired {
    let name = HSTRING::from(mutex_name(data_dir));
    let what = if handover == Handover::Capture { FOR_CAPTURE } else { FOR_SUMMON };
    let title = HSTRING::from(window_title(data_dir));
    let class = HSTRING::from(CLASS);
    // The first instance may still be creating its window.
    let end = std::time::Instant::now() + HANDOVER_WAIT;
    loop {
        // Asked again each time: the first instance may end without ever having a window, as a start that hands over
        // to a waiting update's installer does, and then this start is the first.
        match claim(&name) {
            Ok(Some(instance)) => return Acquired::First(instance),
            Ok(None) => {}
            Err(e) => return Acquired::Failed(format!("无法确认是否已有 FinalTools 在运行（{e}）。")),
        }
        if handover == Handover::Silent {
            return Acquired::HandedOver;
        }
        // SAFETY: plain queries and a posted number; the strings outlive the calls.
        unsafe {
            if let Ok(hwnd) = FindWindowW(PCWSTR(class.as_ptr()), PCWSTR(title.as_ptr())) {
                let mut pid = 0u32;
                GetWindowThreadProcessId(hwnd, Some(&mut pid));
                let _ = AllowSetForegroundWindow(pid);
                return match PostMessageW(Some(hwnd), WM_SECOND_INSTANCE, WPARAM(what), LPARAM(0)) {
                    Ok(()) => Acquired::HandedOver,
                    Err(e) => Acquired::Failed(format!("FinalTools 已在运行，但无法把输入窗叫到前台（{e}）。")),
                };
            }
        }
        if std::time::Instant::now() >= end {
            return Acquired::Failed("FinalTools 已在运行，但它的窗口没有响应，无法把输入窗叫到前台。".into());
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

/// The name of the mutex that exists while an installer started by [`begin_install`]'s caller runs.
fn install_name(data_dir: &Path) -> HSTRING {
    HSTRING::from(format!(r"Local\FinalTools.installing.{}", tag(data_dir)))
}

/// Marks that an installer which starts FinalTools at its end is about to run. The handle is inheritable: a process
/// that `std::process::Command` starts while it is held gets its own copy, so the mark stands for as long as the
/// installer runs, however it ends (`an_install_is_marked_for_as_long_as_its_installer_runs`). Dropped by the caller
/// once the installer is started.
pub fn begin_install(data_dir: &Path) -> Option<Instance> {
    let inheritable = SECURITY_ATTRIBUTES {
        nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: std::ptr::null_mut(),
        bInheritHandle: true.into(),
    };
    // SAFETY: creating or opening a named mutex; the attributes outlive the call and `Instance` closes the handle.
    unsafe { CreateMutexW(Some(&inheritable), false, &install_name(data_dir)) }.ok().map(Instance)
}

/// Whether an installer marked by [`begin_install`] still runs.
pub fn installing(data_dir: &Path) -> bool {
    // SAFETY: opening a named mutex; `Instance` closes the handle.
    unsafe { OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, &install_name(data_dir)) }.map(Instance).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    fn folder(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("ft-instance-{name}-{}", std::process::id()))
    }

    /// The first start ends with no window ever made (it handed over to an update's installer): the start that waited
    /// for its window goes on in its place, at once and with no dialog.
    #[test]
    fn a_waiting_start_takes_the_place_of_a_first_one_that_ends() {
        for handover in [Handover::Summon, Handover::Capture] {
            let dir = folder(&format!("ends-{handover:?}"));
            let Acquired::First(first) = acquire(&dir, handover) else { panic!("the first start") };
            let waiting = std::thread::spawn({
                let dir = dir.clone();
                move || (matches!(acquire(&dir, handover), Acquired::First(_)), Instant::now())
            });
            std::thread::sleep(Duration::from_millis(300));
            assert!(!waiting.is_finished(), "it waits while the first one runs");
            let ended = Instant::now();
            drop(first);
            let (is_first, at) = waiting.join().unwrap();
            assert!(is_first, "{handover:?}");
            assert!(at.duration_since(ended) < HANDOVER_WAIT / 2, "it does not wait the whole time");
        }
    }

    #[test]
    fn a_silent_start_never_waits() {
        let dir = folder("silent");
        let Acquired::First(_first) = acquire(&dir, Handover::Silent) else { panic!("the first start") };
        let began = Instant::now();
        assert!(matches!(acquire(&dir, Handover::Silent), Acquired::HandedOver));
        assert!(began.elapsed() < HANDOVER_WAIT / 2);
    }

    /// The mark stands for as long as the process started under it, not the one that made it.
    #[test]
    fn an_install_is_marked_for_as_long_as_its_installer_runs() {
        let dir = folder("installing");
        assert!(!installing(&dir));
        let mark = begin_install(&dir).unwrap();
        // Stands in for the installer: it ends when its input does.
        let mut installer = Command::new("cmd").args(["/d", "/c", "set /p x="]).stdin(Stdio::piped()).stdout(Stdio::null()).spawn().unwrap();
        drop(mark);
        assert!(installing(&dir), "the installer holds the mark");
        assert!(!installing(&folder("another")), "of its own data folder alone");
        drop(installer.stdin.take());
        installer.wait().unwrap();
        // A process another test started at the same moment may have a copy too, until it ends.
        let end = Instant::now() + Duration::from_secs(10);
        while installing(&dir) && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(!installing(&dir), "it goes with the installer");
    }
}
