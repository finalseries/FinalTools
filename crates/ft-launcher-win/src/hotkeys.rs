//! The hotkey table's system side: RegisterHotKey and UnregisterHotKey on the launcher's window, the layout's
//! characters for the OEM keys, the name every text gives a hotkey, and what the recorder is fed: a key message with
//! the modifier state of that message, and WM_HOTKEY's combination.

use ft_common::summon::Hotkey;
use ft_prefs_core::keyname::{self, OemNames, OEM_KEYS};
use ft_prefs_core::recorder::{Input, Mods};
use ft_prefs_core::table::{HotkeyId, RegisterError, Registrar};
use windows::Win32::Foundation::{GetLastError, HWND, LPARAM};
use windows::Win32::UI::Input::Ime::{ImmAssociateContext, ImmGetVirtualKey, HIMC};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, GetKeyboardLayout, MapVirtualKeyExW, RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS,
    MAPVK_VK_TO_CHAR, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN, VIRTUAL_KEY, VK_CONTROL, VK_LWIN, VK_MENU,
    VK_PROCESSKEY, VK_RWIN, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{MSG, WM_KEYDOWN, WM_KEYUP, WM_SYSKEYDOWN, WM_SYSKEYUP};

/// The launcher's window, on the UI thread. Every registration carries MOD_NOREPEAT.
pub struct System {
    pub hwnd: HWND,
}

fn modifiers(hk: Hotkey) -> HOT_KEY_MODIFIERS {
    let mut m = MOD_NOREPEAT;
    for (on, f) in [(hk.ctrl, MOD_CONTROL), (hk.alt, MOD_ALT), (hk.shift, MOD_SHIFT), (hk.win, MOD_WIN)] {
        if on {
            m |= f;
        }
    }
    m
}

fn last_error() -> RegisterError {
    // SAFETY: a plain query of this thread's last error.
    RegisterError { code: unsafe { GetLastError() }.0 }
}

#[cfg(feature = "desktop-tests")]
thread_local! {
    static COUNTS: std::cell::Cell<(u32, u32)> = const { std::cell::Cell::new((0, 0)) };
}

/// Test builds only: the registrations and the releases that succeeded since start (R17), printed in the state file
/// and used by the desktop tests as a barrier and to see that nothing was released and registered again.
#[cfg(feature = "desktop-tests")]
pub fn counts() -> (u32, u32) {
    COUNTS.with(|c| c.get())
}

#[cfg(feature = "desktop-tests")]
fn count(registered: u32, released: u32) {
    COUNTS.with(|c| {
        let (a, b) = c.get();
        c.set((a + registered, b + released));
    });
}

/// Desktop-test builds: the release defaults, Alt+Space and Alt+Shift+V, are answered "already registered" before
/// any system call, so no test registers the person's own hotkeys by any path (a record, a hand edit, a start), as
/// the F16 and F17 defaults keep 恢复默认 off them (fix 1, R2). Every other combination goes to the system.
#[cfg(feature = "desktop-tests")]
fn refused_before_the_system(hk: Hotkey) -> Option<RegisterError> {
    let real = [Hotkey::DEFAULT, ft_clip_core::settings::ClipSettings::HOTKEY];
    real.contains(&hk).then_some(RegisterError { code: windows::Win32::Foundation::ERROR_HOTKEY_ALREADY_REGISTERED.0 })
}

/// The release build: no combination is refused before the system; this body exists so the unit test pair below
/// shows it, as `default_of` has its two bodies.
#[cfg(not(feature = "desktop-tests"))]
fn refused_before_the_system(_: Hotkey) -> Option<RegisterError> {
    None
}

impl Registrar for System {
    fn register(&mut self, id: HotkeyId, hk: Hotkey) -> Result<(), RegisterError> {
        if let Some(e) = refused_before_the_system(hk) {
            return Err(e);
        }
        // SAFETY: registering our own hotkey on our own window, on its thread.
        let done = unsafe { RegisterHotKey(Some(self.hwnd), id.get(), modifiers(hk), u32::from(hk.virtual_key)) }.map_err(|_| last_error());
        #[cfg(feature = "desktop-tests")]
        if done.is_ok() {
            count(1, 0);
        }
        done
    }

    fn unregister(&mut self, id: HotkeyId) -> Result<(), RegisterError> {
        // SAFETY: releasing our own hotkey on our own window, on its thread.
        let done = unsafe { UnregisterHotKey(Some(self.hwnd), id.get()) }.map_err(|_| last_error());
        #[cfg(feature = "desktop-tests")]
        if done.is_ok() {
            count(0, 1);
        }
        done
    }
}

/// `MapVirtualKeyExW(vk, MAPVK_VK_TO_CHAR, GetKeyboardLayout(0))` for each OEM key, read when a name is made.
pub fn layout_names() -> OemNames {
    // SAFETY: plain queries.
    let layout = unsafe { GetKeyboardLayout(0) };
    OemNames::from_layout(|vk| unsafe { MapVirtualKeyExW(u32::from(vk), MAPVK_VK_TO_CHAR, Some(layout)) })
}

