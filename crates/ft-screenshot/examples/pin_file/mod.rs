//! "从文件贴图" with the real dialog, on synthetic files in a folder of their
//! own. The acceptance helper gives the dialog a state of its own as well.
use super::{
    picture_files::{delete_after, dialogs, four, jpeg, picture, png, Folder},
    *,
};
use windows::{
    core::{GUID, HSTRING},
    Win32::{
        System::Com::*,
        UI::Shell::{FileOpenDialog, IFileOpenDialog},
    },
};

/// `acceptance::file_dialog`
const CLIENT: GUID = GUID::from_u128(0x0f7e57f1_1e5d_4a10_b0c5_5c0e09f3f11e);
const BACK: Duration = Duration::from_millis(500);

/// Forgets the size and the folder of the acceptance dialog.
struct Forget;

impl Drop for Forget {
    fn drop(&mut self) {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let dialog: windows::core::Result<IFileOpenDialog> =
                CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER);
            if let Ok(dialog) = dialog {
                let _ = dialog.SetClientGuid(&CLIENT);
                let _ = dialog.ClearClientData();
            }
        }
    }
}

impl Host {
    fn ask_for_file(&mut self, from: HWND) {
        let _ = unsafe { AllowSetForegroundWindow(self.child.id()) };
        self.run(Action::PinFile, from, None);
    }

    /// In the foreground, as the user finds it.
    fn dialog(&mut self, from: HWND) -> HWND {
        self.ask_for_file(from);
        while !matches!(self.next(), FromHelper::State(s) if s.dialog) {}
        wait("dialog", || {
            dialogs(self.child.id()).first() == Some(&front())
        });
        front()
    }

    fn visible_pins(&self) -> Vec<HWND> {
        let mut pins = self.windows(PIN);
        pins.retain(|h| visible(*h));
        pins
    }
}

/// Enters the name and presses "打开".
fn choose(dialog: HWND, name: &str) -> Instant {
    let text = HSTRING::from(name);
    unsafe {
        // The name is a combo box with this id in the dialog.
        let field = GetDlgItem(Some(dialog), 1148).unwrap();
        let l = LPARAM(text.as_ptr() as isize);
        SendMessageW(field, WM_SETTEXT, None, Some(l));
    }
    let start = Instant::now();
    post(dialog, IDOK);
    start
}

fn post(dialog: HWND, button: MESSAGEBOX_RESULT) {
    unsafe {
        PostMessageW(
            Some(dialog),
            WM_COMMAND,
            WPARAM(button.0 as usize),
            LPARAM(0),
        )
    }
    .unwrap();
}

/// The user goes to another program. This process has no right to take the
/// foreground from the dialog, but Windows gives it to the next window.
fn leave(dialog: HWND, to: HWND) {
    let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
    unsafe {
        SetWindowPos(to, Some(dialog), 0, 0, 0, 0, flags).unwrap();
        let _ = ShowWindowAsync(dialog, SW_MINIMIZE);
        wait_front(to);
        let _ = ShowWindowAsync(dialog, SW_SHOWNOACTIVATE);
    }
    wait("restored", || !unsafe { IsIconic(dialog) }.as_bool());
    assert_eq!(front(), to);
}

pub fn run(user: HWND, other: HWND) {
    let _forget = Forget;
    let folder = Folder::new();
    let files = format!("--files={}", folder.0.display());
    focus(user, other, &files);
    times(user, &folder, &files);
    sources(user, &folder, &files);
}

