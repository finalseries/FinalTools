use super::disk::pictures;
use ft_screenshot::output::{
    dialog::{Choice, Prompt},
    Cancellation,
};
use ft_shot_core::{notice::SaveError, settings::Format};
use std::{
    cell::RefCell,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};
use windows::{
    core::{implement, w, Ref, Result, HSTRING, PWSTR},
    Win32::{
        Foundation::{ERROR_ACCESS_DENIED, ERROR_CANCELLED, ERROR_FILENAME_EXCED_RANGE, HWND},
        System::Com::*,
        UI::{
            Shell::{Common::COMDLG_FILTERSPEC, *},
            WindowsAndMessaging::*,
        },
    },
};

fn index(format: Format) -> u32 {
    match format {
        Format::Png => 1,
        Format::Jpeg => 2,
    }
}

fn options(defaults: FILEOPENDIALOGOPTIONS) -> FILEOPENDIALOGOPTIONS {
    (defaults
        & !(FOS_OVERWRITEPROMPT
            | FOS_STRICTFILETYPES
            | FOS_NOREADONLYRETURN
            | FOS_CREATEPROMPT
            | FOS_NOVALIDATE))
        | FOS_FORCEFILESYSTEM
        | FOS_PATHMUSTEXIST
        | FOS_NOTESTFILECREATE
        | FOS_NOCHANGEDIR
        | FOS_NODEREFERENCELINKS
        | FOS_DONTADDTORECENT
}

fn selected(dialog: &IFileDialog) -> Result<Format> {
    // SAFETY: the interface belongs to this worker's STA.
    match unsafe { dialog.GetFileTypeIndex()? } {
        1 => Ok(Format::Png),
        2 => Ok(Format::Jpeg),
        _ => Err(windows::core::Error::from_hresult(
            windows::Win32::Foundation::E_INVALIDARG,
        )),
    }
}

// SAFETY: only call with a task-allocated string returned by Shell.
unsafe fn take_string(ptr: PWSTR) -> Result<String> {
    if ptr.is_null() {
        return Err(windows::core::Error::from_hresult(
            windows::Win32::Foundation::E_POINTER,
        ));
    }
    let text = unsafe { ptr.to_string() };
    unsafe { CoTaskMemFree(Some(ptr.as_ptr().cast())) };
    Ok(text?)
}

struct Names {
    png: String,
    jpeg: String,
    jpeg_selected: AtomicBool,
    explicit: AtomicBool,
}

impl Names {
    fn current(&self) -> Format {
        if self.jpeg_selected.load(Ordering::Relaxed) {
            Format::Jpeg
        } else {
            Format::Png
        }
    }

    fn leaf(&self, format: Format) -> &str {
        match format {
            Format::Png => &self.png,
            Format::Jpeg => &self.jpeg,
        }
    }

    fn observe(&self, dialog: &IFileDialog) -> Result<()> {
        if !self.explicit.load(Ordering::Relaxed) {
            // SAFETY: synchronous query on this dialog's own thread.
            let text = unsafe { take_string(dialog.GetFileName()?)? };
            self.observe_text(&text);
        }
        Ok(())
    }

    fn observe_text(&self, text: &str) {
        if text != self.leaf(self.current()) {
            self.explicit.store(true, Ordering::Relaxed);
        }
    }

    fn switch(&self, format: Format) -> Option<&str> {
        if self.explicit.load(Ordering::Relaxed) || self.current() == format {
            return None;
        }
        self.jpeg_selected
            .store(format == Format::Jpeg, Ordering::Relaxed);
        Some(self.leaf(format))
    }
}

#[implement(IFileDialogEvents)]
struct Events(Arc<Names>);

