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

/// The address the system starts the program with.
pub const SCHEME: &str = "ms-screenclip";
/// The name under `RegisteredApplications` and the class the scheme is registered to, as the installer writes them.
pub const NAME: &str = "FinalTools";
pub const CLASS: &str = "FinalTools.ScreenClip";

/// Whether an argument of the command line asks for a capture.
pub fn asks(arg: &str) -> bool {
    arg.split_once(':').is_some_and(|(scheme, _)| scheme.eq_ignore_ascii_case(SCHEME))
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
    use super::{Standing, CLASS, NAME, SCHEME};
    use windows::core::{w, HSTRING, PCWSTR};
    use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_INPROC_SERVER};
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_SZ};
    use windows::Win32::UI::Shell::{
        ApplicationAssociationRegistration, IApplicationAssociationRegistration, ShellExecuteW, AL_EFFECTIVE, AT_URLPROTOCOL,
    };
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    pub fn standing(_: &std::path::Path) -> Standing {
        let name = HSTRING::from(NAME);
        // SAFETY: a query for the value's presence with constant names and no buffer.
        let registered = unsafe {
            RegGetValueW(HKEY_CURRENT_USER, w!("Software\\RegisteredApplications"), PCWSTR(name.as_ptr()), RRF_RT_REG_SZ, None, None, None)
        }
        .is_ok();
        Standing { registered, chosen: current().is_some_and(|c| c.eq_ignore_ascii_case(CLASS)) }
    }

    /// `IApplicationAssociationRegistration::QueryCurrentDefault` for the scheme; `None` when nothing is chosen or it
    /// could not be asked.
    fn current() -> Option<String> {
        // SAFETY: an in-process object on a thread inside an apartment; the returned text is copied, then freed once.
        unsafe {
            let ask: IApplicationAssociationRegistration = CoCreateInstance(&ApplicationAssociationRegistration, None, CLSCTX_INPROC_SERVER).ok()?;
            let text = ask.QueryCurrentDefault(&HSTRING::from(SCHEME), AT_URLPROTOCOL, AL_EFFECTIVE).ok()?;
            let class = text.to_string().ok();
            CoTaskMemFree(Some(text.0 as *const _));
            class
        }
    }

    pub fn open_settings(registered: bool) -> bool {
        let page = HSTRING::from(super::settings_page(registered));
        // SAFETY: constant strings that outlive the call. Values above 32 are successes (ShellExecuteW's page).
        unsafe { ShellExecuteW(None, w!("open"), &page, None, None, SW_SHOWNORMAL) }.0 as usize > 32
    }
}

/// Test builds: the standing is a file of the test's data folder, and no Settings page opens.
#[cfg(feature = "desktop-tests")]
mod real {
    use super::Standing;

    pub fn standing(data_dir: &std::path::Path) -> Standing {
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

pub use real::{open_settings, standing};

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
