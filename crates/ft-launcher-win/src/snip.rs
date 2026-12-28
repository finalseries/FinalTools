//! FinalTools as the system's screenshot program: the one Windows starts for `ms-screenclip:` addresses.
//!
//! The installer registers FinalTools for the scheme (`installer/FinalTools.iss`); this module reads what came of it and
//! opens the Settings page where the person chooses. It writes nothing. What it rests on (pages opened 2026-12-23):
//! - A program cannot make itself the default; the platform leaves that to the person
//!   (https://learn.microsoft.com/en-us/windows/apps/develop/windows-integration/default-apps-platform), so there is a
//!   guide here and no setter.
//! - `ms-settings:defaultapps?registeredAppUser=<name>` opens the page of a program registered for this user
//!   (https://learn.microsoft.com/en-us/windows/apps/develop/launch/launch-default-apps-settings).
//! - The registration (https://learn.microsoft.com/en-us/windows/win32/shell/default-programs).
//! - `ms-screenclip:` (https://learn.microsoft.com/en-us/windows/apps/develop/launch/launch-snipping-tool). Its options
//!   are not read: every such address starts one capture, whatever a page or a program put in it.
//! - A change of the associations is told by `SHCNE_ASSOCCHANGED`, "also be sent for registered protocols"
//!   (https://learn.microsoft.com/en-us/windows/win32/api/shlobj_core/nf-shlobj_core-shchangenotify), which
//!   `SHChangeNotifyRegister` brings to a window
//!   (https://learn.microsoft.com/en-us/windows/win32/api/shlobj_core/nf-shlobj_core-shchangenotifyregister). No page
//!   says that Settings sends it for every choice, so the standing is read at the page and at a capture as well.

use ft_common::lang::Text;
use ft_common::summon::Hotkey;

/// The address the system starts the program with.
pub const SCHEME: &str = "ms-screenclip";
/// The name under `RegisteredApplications` and the class the scheme is registered to, as the installer writes them.
pub const NAME: &str = "FinalTools";
pub const CLASS: &str = "FinalTools.ScreenClip";

/// Sent to the launcher's window as an association changed; [`heard`] frees what came with it and posts
/// [`WM_ASSOCIATIONS_READ`].
pub const WM_ASSOCIATIONS: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 35;
/// The standing is to be read again.
pub const WM_ASSOCIATIONS_READ: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 36;

/// Whether an argument of the command line asks for a capture.
pub fn asks(arg: &str) -> bool {
    arg.split_once(':').is_some_and(|(scheme, _)| scheme.eq_ignore_ascii_case(SCHEME))
}

/// The combination of Windows' own screenshots (the owner's rule, 2026-12-23): the system holds it while another
/// program is its screenshot program, and it is the capture's once FinalTools is.
pub const KEY: Hotkey = Hotkey { ctrl: false, alt: true, shift: true, win: false, virtual_key: b'S' as u16 };

/// What to say of [`KEY`] while it cannot be had for that reason: another combination is not the only way out.
pub const KEY_HELD: Text = Text::new("现在由系统截图占用，把 Windows 默认截图程序改为 FinalTools 就能用", "The Windows screenshot tool is using this shortcut. To use it here, make FinalTools the default screenshot app in Windows");