impl IFileDialogEvents_Impl for Events_Impl {
    fn OnFileOk(&self, _: Ref<'_, IFileDialog>) -> Result<()> {
        Ok(())
    }
    fn OnFolderChanging(&self, _: Ref<'_, IFileDialog>, _: Ref<'_, IShellItem>) -> Result<()> {
        Ok(())
    }
    fn OnFolderChange(&self, _: Ref<'_, IFileDialog>) -> Result<()> {
        Ok(())
    }
    fn OnSelectionChange(&self, dialog: Ref<'_, IFileDialog>) -> Result<()> {
        // SAFETY: the selection is queried through the owning dialog.
        if let Ok(item) = unsafe { dialog.ok()?.GetCurrentSelection() } {
            let path = unsafe { take_string(item.GetDisplayName(SIGDN_FILESYSPATH)?)? };
            if std::path::Path::new(&path)
                .file_name()
                .is_some_and(|leaf| leaf == self.0.leaf(self.0.current()))
            {
                self.0.explicit.store(true, Ordering::Relaxed);
            }
        }
        Ok(())
    }
    fn OnTypeChange(&self, dialog: Ref<'_, IFileDialog>) -> Result<()> {
        let dialog = dialog.ok()?;
        let format = selected(dialog)?;
        if !self.0.explicit.load(Ordering::Relaxed) && self.0.current() != format {
            self.0.observe(dialog)?;
            if let Some(leaf) = self.0.switch(format) {
                // SAFETY: the new suggestion stays valid for the synchronous call.
                unsafe { dialog.SetFileName(&HSTRING::from(leaf))? };
            }
        }
        Ok(())
    }
    fn OnShareViolation(
        &self,
        _: Ref<'_, IFileDialog>,
        _: Ref<'_, IShellItem>,
    ) -> Result<FDE_SHAREVIOLATION_RESPONSE> {
        Ok(FDESVR_ACCEPT)
    }
    fn OnOverwrite(
        &self,
        _: Ref<'_, IFileDialog>,
        _: Ref<'_, IShellItem>,
    ) -> Result<FDE_OVERWRITE_RESPONSE> {
        // The picker only returns a candidate. O2 never replaces a file.
        Ok(FDEOR_ACCEPT)
    }
}

// Show runs its own modal loop. Use a thread timer to close it on source
// cancellation without moving the COM interface across apartments.
#[derive(Clone)]
struct Active {
    dialog: IFileDialog,
    names: Arc<Names>,
    cancel: Arc<Cancellation>,
}

thread_local! {
    static ACTIVE: RefCell<Option<Active>> = const { RefCell::new(None) };
}

unsafe extern "system" fn tick(_: HWND, _: u32, _: usize, _: u32) {
    let Some(active) = ACTIVE.with(|slot| slot.borrow().clone()) else {
        return;
    };
    if active.cancel.is_cancelled() {
        // SAFETY: timer is dispatched on the thread running Show.
        let _ = unsafe { active.dialog.Close(ERROR_CANCELLED.to_hresult()) };
    } else {
        let _ = active.names.observe(&active.dialog);
    }
}

pub(super) fn pick(
    owner: HWND,
    prompt: &Prompt<'_>,
    cancel: Arc<Cancellation>,
) -> std::result::Result<Option<Choice>, SaveError> {
    match while_active(&cancel, || pick_sta(owner, prompt, &cancel)) {
        Ok(choice) => Ok(Some(choice)),
        Err(e) if e.code() == ERROR_CANCELLED.to_hresult() => Ok(None),
        Err(e) if e.code() == ERROR_ACCESS_DENIED.to_hresult() => Err(SaveError::Permission),
        Err(e) if e.code() == ERROR_FILENAME_EXCED_RANGE.to_hresult() => {
            Err(SaveError::PathTooLong)
        }
        Err(_) => Err(SaveError::Write),
    }
}

// Destroying the owner after cancelling a job can make either setup or
// Show fail. Such failures must not become save-failure notifications.
fn while_active<T>(cancel: &Cancellation, operation: impl FnOnce() -> Result<T>) -> Result<T> {
    let cancelled = || windows::core::Error::from_hresult(ERROR_CANCELLED.to_hresult());
    if cancel.is_cancelled() {
        return Err(cancelled());
    }
    let result = operation();
    if cancel.is_cancelled() {
        return Err(cancelled());
    }
    result
}

fn pick_sta(owner: HWND, prompt: &Prompt<'_>, cancel: &Arc<Cancellation>) -> Result<Choice> {
    let mut pid = 0;
    // SAFETY: only validate the opaque owner, never inspect window contents.
    unsafe { GetWindowThreadProcessId(owner, Some(&mut pid)) };
    if pid != std::process::id() {
        return Err(windows::core::Error::from_hresult(
            windows::Win32::Foundation::E_HANDLE,
        ));
    }
    // SAFETY: fresh worker thread. Release all interfaces before balancing
    // the successful initialization on this same thread.
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()? };
    let result = show(owner, prompt, cancel);
    unsafe { CoUninitialize() };
    result
}