fn focus(user: HWND, other: HWND, files: &str) {
    let mut host = Host::new(&[files]);
    activate(user);
    let dialog = host.dialog(user);
    // Behind another program, it is the same one that comes back.
    leave(dialog, other);
    host.ask_for_file(other);
    wait_front(dialog);
    assert_eq!(dialogs(host.child.id()), [dialog]);
    // Out of sight, as after "show the desktop".
    let _ = unsafe { ShowWindowAsync(dialog, SW_MINIMIZE) };
    wait("minimized", || {
        unsafe { IsIconic(dialog) }.as_bool() && front() != dialog
    });
    host.ask_for_file(other);
    wait_front(dialog);
    wait("restored", || !unsafe { IsIconic(dialog) }.as_bool());
    // Longer than an idle helper lives.
    let until = Instant::now() + Duration::from_secs(33);
    while Instant::now() < until {
        pump();
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(visible(dialog));
    let start = Instant::now();
    post(dialog, IDCANCEL);
    wait_front(user);
    let back = start.elapsed();
    assert!(back < BACK, "{back:?}");
    while !matches!(host.next(), FromHelper::State(s) if s == State::default()) {}
    host.quiet(300);
    // The user has moved on.
    let dialog = host.dialog(user);
    leave(dialog, other);
    post(dialog, IDCANCEL);
    wait("closed", || dialogs(host.child.id()).is_empty());
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(front(), other);
    assert!(host.visible_pins().is_empty());
    println!("pin-file: one dialog, focus back after {back:?}, or left alone");
}

fn times(user: HWND, folder: &Folder, files: &str) {
    let names = four(&picture(3840, 2160)).map(|(kind, bytes)| {
        let name = format!("4k.{kind}");
        folder.write(&name, &bytes);
        name
    });
    for name in names {
        let mut seen = Vec::new();
        let mut back = Duration::ZERO;
        let mut warm = Host::new(&[files]);
        for round in 0..6 {
            let mut cold = (round < 3).then(|| Host::new(&[files]));
            let host = cold.as_mut().unwrap_or(&mut warm);
            let pins = host.visible_pins().len();
            activate(user);
            let dialog = host.dialog(user);
            let start = choose(dialog, &name);
            let mut returned = None;
            wait(&name, || {
                if front() == user {
                    returned.get_or_insert_with(|| start.elapsed());
                }
                host.visible_pins().len() > pins
            });
            seen.push(start.elapsed());
            wait_front(user);
            back = back.max(returned.unwrap_or_else(|| start.elapsed()));
        }
        assert!(back < BACK, "{back:?}");
        println!(
            "pin-file: {name}: first {:?}, later {:?}, focus back within {back:?}",
            &seen[..3],
            &seen[3..]
        );
    }
}

fn sources(user: HWND, folder: &Folder, files: &str) {
    let mut host = Host::new(&[files]);
    let size = |h: HWND| {
        let r = rect(h);
        (r.right - r.left, r.bottom - r.top)
    };
    // The name says nothing about the format, and an orientation is applied.
    folder.write("a.jpg", &png(&picture(400, 300)));
    folder.write("b", &png(&picture(400, 300)));
    folder.write("turned.jpg", &jpeg(&picture(300, 200), 6));
    let expected = [
        ("a.jpg", (404, 304)),
        ("b", (404, 304)),
        ("turned.jpg", (204, 304)),
    ];
    let mut pins: Vec<HWND> = Vec::new();
    for (name, expected) in expected {
        let path = folder.0.join(name);
        let written = || std::fs::metadata(&path).unwrap().modified().unwrap();
        let before = written();
        activate(user);
        let dialog = host.dialog(user);
        choose(dialog, name);
        wait(name, || host.visible_pins().len() > pins.len());
        let now = host.visible_pins();
        let new = *now.iter().find(|h| !pins.contains(h)).unwrap();
        assert_eq!(size(new), expected, "{name}");
        // The file is free again.
        assert_eq!(written(), before);
        let moved = folder.0.join("moved");
        std::fs::rename(&path, &moved).unwrap();
        std::fs::remove_file(&moved).unwrap();
        pins = now;
    }
    host.until(|s| s.pins == 3 && !s.loading && !s.dialog);
    // Gone between the choice and the reading.
    drop(host);
    let mut host = Host::new(&[files, "--lose-file"]);
    let path = folder.write("race.png", &png(&picture(400, 300)));
    activate(user);
    let dialog = host.dialog(user);
    choose(dialog, "race.png");
    assert!(delete_after(dialog, &path, Duration::from_secs(2)));
    let reason = ft_shot_core::notice::PinError::NotFound;
    while host.next() != FromHelper::Notice(Notice::PinFailed { reason }) {}
    assert!(host.visible_pins().is_empty());
    println!("pin-file: any name, turned upright, source free at once, a lost file has its notice");
}
