//! 04's REQ-442: the language of the interface, from the setting and from the language Windows shows itself in.

use std::sync::OnceLock;

use ft_common::lang::{self, Lang};
use ft_prefs_core::prefs::UiLanguage;

/// What 跟随系统 gives. Read once: a Windows that changes its language signs the user out.
pub fn system() -> Lang {
    static SYSTEM: OnceLock<Lang> = OnceLock::new();
    *SYSTEM.get_or_init(|| Lang::of_windows(shown_in()))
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

/// The language the person's Windows shows itself in, as a language identifier. The installer asks the same.
#[cfg(not(feature = "desktop-tests"))]
fn shown_in() -> u16 {
    // SAFETY: reads a setting of the user's.
    unsafe { windows::Win32::Globalization::GetUserDefaultUILanguage() }
}

/// A test build shows the same on every machine, unless the test says which Windows it plays, as `0409`.
#[cfg(feature = "desktop-tests")]
fn shown_in() -> u16 {
    std::env::var("FT_TEST_SYSTEM_LANGUAGE").ok().and_then(|id| u16::from_str_radix(&id, 16).ok()).unwrap_or(0x0804)
}
