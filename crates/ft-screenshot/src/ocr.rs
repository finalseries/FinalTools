//! The recognition engine built into Windows (SC-REQ-801). Everything here runs
//! on this computer. Languages are installed by the user in Windows Settings,
//! never from here.
//! https://learn.microsoft.com/en-us/uwp/api/windows.media.ocr.ocrengine
use crate::platform::report;
use ft_shot_core::{
    ocr::{Language, Languages},
    wire::FromHelper,
};
use windows::{
    Media::Ocr::OcrEngine,
    Win32::System::WinRT::{RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED},
};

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
fn languages() -> Option<Languages> {
    let _runtime = Runtime::enter().ok()?;
    let installed = OcrEngine::AvailableRecognizerLanguages().ok()?;
    let mut list = Vec::new();
    // By index: the view's iterator ends at an element it could not read, and
    // a list cut short would pass for one with languages missing.
    for index in 0..installed.Size().ok()? {
        let language = installed.GetAt(index).ok()?;
        list.try_reserve(1).ok()?;
        list.push(Language {
            tag: text(&language.LanguageTag().ok()?)?,
            name: text(&language.DisplayName().ok()?)?,
        });
    }
    list.try_into().ok()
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
struct Runtime;

impl Runtime {
    fn enter() -> windows::core::Result<Self> {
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
    use super::{languages, text};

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
