//! The real program opens the real dialog, on a desktop of its own, see `kit`.
//! It is driven with messages to its own windows. Every web address leads to a
//! listener in this process. Entering one must not reach it. Windows itself may
//! do that while an address is only being typed, which is known and not counted.
#![cfg(feature = "shot-test-actions")]

mod kit;

use ft_shot_core::{
    notice::{Notice, PinError},
    wire::{Action, FromHelper, State},
};
use kit::{on_private_stations, Helper};
use std::{
    net::TcpListener,
    path::PathBuf,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};
use windows::{
    core::{w, BOOL, GUID, HSTRING, PCWSTR},
    Win32::{
        Foundation::{HWND, LPARAM, RECT, WPARAM},
        System::Com::*,
        UI::{
            Input::KeyboardAndMouse::VK_RETURN,
            Shell::{FileOpenDialog, IFileOpenDialog},
            WindowsAndMessaging::*,
        },
    },
};

/// `acceptance::file_dialog`
const CLIENT: GUID = GUID::from_u128(0x0f7e57f1_1e5d_4a10_b0c5_5c0e09f3f11e);
const OPEN: State = State {
    dialog: true,
    ..NOTHING
};
const LOADING: State = State {
    loading: true,
    ..NOTHING
};
const NOTHING: State = State {
    overlay: false,
    unexported_marks: false,
    overlay_window: None,
    pins: 0,
    hidden_pins: 0,
    results: 0,
    dirty_results: 0,
    recognizing: false,
    dialog: false,
    loading: false,
    manager: false,
    recording: false,
    gif: false,
};

on_private_stations! {
    one_dialog_until_it_is_cancelled
    a_file_is_chosen
    entering_a_web_address_reaches_nobody
}

/// Pictures in a folder of their own.
struct Folder(PathBuf);

impl Folder {
    fn new() -> Self {
        let folder = std::env::temp_dir().join(format!("ft-shot-dialog-{}", std::process::id()));
        std::fs::create_dir(&folder).unwrap();
        let mut png = std::io::Cursor::new(Vec::new());
        image::RgbaImage::from_pixel(3, 2, image::Rgba([1, 2, 3, 128]))
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        let png = png.into_inner();
        std::fs::write(folder.join("good.png"), &png).unwrap();
        std::fs::write(folder.join("cut.png"), &png[..png.len() - 20]).unwrap();
        std::fs::write(folder.join("text.png"), "text").unwrap();
        Self(folder)
    }

    fn helper(&self) -> Helper {
        Helper::new(&[&format!("--files={}", self.0.display())])
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
        // What Windows keeps for the dialog of the acceptance program.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let dialog: IFileOpenDialog =
                CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).unwrap();
            dialog.SetClientGuid(&CLIENT).unwrap();
            // Fails if there is nothing to clear.
            let _ = dialog.ClearClientData();
        }
    }
}

fn class(h: HWND) -> String {
    let mut name = [0; 64];
    let len = unsafe { GetClassNameW(h, &mut name) } as usize;
    String::from_utf16_lossy(&name[..len])
}

fn descendants(h: HWND) -> Vec<HWND> {
    unsafe extern "system" fn each(h: HWND, l: LPARAM) -> BOOL {
        unsafe { (*(l.0 as *mut Vec<HWND>)).push(h) };
        true.into()
    }
    let mut all = Vec::new();
    let _ = unsafe { EnumChildWindows(Some(h), Some(each), LPARAM(&raw mut all as isize)) };
    all
}

