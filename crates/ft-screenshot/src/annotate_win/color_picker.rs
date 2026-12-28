use super::Notice;
use ft_shot_core::annotate::Color;
use std::{
    cell::OnceCell,
    os::windows::io::AsRawHandle,
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst},
        mpsc, Arc,
    },
    thread::{self, JoinHandle},
};
use windows::Win32::{
    Foundation::{COLORREF, HANDLE, HWND, LPARAM, WAIT_OBJECT_0, WPARAM},
    UI::{Controls::Dialogs::*, WindowsAndMessaging::*},
};

pub fn color_to_colorref(Color { r, g, b }: Color) -> u32 {
    u32::from_le_bytes([r, g, b, 0])
}
pub fn colorref_to_color(value: u32) -> Color {
    let [r, g, b, _] = value.to_le_bytes();
    Color { r, g, b }
}

pub enum ColorPickerResult {
    Picked {
        color: Color,
        custom_colors: [u32; 16],
    },
    Cancelled {
        custom_colors: [u32; 16],
    },
}

#[derive(Default)]
struct Dialog {
    hwnd: AtomicUsize,
    cancelled: AtomicBool,
}

// Each worker runs just one common dialog. No pointers from window
// messages are needed to identify its cancellation state.
thread_local! {
    static ACTIVE: OnceCell<Arc<Dialog>> = const { OnceCell::new() };
}

fn dismiss(h: HWND) {
    unsafe {
        let _ = PostMessageW(Some(h), WM_COMMAND, WPARAM(IDCANCEL.0 as usize), LPARAM(0));
    }
}

// https://learn.microsoft.com/en-us/windows/win32/api/commdlg/nc-commdlg-lpcchookproc
// https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-setwindowpos
unsafe extern "system" fn hook(h: HWND, m: u32, _: WPARAM, _: LPARAM) -> usize {
    ACTIVE.with(|active| {
        let Some(dialog) = active.get() else {
            return;
        };
        match m {
            WM_INITDIALOG => {
                dialog.hwnd.store(h.0 as usize, SeqCst);
                // It can be opened while a film is made.
                let _ = SetWindowDisplayAffinity(h, WDA_EXCLUDEFROMCAPTURE);
                let _ = SetWindowPos(h, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE);
                if dialog.cancelled.load(SeqCst) {
                    dismiss(h);
                }
            }
            WM_DESTROY => dialog.hwnd.store(0, SeqCst),
            _ => {}
        }
    });
    0
}

pub struct ColorPickerJob {
    dialog: Arc<Dialog>,
    result: mpsc::Receiver<ColorPickerResult>,
    worker: Option<JoinHandle<()>>,
}

impl ColorPickerJob {
    #[cfg(test)]
    pub(super) fn hwnd(&self) -> HWND {
        HWND(self.dialog.hwnd.load(SeqCst) as *mut _)
    }

    // https://learn.microsoft.com/en-us/windows/win32/api/commdlg/ns-commdlg-choosecolorw
    pub fn open(owner: HWND, initial: Color, custom_colors: [u32; 16]) -> Result<Self, Notice> {
        let dialog = Arc::new(Dialog::default());
        let state = dialog.clone();
        let (tx, result) = mpsc::channel();
        let owner = owner.0 as usize;
        let worker = thread::Builder::new()
            .spawn(move || {
                ACTIVE.with(|slot| {
                    let _ = slot.set(state.clone());
                });
                let mut colors = custom_colors.map(COLORREF);
                let mut cc = CHOOSECOLORW {
                    lStructSize: size_of::<CHOOSECOLORW>() as u32,
                    hwndOwner: HWND(owner as *mut _),
                    rgbResult: COLORREF(color_to_colorref(initial)),
                    lpCustColors: colors.as_mut_ptr(),
                    Flags: CC_RGBINIT | CC_FULLOPEN | CC_ANYCOLOR | CC_ENABLEHOOK,
                    lpfnHook: Some(hook),
                    ..Default::default()
                };
                // SAFETY: the custom palette stays live until the modal call returns.
                let picked =
                    !state.cancelled.load(SeqCst) && unsafe { ChooseColorW(&mut cc) }.as_bool();
                state.hwnd.store(0, SeqCst);
                let custom_colors = colors.map(|c| c.0);
                let _ = tx.send(if picked && !state.cancelled.load(SeqCst) {
                    ColorPickerResult::Picked {
                        color: colorref_to_color(cc.rgbResult.0),
                        custom_colors,
                    }
                } else {
                    ColorPickerResult::Cancelled { custom_colors }
                });
            })
            .map_err(|_| Notice::OutOfMemory)?;
        Ok(Self {
            dialog,
            result,
            worker: Some(worker),
        })
    }

    pub fn try_finish(&self) -> Option<ColorPickerResult> {
        self.result.try_recv().ok()
    }

    pub fn cancel(&mut self) {
        let Some(worker) = self.worker.take() else {
            return;
        };
        // SeqCst pairs publication and cancellation so at least one side
        // observes the other, even when cancellation races WM_INITDIALOG.
        self.dialog.cancelled.store(true, SeqCst);
        let h = self.dialog.hwnd.load(SeqCst);
        if h != 0 {
            dismiss(HWND(h as *mut _));
        }
        // The dialog may synchronously disable/re-enable its UI-thread owner.
        // Service sent messages while joining, leaving queued input for the overlay.
        // https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-msgwaitformultipleobjectsex
        // https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-peekmessagew
        unsafe {
            let handle = HANDLE(worker.as_raw_handle());
            while MsgWaitForMultipleObjectsEx(
                Some(&[handle]),
                u32::MAX,
                QS_SENDMESSAGE,
                MWMO_INPUTAVAILABLE,
            )
            .0 == WAIT_OBJECT_0.0 + 1
            {
                let _ = PeekMessageW(
                    &mut MSG::default(),
                    None,
                    0,
                    0,
                    PM_QS_SENDMESSAGE | PM_NOREMOVE,
                );
            }
        }
        let _ = worker.join();
    }
}

impl Drop for ColorPickerJob {
    fn drop(&mut self) {
        self.cancel();
    }
}
