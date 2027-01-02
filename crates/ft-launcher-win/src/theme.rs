//! Colours that stay readable in the light and dark modes and in high contrast (WIN-13). The colour choices
//! themselves belong to 04-preferences; these are the module's defaults.

use ft_prefs_core::prefs::{Accent, ThemeMode};
use windows::Win32::Foundation::COLORREF;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rgb(pub u8, pub u8, pub u8);

impl Rgb {
    pub fn colorref(self) -> COLORREF {
        COLORREF(u32::from(self.0) | (u32::from(self.1) << 8) | (u32::from(self.2) << 16))
    }
    pub fn f32(self) -> [f32; 3] {
        [f32::from(self.0) / 255.0, f32::from(self.1) / 255.0, f32::from(self.2) / 255.0]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Palette {
    pub background: Rgb,
    pub text: Rgb,
    pub secondary: Rgb,
    /// Matched characters (REQ-51) on an unselected row; they are also bold.
    pub mark: Rgb,
    pub selected_background: Rgb,
    pub selected_text: Rgb,
    pub border: Rgb,
    pub placeholder: Rgb,
    /// A broken user item's mark (REQ-32).
    pub warning: Rgb,
}

/// The system's build number, as its own key gives it.
pub(crate) fn windows_build() -> Option<u32> {
    use windows::core::w;
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ};
    let mut text = [0u16; 16];
    let mut size = std::mem::size_of_val(&text) as u32;
    // SAFETY: a string read into a local of the size given; the call ends it with a zero.
    let r = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            w!("SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion"),
            w!("CurrentBuildNumber"),
            RRF_RT_REG_SZ,
            None,
            Some(text.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    let end = text.iter().position(|&c| c == 0)?;
    r.is_ok().then(|| String::from_utf16_lossy(&text[..end]).parse().ok()).flatten()
}

/// The real system, read in a normal build only.
#[cfg(not(feature = "desktop-tests"))]
mod real {
    use super::{windows_build, Rgb};
    use windows::core::{w, PCWSTR};
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
    use windows::Win32::Graphics::Gdi::{
        GetSysColor, COLOR_GRAYTEXT, COLOR_HIGHLIGHT, COLOR_HIGHLIGHTTEXT, COLOR_WINDOW, COLOR_WINDOWTEXT, SYS_COLOR_INDEX,
    };
    use windows::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
    use windows::Win32::UI::WindowsAndMessaging::{SystemParametersInfoW, SPI_GETHIGHCONTRAST, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS};

    fn high_contrast() -> bool {
        let mut hc = HIGHCONTRASTW { cbSize: std::mem::size_of::<HIGHCONTRASTW>() as u32, ..Default::default() };
        // SAFETY: the structure is sized and outlives the call.
        let ok = unsafe {
            SystemParametersInfoW(SPI_GETHIGHCONTRAST, hc.cbSize, Some(&mut hc as *mut _ as *mut _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0))
        }
        .is_ok();
        ok && hc.dwFlags.contains(HCF_HIGHCONTRASTON)
    }

    pub fn read_system() -> ft_prefs_core::palette::System {
        ft_prefs_core::palette::System { dark: apps_use_dark(), high_contrast: high_contrast().then(system_colours), transparency: transparency() }
    }

    /// Whether a window may let what is behind it through: the person left the system's transparency effects on
    /// (设置 → 个性化 → 颜色, re-read at `WM_SETTINGCHANGE` like the mode), on Windows 11. Windows 10 blurs too, but
    /// a window it blurs behind lags the pointer that drags it.
    fn transparency() -> bool {
        personalize(w!("EnableTransparency")).unwrap_or(1) != 0 && windows_build().is_some_and(|b| b >= 22_000)
    }

    /// Q5 (b): 01's reader, moved here unchanged (registry value, re-read at `WM_SETTINGCHANGE`).
    fn apps_use_dark() -> bool {
        personalize(w!("AppsUseLightTheme")) == Some(0)
    }

    /// One of the person's choices under 个性化; `None` when it was never made.
    fn personalize(name: PCWSTR) -> Option<u32> {
        let mut v = 0u32;
        let mut size = 4u32;
        // SAFETY: a DWORD read into a local of the right size.
        let r = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
                name,
                RRF_RT_REG_DWORD,
                None,
                Some(&mut v as *mut _ as *mut _),
                Some(&mut size),
            )
        };
        r.is_ok().then_some(v)
    }