fn until<T>(what: &str, mut found: impl FnMut() -> Option<T>) -> T {
    let start = Instant::now();
    loop {
        if let Some(found) = found() {
            return found;
        }
        assert!(start.elapsed() < Duration::from_secs(10), "{what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn post(h: HWND, m: u32, w: usize, l: isize) {
    unsafe { PostMessageW(Some(h), m, WPARAM(w), LPARAM(l)) }.unwrap();
}

/// Near the right end, where the bar has its button and its empty part.
fn click(h: HWND, from_right: i32) {
    let mut r = RECT::default();
    unsafe { GetClientRect(h, &mut r) }.unwrap();
    let at = ((r.bottom / 2) << 16 | (r.right - from_right)) as isize;
    post(h, WM_LBUTTONDOWN, 1, at);
    post(h, WM_LBUTTONUP, 0, at);
}

fn write(edit: HWND, text: &str) {
    let text = HSTRING::from(text);
    let l = LPARAM(text.as_ptr() as isize);
    unsafe { SendMessageW(edit, WM_SETTEXT, None, Some(l)) };
}

fn read(edit: HWND) -> String {
    let mut text = [0u16; 300];
    let (w, l) = (WPARAM(text.len()), LPARAM(text.as_mut_ptr() as isize));
    let len = unsafe { SendMessageW(edit, WM_GETTEXT, Some(w), Some(l)) }.0;
    String::from_utf16_lossy(&text[..len as usize])
}

struct Dialog(HWND);

impl Dialog {
    /// Every one on this desktop, which has no other program. Windows never
    /// makes one visible here, but it does everything else.
    fn all() -> Vec<Self> {
        let (mut found, mut after) = (Vec::new(), None);
        while let Ok(h) = unsafe { FindWindowExW(None, after, w!("#32770"), PCWSTR::null()) } {
            // Not its message boxes.
            if Self(h).name_field().is_some() {
                found.push(Self(h));
            }
            after = Some(h);
        }
        found
    }

    fn open(helper: &mut Helper) -> Self {
        helper.run(Action::PinFile);
        assert_eq!(helper.next(), FromHelper::State(OPEN));
        let dialog = until("dialog", || Self::all().pop());
        // It is filled by the messages of its first moments.
        std::thread::sleep(Duration::from_millis(500));
        dialog
    }

    fn name_field(&self) -> Option<HWND> {
        let is = |h: &HWND| class(*h) == "Edit" && unsafe { GetDlgCtrlID(*h) } == 1148;
        descendants(self.0).into_iter().find(is)
    }

    fn name(&self, text: &str) {
        write(self.name_field().unwrap(), text);
    }

    fn press(&self, button: MESSAGEBOX_RESULT) {
        post(self.0, WM_COMMAND, button.0 as usize, 0);
    }

    fn bar(&self) -> HWND {
        let mut all = descendants(self.0).into_iter();
        all.find(|h| class(*h) == "Address Band Root").unwrap()
    }

    /// A toolbar of the bar, by the class of the window around it.
    fn tools(&self, around: &str) -> HWND {
        let is = |h: &HWND| {
            let parent = unsafe { GetParent(*h) }.unwrap();
            class(*h) == "ToolbarWindow32" && class(parent).contains(around)
        };
        descendants(self.bar()).into_iter().find(is).unwrap()
    }

    /// The bar takes text after a click beside the folders in it.
    fn address(&self, text: &str) -> HWND {
        click(self.tools("Breadcrumb"), 3);
        let edit = until("address", || {
            let mut all = descendants(self.bar()).into_iter();
            all.find(|h| class(*h) == "Edit")
        });
        // The bar fills in the folder a moment after the click.
        until("address text", || {
            write(edit, text);
            std::thread::sleep(Duration::from_millis(300));
            (read(edit) == text).then_some(())
        });
        edit
    }

    fn cancel(self, helper: &Helper) {
        self.press(IDCANCEL);
        assert_eq!(helper.next(), FromHelper::State(NOTHING));
        until("closed", || Self::all().is_empty().then_some(()));
    }
}

fn failed(reason: PinError) -> FromHelper {
    FromHelper::Notice(Notice::PinFailed { reason })
}

mod on_station {
    use super::*;

    pub fn one_dialog_until_it_is_cancelled() {
        let folder = Folder::new();
        let mut helper = folder.helper();
        for _ in 0..2 {
            let dialog = Dialog::open(&mut helper);
            helper.run(Action::PinFile);
            assert_eq!(helper.next(), FromHelper::State(OPEN));
            helper.waits(Duration::from_millis(300));
            assert_eq!(Dialog::all().len(), 1);
            dialog.cancel(&helper);
        }
        // The host may go while it is open.
        Dialog::open(&mut helper);
        helper.end();
        assert!(Dialog::all().is_empty());
    }

    pub fn a_file_is_chosen() {
        let folder = Folder::new();
        let mut helper = folder.helper();
        for (name, reason) in [
            ("cut.png", PinError::Damaged),
            ("text.png", PinError::Unsupported),
        ] {
            let dialog = Dialog::open(&mut helper);
            // Without a name, the button does nothing.
            dialog.name("");
            dialog.press(IDOK);
            helper.waits(Duration::from_millis(300));
            dialog.name(name);
            dialog.press(IDOK);
            let mut said = helper.next();
            // Loading may begin and end between two reports.
            if said == FromHelper::State(LOADING) {
                said = helper.next();
            }
            assert_eq!(said, failed(reason), "{name}");
            assert_eq!(helper.next(), FromHelper::State(NOTHING));
        }
        let dialog = Dialog::open(&mut helper);
        dialog.name(folder.0.join("good.png").to_str().unwrap());
        dialog.press(IDOK);
        assert_eq!(helper.next(), FromHelper::State(LOADING));
        helper.waits(Duration::from_millis(500));
        helper.end();
    }

    pub fn entering_a_web_address_reaches_nobody() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let reached = Arc::new(AtomicUsize::new(0));
        let count = reached.clone();
        std::thread::spawn(move || {
            for _ in listener.incoming() {
                count.fetch_add(1, Ordering::SeqCst);
            }
        });
        let folder = Folder::new();
        let mut helper = folder.helper();
        let dialog = Dialog::open(&mut helper);
        // Whatever typing causes comes within a fraction of a second.
        let settled = || {
            std::thread::sleep(Duration::from_secs(2));
            reached.load(Ordering::SeqCst)
        };
        let refused = |how: &str, enter: &dyn Fn()| {
            let before = settled();
            enter();
            let said = helper.said.recv_timeout(Duration::from_secs(5));
            assert_eq!(said, Ok(failed(PinError::WebAddress)), "{how}");
            assert_eq!(settled(), before, "{how}");
        };
        for text in [
            format!("http://127.0.0.1:{port}/name/a.png"),
            format!(r"http:\\127.0.0.1:{port}\back\a.png"),
        ] {
            dialog.name(&text);
            refused(&text, &|| dialog.press(IDOK));
        }
        let edit = dialog.address(&format!("http://127.0.0.1:{port}/enter/"));
        let enter = || post(edit, WM_KEYDOWN, VK_RETURN.0 as usize, 0x1c_0001);
        refused("enter", &enter);
        dialog.address(&format!("http://127.0.0.1:{port}/go/"));
        refused("go", &|| click(dialog.tools("msctls_progress32"), 8));
        // The dialog still works.
        dialog.name("good.png");
        dialog.press(IDOK);
        assert_eq!(helper.next(), FromHelper::State(LOADING));
        helper.end();
        // The listener does count.
        let before = reached.load(Ordering::SeqCst);
        std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        until("count", || {
            (reached.load(Ordering::SeqCst) > before).then_some(())
        });
    }
}