/// Whether `hk`, which another program holds, comes free by making FinalTools the system's screenshot program, which
/// Windows offers only for one the installer registered.
pub fn frees(hk: Hotkey, standing: Standing) -> bool {
    hk == KEY && standing.registered && !standing.chosen
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Standing {
    /// The installer registered FinalTools: Windows offers it.
    pub registered: bool,
    /// The person chose it.
    pub chosen: bool,
}

#[cfg(not(feature = "desktop-tests"))]
mod real {
    use super::{Standing, NAME, SCHEME};
    use windows::core::{w, HSTRING, PCWSTR};
    use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_INPROC_SERVER};
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_SZ};
    use windows::Win32::UI::Shell::{
        ApplicationAssociationRegistration, IApplicationAssociationRegistration, SHChangeNotification_Lock, SHChangeNotification_Unlock,
        SHChangeNotifyDeregister, SHChangeNotifyEntry, SHChangeNotifyRegister, ShellExecuteW, AL_EFFECTIVE, AT_URLPROTOCOL, SHCNE_ASSOCCHANGED,
        SHCNRF_NewDelivery, SHCNRF_ShellLevel,
    };
    use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_NO_ASSOCIATION, HANDLE, HWND, LPARAM, WPARAM};
    use windows::Win32::UI::Shell::Common::ITEMIDLIST;
    use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, SW_SHOWNORMAL};

    pub fn standing(_: &std::path::Path, last: Standing) -> Standing {
        let name = HSTRING::from(NAME);
        // SAFETY: a query for the value's presence with constant names and no buffer.
        let registered = unsafe {
            RegGetValueW(HKEY_CURRENT_USER, w!("Software\\RegisteredApplications"), PCWSTR(name.as_ptr()), RRF_RT_REG_SZ, None, None, None)
        };
        Standing {
            registered: if registered.is_ok() { true } else { registered != ERROR_FILE_NOT_FOUND && last.registered },
            chosen: super::chosen(current(), last.chosen),
        }
    }

    /// `IApplicationAssociationRegistration::QueryCurrentDefault` for the scheme; `Ok(None)` when it has no program.
    fn current() -> windows::core::Result<Option<String>> {
        // SAFETY: an in-process object on a thread inside an apartment; the returned text is copied, then freed once.
        unsafe {
            let ask: IApplicationAssociationRegistration = CoCreateInstance(&ApplicationAssociationRegistration, None, CLSCTX_INPROC_SERVER)?;
            let text = match ask.QueryCurrentDefault(&HSTRING::from(SCHEME), AT_URLPROTOCOL, AL_EFFECTIVE) {
                Ok(text) => text,
                // What the system answers for a scheme nothing is registered for (seen on Windows 11, 2026-12-23).
                Err(e) if e.code() == ERROR_NO_ASSOCIATION.to_hresult() => return Ok(None),
                Err(e) => return Err(e),
            };
            let class = text.to_string();
            CoTaskMemFree(Some(text.0 as *const _));
            Ok(Some(class?))
        }
    }

    /// The window hears of changed associations until this is dropped.
    pub struct Watch(u32);

    impl Watch {
        pub fn start(hwnd: HWND) -> Option<Watch> {
            // An empty list is the desktop, the root of the shell's names.
            let mut root = ITEMIDLIST::default();
            let entry = SHChangeNotifyEntry { pidl: &mut root, fRecursive: true.into() };
            // SAFETY: one entry of this frame, which the call reads; the window is this thread's own.
            let id = unsafe {
                SHChangeNotifyRegister(hwnd, SHCNRF_ShellLevel | SHCNRF_NewDelivery, SHCNE_ASSOCCHANGED.0 as i32, super::WM_ASSOCIATIONS, 1, &entry)
            };
            if id == 0 {
                crate::util::log("screenshot: changes of the default programs are not told; they are read at the page and at a capture");
            }
            (id != 0).then(|| Watch(id))
        }
    }

    impl Drop for Watch {
        fn drop(&mut self) {
            // SAFETY: the registration made above, once.
            let _ = unsafe { SHChangeNotifyDeregister(self.0) };
        }
    }

    /// The message's shared memory is taken and given back unread: which association changed is asked of the system.
    pub fn heard(hwnd: HWND, wp: WPARAM, lp: LPARAM) {
        // SAFETY: the two numbers of a WM_ASSOCIATIONS as they came; a lock that was refused is not unlocked. Then a
        // message without data to the program's own window.
        unsafe {
            let lock = SHChangeNotification_Lock(HANDLE(wp.0 as *mut _), lp.0 as u32, None, None);
            if !lock.is_invalid() {
                let _ = SHChangeNotification_Unlock(lock);
            }
            let _ = PostMessageW(Some(hwnd), super::WM_ASSOCIATIONS_READ, WPARAM(0), LPARAM(0));
        }
    }

    pub fn open_settings(registered: bool) -> bool {
        let page = HSTRING::from(super::settings_page(registered));
        // SAFETY: constant strings that outlive the call. Values above 32 are successes (ShellExecuteW's page).
        unsafe { ShellExecuteW(None, w!("open"), &page, None, None, SW_SHOWNORMAL) }.0 as usize > 32
    }
}