    /// The colours of a high-contrast theme, as `GetSysColor` gives them.
    fn system_colours() -> ft_prefs_core::palette::SystemColours {
        ft_prefs_core::palette::SystemColours {
            window: from_sys(COLOR_WINDOW).into(),
            window_text: from_sys(COLOR_WINDOWTEXT).into(),
            gray_text: from_sys(COLOR_GRAYTEXT).into(),
            highlight: from_sys(COLOR_HIGHLIGHT).into(),
            highlight_text: from_sys(COLOR_HIGHLIGHTTEXT).into(),
        }
    }

    fn from_sys(i: SYS_COLOR_INDEX) -> Rgb {
        // SAFETY: plain query.
        let c = unsafe { GetSysColor(i) };
        Rgb((c & 0xFF) as u8, ((c >> 8) & 0xFF) as u8, ((c >> 16) & 0xFF) as u8)
    }
}

/// The system's side of the palette (the mode, B7's high contrast and its colours), read here and nowhere else (R1):
/// once per `refresh_palette`. A desktop-tests build reads a fixed stand-in instead (light, no high
/// contrast, no transparency): a test never depends on, or changes, the machine's theme.
pub fn system() -> ft_prefs_core::palette::System {
    #[cfg(not(feature = "desktop-tests"))]
    return real::read_system();
    #[cfg(feature = "desktop-tests")]
    return TEST_SYSTEM.with(|t| t.get());
}

#[cfg(feature = "desktop-tests")]
thread_local! {
    static TEST_SYSTEM: std::cell::Cell<ft_prefs_core::palette::System> = const {
        std::cell::Cell::new(ft_prefs_core::palette::System { dark: false, high_contrast: None, transparency: false })
    };
}

impl From<ft_actions_core::tools::Rgb> for Rgb {
    fn from(c: ft_actions_core::tools::Rgb) -> Rgb {
        Rgb(c.0, c.1, c.2)
    }
}

impl From<Rgb> for ft_actions_core::tools::Rgb {
    fn from(c: Rgb) -> ft_actions_core::tools::Rgb {
        ft_actions_core::tools::Rgb(c.0, c.1, c.2)
    }
}

/// The nine roles of a resolved palette; the look stays with the caller that needs it.
impl From<ft_prefs_core::palette::Palette> for Palette {
    fn from(p: ft_prefs_core::palette::Palette) -> Palette {
        Palette {
            background: p.background.into(),
            text: p.text.into(),
            secondary: p.secondary.into(),
            mark: p.mark.into(),
            selected_background: p.selected_background.into(),
            selected_text: p.selected_text.into(),
            border: p.border.into(),
            placeholder: p.placeholder.into(),
            warning: p.warning.into(),
        }
    }
}

/// The palette of the windows, for the preferences as a whole and the 外观主题 they wear.
pub fn worn(prefs: &ft_prefs_core::prefs::Prefs, system: ft_prefs_core::palette::System, skin: Option<&ft_prefs_core::skin::Skin>) -> ft_prefs_core::palette::Palette {
    let accent = ft_prefs_core::skin::accent(prefs, system.dark, skin);
    ft_prefs_core::palette::Palette::resolve_in(prefs.theme, accent, system, skin)
}

/// The palette drawn for these preferences on `system` (one read of [`system`], shared with the 外观 page's line).
pub fn current(mode: ThemeMode, accent: Accent, system: ft_prefs_core::palette::System) -> ft_prefs_core::palette::Palette {
    ft_prefs_core::palette::Palette::resolve(mode, accent, system)
}
