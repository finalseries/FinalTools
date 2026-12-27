//! 04's REQ-442: the language of the interface, from the setting and from the language Windows shows itself in.

use std::sync::OnceLock;

use ft_common::lang::{self, Lang};
use ft_prefs_core::prefs::UiLanguage;

/// What 跟随系统 gives. Read once: a Windows that changes its language signs the user out.
pub fn system() -> Lang {
    static SYSTEM: OnceLock<Lang> = OnceLock::new();
    *SYSTEM.get_or_init(|| shown_in().map_or(Lang::Zh, |tag| Lang::of_windows(&tag)))
}

/// The process and this thread go over to what `wanted` asks for; false when they are in it already.
pub fn apply(wanted: UiLanguage) -> bool {
    let to = wanted.lang(system());
    if lang::current() == to {
        return false;
    }
    lang::set(to);
    true
}

/// The language the person's Windows shows itself in, by its name.
#[cfg(not(feature = "desktop-tests"))]
fn shown_in() -> Option<String> {
    use windows::core::PWSTR;
    use windows::Win32::Globalization::{GetUserPreferredUILanguages, MUI_LANGUAGE_NAME};
    let (mut count, mut len) = (0, 0);
    // SAFETY: asks for the length first, then hands over a buffer of that length.
    let names = unsafe {
        GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, None, &mut len).ok()?;
        let mut names = vec![0u16; len as usize];
        GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, Some(PWSTR(names.as_mut_ptr())), &mut len).ok()?;
        names
    };
    // Each name ends in a zero; the first is the one in use.
    names.split(|c| *c == 0).next().filter(|n| !n.is_empty()).map(String::from_utf16_lossy)
}

/// A test build shows the same on every machine, unless the test says which Windows it plays.
#[cfg(feature = "desktop-tests")]
fn shown_in() -> Option<String> {
    std::env::var("FT_TEST_SYSTEM_LANGUAGE").ok()
}