/// Test builds: the standing is a file of the test's data folder, no Settings page opens, and nothing is watched.
#[cfg(feature = "desktop-tests")]
mod real {
    use super::Standing;
    use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};

    pub struct Watch;

    impl Watch {
        pub fn start(_: HWND) -> Option<Watch> {
            None
        }
    }

    pub fn heard(_: HWND, _: WPARAM, _: LPARAM) {}

    pub fn standing(data_dir: &std::path::Path, _: Standing) -> Standing {
        let text = std::fs::read_to_string(data_dir.join(super::TEST_FILE)).unwrap_or_default();
        Standing { registered: text.contains("registered"), chosen: text.contains("chosen") }
    }

    pub fn open_settings(registered: bool) -> bool {
        crate::util::log(&format!("screenshot: {} would open (test build)", super::settings_page(registered)));
        true
    }
}

/// Test builds only: `registered` and `chosen`, whichever hold.
#[cfg(feature = "desktop-tests")]
pub const TEST_FILE: &str = "default-screenshot.txt";

pub use real::{heard, open_settings, standing, Watch};

/// Whether the program the system named is FinalTools. Not being told is not a no: the last answer stands.
#[cfg(any(test, not(feature = "desktop-tests")))]
fn chosen(current: windows::core::Result<Option<String>>, last: bool) -> bool {
    match current {
        Ok(class) => class.is_some_and(|c| c.eq_ignore_ascii_case(CLASS)),
        Err(e) => {
            crate::util::log(&format!("screenshot: the system's screenshot program could not be read ({e})"));
            last
        }
    }
}

/// FinalTools' own page when Windows knows it, else the list of every program.
fn settings_page(registered: bool) -> String {
    if registered { format!("ms-settings:defaultapps?registeredAppUser={NAME}") } else { "ms-settings:defaultapps".to_string() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_schemes_own_addresses_ask_for_a_capture() {
        for arg in ["ms-screenclip:", "ms-screenclip://capture/image?rectangle", "MS-ScreenClip:?source=x"] {
            assert!(asks(arg), "{arg}");
        }
        for arg in ["", "ms-screenclip", "--autostart", "ms-screenclip2:x", "http://ms-screenclip:1/", r"C:\ms-screenclip"] {
            assert!(!asks(arg), "{arg}");
        }
    }

    #[test]
    fn only_the_systems_own_combination_comes_free_with_its_default() {
        let chosen = |chosen| Standing { registered: true, chosen };
        assert!(frees(KEY, chosen(false)) && !frees(KEY, chosen(true)));
        assert!(!frees(Hotkey { shift: false, ..KEY }, chosen(false)));
        assert!(!frees(KEY, Standing::default()), "Windows' list does not have it");
    }

    #[test]
    fn a_failed_question_keeps_the_last_answer() {
        let failed = || Err(windows::core::Error::from_hresult(windows::Win32::Foundation::E_FAIL));
        for last in [true, false] {
            assert_eq!(chosen(failed(), last), last);
            assert!(!chosen(Ok(None), last));
            assert!(!chosen(Ok(Some("Other.App".into())), last));
            assert!(chosen(Ok(Some(CLASS.to_lowercase())), last));
        }
    }

    /// The installer's registration names what this module reads.
    #[test]
    fn the_installer_registers_these_names() {
        let script = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../installer/FinalTools.iss")).unwrap();
        for line in [
            format!(r#"Subkey: "Software\RegisteredApplications"; ValueType: string; ValueName: "{NAME}""#),
            format!(r#"ValueName: "{SCHEME}"; ValueData: "{CLASS}""#),
            format!(r#"Subkey: "Software\Classes\{CLASS}\shell\open\command""#),
            format!(r#"ValueName: "ApplicationName"; ValueData: "{NAME}""#),
        ] {
            assert!(script.contains(&line), "{line}");
        }
    }
}
