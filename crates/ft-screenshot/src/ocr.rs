//! The recognition engine built into Windows (SC-REQ-801). Everything here runs
//! on this computer. Languages are installed by the user in Windows Settings,
//! never from here.
//! https://learn.microsoft.com/en-us/uwp/api/windows.media.ocr.ocrengine
mod capture;
pub mod engine;
#[cfg(any(test, feature = "shot-test-actions"))]
#[cfg_attr(not(feature = "shot-test-actions"), allow(dead_code))]
pub mod fake;
mod hint;
pub mod pins;
#[cfg(test)]
mod pins_tests;
pub mod recognizer;
#[cfg(test)]
mod recognizer_tests;
pub mod winrt;

pub use hint::Place;

use crate::platform::report;
use ft_shot_core::{
    ocr::{chinese_name, Language, Languages},
    wire::FromHelper,
};
use std::sync::Mutex;
use windows::{
    core::HSTRING,
    Media::Ocr::OcrEngine,
    Win32::{
        Foundation::{HWND, LPARAM, WPARAM},
        Globalization::{GetLocaleInfoEx, GetUserDefaultUILanguage, LOCALE_SENGLISHDISPLAYNAME},
        System::{
            Com::CoIncrementMTAUsage,
            WinRT::{RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED},
        },
        UI::WindowsAndMessaging::{PostMessageW, WM_NULL},
    },
};

/// Makes the event loop turn once more, from any thread.
pub fn wake(control: HWND) -> impl Fn() + Send + Sync {
    let address = control.0 as usize;
    move || unsafe {
        let control = HWND(address as *mut _);
        let _ = PostMessageW(Some(control), WM_NULL, WPARAM(0), LPARAM(0));
    }
}

/// Answers from a thread of its own, so that a slow system call holds up
/// neither the heartbeat nor any window. The host never asks again before the
/// answer, so there is one such thread at most.
pub fn report_languages() {
    let answer = |list| report(FromHelper::Languages { list });
    let worker = std::thread::Builder::new().name("shot-languages".into());
    if worker.spawn(move || answer(languages())).is_err() {
        answer(None);
    }
}

/// https://learn.microsoft.com/en-us/uwp/api/windows.media.ocr.ocrengine.availablerecognizerlanguages
pub fn languages() -> Option<Languages> {
    let _runtime = Runtime::enter().ok()?;
    installed()
}

/// Call with the runtime entered.
fn installed() -> Option<Languages> {
    let installed = OcrEngine::AvailableRecognizerLanguages().ok()?;
    let own_is_simplified = is_simplified_chinese(unsafe { GetUserDefaultUILanguage() });
    let mut list = Vec::new();
    // By index: the view's iterator ends at an element it could not read, and
    // a list cut short would pass for one with languages missing.
    for index in 0..installed.Size().ok()? {
        let language = installed.GetAt(index).ok()?;
        list.try_reserve(1).ok()?;
        let tag = language.LanguageTag().ok()?;
        let own = text(&language.DisplayName().ok()?)?;
        let english = english_name(&tag).unwrap_or_else(|| own.clone());
        let tag = text(&tag)?;
        list.push(Language {
            name: if own_is_simplified {
                own
            } else {
                chinese_name(&tag).unwrap_or_else(|| english.clone())
            },
            tag,
            english,
        });
    }
    list.try_into().ok()
}

/// Whether `DisplayName` is in simplified Chinese, given the language Windows is
/// in, which is the one it uses.
/// https://learn.microsoft.com/en-us/windows/win32/api/winnls/nf-winnls-getuserdefaultuilanguage
fn is_simplified_chinese(windows: u16) -> bool {
    // zh-Hans, zh-CN and zh-SG. The others are in traditional characters.
    matches!(windows, 0x0004 | 0x0804 | 0x1004)
}

/// None if the system knows none for this tag.
/// https://learn.microsoft.com/en-us/windows/win32/api/winnls/nf-winnls-getlocaleinfoex
fn english_name(tag: &HSTRING) -> Option<String> {
    let mut name = [0; 256];
    // The length includes the null.
    let length = unsafe { GetLocaleInfoEx(tag, LOCALE_SENGLISHDISPLAYNAME, Some(&mut name)) };
    let length = usize::try_from(length).ok()?.checked_sub(1)?;
    text(&name[..length]).filter(|name| !name.is_empty())
}

/// None if there is no memory for it.
fn text(wide: &[u16]) -> Option<String> {
    let mut text = String::new();
    // One UTF-16 unit takes at most three bytes, so nothing below allocates.
    text.try_reserve_exact(wide.len().checked_mul(3)?).ok()?;
    let chars = char::decode_utf16(wide.iter().copied());
    text.extend(chars.map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER)));
    Some(text)
}

/// The runtime on a thread that has no other use of COM.
/// https://learn.microsoft.com/en-us/windows/win32/api/roapi/nf-roapi-roinitialize
pub struct Runtime;

impl Runtime {
    pub fn enter() -> windows::core::Result<Self> {
        static KEPT: Mutex<bool> = Mutex::new(false);
        let mut kept = KEPT.lock().unwrap_or_else(|e| e.into_inner());
        if !*kept {
            // The `windows` crate keeps class factories for the whole process.
            // Without this, the last thread to leave unloads the DLLs behind
            // them, and the next use of a factory crashes. Never undone.
            // https://learn.microsoft.com/en-us/windows/win32/api/combaseapi/nf-combaseapi-coincrementmtausage
            unsafe { CoIncrementMTAUsage()? };
            *kept = true;
        }
        drop(kept);
        // SAFETY: balanced by Drop on the same thread, which owns no other COM state.
        unsafe { RoInitialize(RO_INIT_MULTITHREADED)? };
        Ok(Self)
    }
}

impl Drop for Runtime {
    fn drop(&mut self) {
        // SAFETY: exactly one successful RoInitialize precedes this.
        unsafe { RoUninitialize() };
    }
}

#[cfg(test)]
mod tests {
    use super::{is_simplified_chinese, languages, text};

    #[test]
    fn names_from_a_windows_in_traditional_chinese_are_not_taken_as_simplified() {
        for simplified in [0x0004, 0x0804, 0x1004] {
            assert!(is_simplified_chinese(simplified), "{simplified:#x}");
        }
        // Traditional as such, Taiwan, Hong Kong, Macao, then German and English.
        for other in [0x7c04, 0x0404, 0x0c04, 0x1404, 0x0407, 0x0409] {
            assert!(!is_simplified_chinese(other), "{other:#x}");
        }
    }

    /// Whatever is installed. Each call used to unload what the next one needed.
    #[test]
    fn asking_again_from_another_thread_works() {
        let ask = || std::thread::spawn(languages).join().unwrap();
        let first = ask();
        for _ in 0..5 {
            assert!(ask() == first);
        }
    }

    /// None would be a failed read: a computer without any language has an
    /// empty list.
    #[test]
    fn the_languages_of_this_computer_are_read() {
        assert!(languages().is_some());
    }

    #[test]
    fn system_names_survive_the_conversion() {
        for name in ["", "en-US", "简体中文(中国大陆)", "𠮷 é"] {
            let wide: Vec<u16> = name.encode_utf16().collect();
            assert_eq!(text(&wide).as_deref(), Some(name));
        }
        assert_eq!(text(&[0x61, 0xd800]).as_deref(), Some("a\u{fffd}"));
    }
}
