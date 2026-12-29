//! Opening entries (REQ-72 to REQ-77). Runs on a short-lived thread with a COM apartment; the window has
//! already hidden and allowed any process to take the foreground.

use std::ffi::OsString;
use std::io::ErrorKind;
use std::os::windows::ffi::OsStringExt;
use std::path::Path;

use ft_launcher_core::catalog::{class_of, LaunchTarget, TargetClass};
use ft_launcher_core::files::{FilePath, FileUse};
use ft_launcher_core::session::{LaunchOutcome, LaunchRequest};
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::ERROR_CANCELLED;
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_LOCAL_SERVER};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
    ApplicationActivationManager, IApplicationActivationManager, SHOpenFolderAndSelectItems, SHParseDisplayName,
    ShellExecuteExW, AO_NONE, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW,
};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

use crate::sources::read_link;

pub fn launch(request: &LaunchRequest) -> LaunchOutcome {
    match request {
        LaunchRequest::Open(target) => open(target, false),
        LaunchRequest::RunAsAdmin(target) => open(target, true),
        LaunchRequest::OpenLocation { path } if !Path::new(path).exists() => LaunchOutcome::Failed,
        LaunchRequest::OpenLocation { path } => open_location(Path::new(path)),
        LaunchRequest::File { path, how } => open_found(path, *how),
    }
}

/// A file or folder of the results (14's REQ-1421, REQ-1422, REQ-1424). Its name need not be text, so its path is passed on
/// as Windows gave it.
fn open_found(path: &FilePath, how: FileUse) -> LaunchOutcome {
    let path = OsString::from_wide(&path.0);
    let path = Path::new(&path);
    // A link whose target is gone is still there itself.
    let gone = || path.symlink_metadata().is_err_and(|e| e.kind() == ErrorKind::NotFound);
    if gone() {
        return LaunchOutcome::Gone;
    }
    match open_there(path, how) {
        // It went in the meantime.
        LaunchOutcome::Failed if gone() => LaunchOutcome::Gone,
        outcome => outcome,
    }
}

fn open_there(path: &Path, how: FileUse) -> LaunchOutcome {
    if how == FileUse::OpenLocation {
        return open_location(path);
    }
    let Ok(meta) = path.metadata() else { return LaunchOutcome::Failed };
    if target_missing(path) {
        return LaunchOutcome::Failed;
    }
    // As with an entry, an executable starts in its own folder.
    let exe = !meta.is_dir() && class_of(&path.to_string_lossy()) == TargetClass::Exe;
    let dir = path.parent().filter(|_| exe).map(|d| HSTRING::from(d.as_os_str()));
    shell_execute(&HSTRING::from(path.as_os_str()), dir.as_ref(), how == FileUse::RunAsAdmin)
}

/// A file target that is gone, or a shortcut whose target file is gone, fails before the shell is asked, so
/// the shell neither searches for a replacement nor shows a dialog of its own (REQ-74).
fn target_missing(file: &Path) -> bool {
    if !file.exists() {
        return true;
    }
    if file.extension().is_some_and(|e| e.eq_ignore_ascii_case("lnk")) {
        if let Some(link) = read_link(file) {
            return !link.target.is_empty() && !Path::new(&link.target).exists();
        }
    }
    false
}

fn open(target: &LaunchTarget, elevated: bool) -> LaunchOutcome {
    match target {
        LaunchTarget::Packaged { app_id } => {
            // SAFETY: COM activation on an object created here.
            let ok = unsafe {
                CoCreateInstance::<_, IApplicationActivationManager>(&ApplicationActivationManager, None, CLSCTX_LOCAL_SERVER)
                    .and_then(|m| m.ActivateApplication(&HSTRING::from(app_id.as_str()), PCWSTR::null(), AO_NONE))
                    .is_ok()
            };
            if ok {
                LaunchOutcome::Started
            } else {
                LaunchOutcome::Failed
            }
        }
        LaunchTarget::ShellFile { file, working_dir } => {
            let is_address = !Path::new(file).is_absolute() && file.contains(':');
            if !is_address && target_missing(Path::new(file)) {
                return LaunchOutcome::Failed;
            }
            shell_execute(&HSTRING::from(file), working_dir.as_deref().map(HSTRING::from).as_ref(), elevated)
        }
    }
}

fn shell_execute(file: &HSTRING, dir: Option<&HSTRING>, elevated: bool) -> LaunchOutcome {
    let mut sei = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        lpVerb: if elevated { w!("runas") } else { PCWSTR::null() },
        lpFile: PCWSTR(file.as_ptr()),
        lpDirectory: dir.map_or(PCWSTR::null(), |d| PCWSTR(d.as_ptr())),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    // SAFETY: every string the structure points at outlives the call.
    match unsafe { ShellExecuteExW(&mut sei) } {
        Ok(()) => LaunchOutcome::Started,
        Err(e) if e.code() == ERROR_CANCELLED.to_hresult() => LaunchOutcome::Cancelled,
        Err(_) => LaunchOutcome::Failed,
    }
}

/// The folder that holds `path`, opened with `path` selected (REQ-76).
fn open_location(path: &Path) -> LaunchOutcome {
    let mut pidl: *mut ITEMIDLIST = std::ptr::null_mut();
    // SAFETY: the item list comes from the shell and is freed once with the COM allocator.
    unsafe {
        if SHParseDisplayName(&HSTRING::from(path.as_os_str()), None, &mut pidl, 0, None).is_err() || pidl.is_null() {
            return LaunchOutcome::Failed;
        }
        let r = SHOpenFolderAndSelectItems(pidl, None, 0);
        CoTaskMemFree(Some(pidl as *const _));
        if r.is_ok() {
            LaunchOutcome::Started
        } else {
            LaunchOutcome::Failed
        }
    }
}