fn show(owner: HWND, prompt: &Prompt<'_>, cancel: &Arc<Cancellation>) -> Result<Choice> {
    let filters = [
        COMDLG_FILTERSPEC {
            pszName: w!("PNG (*.png)"),
            pszSpec: w!("*.png"),
        },
        COMDLG_FILTERSPEC {
            pszName: w!("JPEG (*.jpg, *.jpeg)"),
            pszSpec: w!("*.jpg;*.jpeg"),
        },
    ];
    // https://learn.microsoft.com/windows/win32/api/shobjidl_core/ne-shobjidl_core-_fileopendialogoptions
    // SAFETY: all Shell objects and callbacks are confined to this STA.
    // The filter strings are static. Shell copies each input string.
    unsafe {
        let dialog: IFileSaveDialog =
            CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER)?;
        dialog.SetOptions(options(dialog.GetOptions()?))?;
        if let Some(folder) = prompt.folder {
            // It can go away until here. The dialog opens all the same.
            let go = |folder: &Path| {
                SHCreateItemFromParsingName(&HSTRING::from(folder.as_os_str()), None)
                    .and_then(|folder: IShellItem| dialog.SetFolder(&folder))
            };
            if go(folder).is_err() {
                let _ = pictures().map(|folder| go(&folder));
            }
        }
        dialog.SetFileTypes(&filters)?;
        dialog.SetFileTypeIndex(index(prompt.format))?;
        // Leave SetDefaultExtension unset. SaveName resolves the final leaf.
        dialog.SetFileName(&HSTRING::from(prompt.name))?;
        let suggestion = |format| {
            prompt
                .suggestion(format, false)
                .map(|name| name.leaf().to_owned())
                .ok_or_else(|| {
                    windows::core::Error::from_hresult(windows::Win32::Foundation::E_INVALIDARG)
                })
        };
        let names = Arc::new(Names {
            png: suggestion(Format::Png)?,
            jpeg: suggestion(Format::Jpeg)?,
            jpeg_selected: AtomicBool::new(prompt.format == Format::Jpeg),
            explicit: AtomicBool::new(false),
        });
        let events: IFileDialogEvents = Events(Arc::clone(&names)).into();
        let cookie = dialog.Advise(&events)?;
        let timer = SetTimer(None, 0, 50, Some(tick));
        if timer == 0 {
            let error = windows::core::Error::from_thread();
            let _ = dialog.Unadvise(cookie);
            return Err(error);
        }
        ACTIVE.with(|slot| {
            slot.replace(Some(Active {
                dialog: dialog.clone().into(),
                names,
                cancel: Arc::clone(cancel),
            }))
        });
        let result = while_active(cancel, || dialog.Show(Some(owner)));
        ACTIVE.with(|slot| slot.take());
        let _ = KillTimer(None, timer);
        let _ = dialog.Unadvise(cookie);
        result?;
        let path = take_string(dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?)?;
        Ok(Choice {
            path: PathBuf::from(path),
            format: selected(&dialog)?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancelling_during_setup_skips_show_and_suppresses_owner_errors() {
        let cancel = Cancellation::default();
        let owner_error = || {
            Err::<(), _>(windows::core::Error::from_hresult(
                windows::Win32::Foundation::E_HANDLE,
            ))
        };
        assert_eq!(
            while_active(&cancel, owner_error).unwrap_err().code(),
            windows::Win32::Foundation::E_HANDLE
        );
        let result = while_active(&cancel, || {
            cancel.cancel();
            owner_error()
        });
        assert_eq!(result.unwrap_err().code(), ERROR_CANCELLED.to_hresult());
        let skipped = while_active::<()>(&cancel, || panic!("unexpected Show"));
        assert_eq!(skipped.unwrap_err().code(), ERROR_CANCELLED.to_hresult());
    }

    #[test]
    fn only_untouched_suggestions_follow_the_filter() {
        let names = Names {
            png: "a.png".into(),
            jpeg: "a.jpg".into(),
            jpeg_selected: AtomicBool::new(false),
            explicit: AtomicBool::new(false),
        };
        names.observe_text("a.png");
        assert_eq!(names.switch(Format::Jpeg), Some("a.jpg"));
        names.observe_text("edited");
        names.observe_text("a.jpg");
        assert_eq!(names.switch(Format::Png), None);
    }

    #[test]
    fn picker_validates_without_test_writes_or_overwrite_prompts() {
        let unwanted = FOS_OVERWRITEPROMPT
            | FOS_STRICTFILETYPES
            | FOS_NOREADONLYRETURN
            | FOS_CREATEPROMPT
            | FOS_NOVALIDATE;
        let flags = options(unwanted);
        assert_eq!((flags & unwanted).0, 0);
        let required = FOS_NOTESTFILECREATE
            | FOS_NOCHANGEDIR
            | FOS_DONTADDTORECENT
            | FOS_FORCEFILESYSTEM
            | FOS_PATHMUSTEXIST;
        assert_eq!((flags & required).0, required.0);
    }
}