/// The name every text gives `hk` (app.rs `hotkey_text` calls this). The layout is asked only for an OEM key.
pub fn text(hk: Hotkey) -> String {
    let oem = if OEM_KEYS.contains(&hk.virtual_key) { layout_names() } else { OemNames::NONE };
    keyname::text(hk, &oem)
}

fn down(vk: VIRTUAL_KEY) -> bool {
    // SAFETY: a plain query of this thread's key state.
    let state = unsafe { GetKeyState(i32::from(vk.0)) };
    state < 0
}

/// The modifiers of the key message being handled: GetKeyState's state "changes as a thread reads key messages from
/// its message queue", so read inside the handling of a key message it belongs to that message. Not a poll: no timer,
/// no other caller.
pub fn held_mods() -> Mods {
    Mods { ctrl: down(VK_CONTROL), alt: down(VK_MENU), shift: down(VK_SHIFT), win: down(VK_LWIN) || down(VK_RWIN) }
}

/// A key message for the recorder, or `None` for any other message. A key-down's VK_PROCESSKEY is mapped back
/// through ImmGetVirtualKey, which answers only after WM_KEYDOWN and before TranslateMessage; a key-up is taken as it
/// comes, since the recorder never matches a key-up to its key-down. `holds` says whether a row holds a combination
/// now; a key-down it holds is marked `ours` (T1).
pub fn recorder_input(msg: &MSG, holds: impl Fn(Hotkey) -> bool) -> Option<Input> {
    let vk = msg.wParam.0 as u16;
    match msg.message {
        WM_KEYDOWN | WM_SYSKEYDOWN => {
            let vk = if vk == VK_PROCESSKEY.0 {
                // SAFETY: a plain query on our own window.
                match unsafe { ImmGetVirtualKey(msg.hwnd) } {
                    0 => vk,
                    original => original as u16,
                }
            } else {
                vk
            };
            // WM_KEYDOWN's lParam bit 30: the key was down before this message.
            let repeat = msg.lParam.0 & (1 << 30) != 0;
            let mods = held_mods();
            let pressed = Hotkey { ctrl: mods.ctrl, alt: mods.alt, shift: mods.shift, win: mods.win, virtual_key: vk };
            Some(Input::KeyDown { vk, repeat, mods, ours: holds(pressed) })
        }
        WM_KEYUP | WM_SYSKEYUP => Some(Input::KeyUp { vk, mods: held_mods() }),
        _ => None,
    }
}

/// WM_HOTKEY's combination: the modifiers in lParam's low word, the virtual key in its high word.
pub fn pressed_of(lp: LPARAM) -> Hotkey {
    let low = (lp.0 & 0xFFFF) as u32;
    let has = |m: HOT_KEY_MODIFIERS| low & m.0 != 0;
    Hotkey {
        ctrl: has(MOD_CONTROL),
        alt: has(MOD_ALT),
        shift: has(MOD_SHIFT),
        win: has(MOD_WIN),
        virtual_key: ((lp.0 >> 16) & 0xFFFF) as u16,
    }
}

/// The field takes no input context, so an input method does not compose in it (ImmAssociateContext with none).
pub fn without_input_method(field: HWND) {
    // SAFETY: detaching the input method from our own control, as dialogs.rs does for the prompt's edit.
    unsafe {
        ImmAssociateContext(field, HIMC::default());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ft_clip_core::settings::ClipSettings;

    /// The release build sends every combination to the system, its own defaults included.
    #[cfg(not(feature = "desktop-tests"))]
    #[test]
    fn the_release_build_refuses_no_combination_before_the_system() {
        assert_eq!(refused_before_the_system(Hotkey::DEFAULT), None);
        assert_eq!(refused_before_the_system(ClipSettings::HOTKEY), None);
    }

    /// The desktop-test build answers the two release defaults "already registered" (1409) and no neighbour.
    #[cfg(feature = "desktop-tests")]
    #[test]
    fn the_desktop_test_build_refuses_alt_space_and_alt_shift_v() {
        let taken = Some(RegisterError { code: 1409 });
        assert_eq!(refused_before_the_system(Hotkey::DEFAULT), taken, "Alt+Space");
        assert_eq!(refused_before_the_system(ClipSettings::HOTKEY), taken, "Alt+Shift+V");
        let near = [
            Hotkey { ctrl: true, ..Hotkey::DEFAULT },
            Hotkey { shift: true, ..Hotkey::DEFAULT },
            Hotkey { virtual_key: 0x42, ..ClipSettings::HOTKEY },
            Hotkey { shift: false, ..ClipSettings::HOTKEY },
            Hotkey { ctrl: true, alt: true, shift: true, win: false, virtual_key: 0x7F },
        ];
        for hk in near {
            assert_eq!(refused_before_the_system(hk), None, "{hk:?} goes to the system");
        }
    }
}
