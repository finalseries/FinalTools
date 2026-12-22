//! `Windows.Media.Ocr`. Everything runs on this computer. Nothing here
//! installs a language, opens Windows Settings or uses the network.
use super::{
    engine::{Engine, Failure, Installed, Picture, Stop},
    Runtime,
};
use ft_shot_core::ocr::{Languages, Text};
use std::sync::{mpsc, Arc};
use windows::{
    core::{Error, Interface, HSTRING},
    Globalization::Language,
    Graphics::Imaging::{BitmapAlphaMode, BitmapPixelFormat, SoftwareBitmap},
    Media::Ocr::{OcrEngine, OcrResult},
    Storage::Streams::Buffer,
    System::UserProfile::GlobalizationPreferences,
    Win32::{
        Foundation::{ERROR_NOT_ENOUGH_MEMORY, E_OUTOFMEMORY},
        System::WinRT::IBufferByteAccess,
    },
};

/// Each recognition gets an engine of its own. One engine refuses a second
/// picture while it is busy, and also right after a cancellation.
pub struct System;

impl From<Error> for Failure {
    fn from(error: Error) -> Self {
        let memory = [E_OUTOFMEMORY, ERROR_NOT_ENOUGH_MEMORY.to_hresult()];
        if memory.contains(&error.code()) {
            Self::Memory
        } else {
            Self::Failed
        }
    }
}

impl Engine for System {
    fn installed(&self) -> Option<Installed> {
        let _runtime = Runtime::enter().ok()?;
        let languages = super::installed()?;
        Some(Installed {
            preferred: preferred(&languages),
            // https://learn.microsoft.com/en-us/uwp/api/windows.media.ocr.ocrengine.maximagedimension
            max: OcrEngine::MaxImageDimension().ok()?,
            languages,
        })
    }

    fn recognize(
        &self,
        language: &str,
        picture: Picture,
        stop: &Arc<Stop>,
    ) -> Result<Vec<u16>, Failure> {
        let _runtime = Runtime::enter()?;
        let bitmap = bitmap(picture)?;
        let language = Language::CreateLanguage(&HSTRING::from(language))?;
        let engine = OcrEngine::TryCreateFromLanguage(&language)?;
        text(&run(&engine, &bitmap, stop)?)
    }
}

/// The system decides which tags match. zh-CN finds zh-Hans-CN, for example.
/// https://learn.microsoft.com/en-us/uwp/api/windows.system.userprofile.globalizationpreferences.languages
/// https://learn.microsoft.com/en-us/uwp/api/windows.media.ocr.ocrengine.islanguagesupported
fn preferred(languages: &Languages) -> Option<usize> {
    let resolve = |tag: &HSTRING| {
        let language = Language::CreateLanguage(tag).ok()?;
        if !OcrEngine::IsLanguageSupported(&language).ok()? {
            return None;
        }
        let engine = OcrEngine::TryCreateFromLanguage(&language).ok()?;
        let tag = super::text(&engine.RecognizerLanguage().ok()?.LanguageTag().ok()?)?;
        languages.iter().position(|l| l.tag == tag)
    };
    GlobalizationPreferences::Languages()
        .ok()?
        .into_iter()
        .find_map(|tag| resolve(&tag))
}

/// Holds up to three copies of the pixels for a moment, and one afterwards.
/// https://learn.microsoft.com/en-us/uwp/api/windows.graphics.imaging.softwarebitmap.createcopywithalphafrombuffer
fn bitmap(picture: Picture) -> Result<SoftwareBitmap, Failure> {
    let pixels = picture.bgra();
    let len = u32::try_from(pixels.len()).map_err(|_| Failure::Memory)?;
    let (width, height) = picture.size();
    let side = |n: u32| i32::try_from(n).map_err(|_| Failure::Failed);
    let buffer = Buffer::Create(len)?;
    buffer.SetLength(len)?;
    let access: IBufferByteAccess = buffer.cast()?;
    // SAFETY: the buffer has room for `len` bytes and nobody else has it yet.
    // https://learn.microsoft.com/en-us/windows/win32/api/robuffer/nf-robuffer-ibufferbyteaccess-buffer
    unsafe {
        access
            .Buffer()?
            .copy_from_nonoverlapping(pixels.as_ptr(), pixels.len())
    };
    Ok(SoftwareBitmap::CreateCopyWithAlphaFromBuffer(
        &buffer,
        BitmapPixelFormat::Bgra8,
        side(width)?,
        side(height)?,
        // The fourth byte of a capture has no meaning.
        BitmapAlphaMode::Ignore,
    )?)
}

/// https://learn.microsoft.com/en-us/uwp/api/windows.media.ocr.ocrengine.recognizeasync
fn run(
    engine: &OcrEngine,
    bitmap: &SoftwareBitmap,
    stop: &Arc<Stop>,
) -> Result<OcrResult, Failure> {
    if stop.requested() {
        return Err(Failure::Failed);
    }
    let operation = engine.RecognizeAsync(bitmap)?;
    let (tx, rx) = mpsc::channel();
    let done = stop.clone();
    operation.when(move |result| {
        let _ = tx.send(result);
        done.finish();
    })?;
    if stop.wait() {
        // Only a request, with no promise when it takes effect. This thread
        // keeps the runtime alive until the engine lets go of the picture.
        // https://learn.microsoft.com/en-us/uwp/api/windows.foundation.iasyncinfo.cancel
        let _ = operation.Cancel();
        stop.wait_done();
    }
    Ok(rx.recv().map_err(|_| Failure::Failed)??)
}

fn text(result: &OcrResult) -> Result<Vec<u16>, Failure> {
    let mut text = Text::default();
    for line in result.Lines()? {
        for word in line.Words()? {
            text.word(&word.Text()?).map_err(|_| Failure::Memory)?;
        }
        text.end_line();
    }
    Ok(text.finish())
}
