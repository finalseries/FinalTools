//! `Windows.Media.Ocr`. Everything runs on this computer. Nothing here
//! installs a language, opens Windows Settings or uses the network.
use super::{
    engine::{Engine, Failure, Installed, Picture, Stop},
    Runtime,
};
use ft_shot_core::ocr::{Area, Languages, Page};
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
    ) -> Result<Page, Failure> {
        let _runtime = Runtime::enter()?;
        let bitmap = bitmap(picture)?;
        let language = Language::CreateLanguage(&HSTRING::from(language))?;
        let engine = OcrEngine::TryCreateFromLanguage(&language)?;
        page(&run(&engine, &bitmap, stop)?)
    }
}

// The lists of the system are read by index. Their iterators end at an element
// that could not be read, and text cut short would pass for all of it.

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
    let wanted = GlobalizationPreferences::Languages().ok()?;
    for index in 0..wanted.Size().ok()? {
        let found = resolve(&wanted.GetAt(index).ok()?);
        if found.is_some() {
            return found;
        }
    }
    None
}

/// Holds up to three copies of the pixels for a moment, and one afterwards.
/// https://learn.microsoft.com/en-us/uwp/api/windows.graphics.imaging.softwarebitmap.createcopywithalphafrombuffer
fn bitmap(picture: Picture) -> Result<SoftwareBitmap, Failure> {
    let pixels = picture.bgra();
    let (width, height) = picture.size();
    let buffer = buffer(pixels.len(), |copy| {
        copy.copy_from_slice(pixels);
        on_white(copy);
    })?;
    Ok(SoftwareBitmap::CreateCopyWithAlphaFromBuffer(
        &buffer,
        BitmapPixelFormat::Bgra8,
        side(width)?,
        side(height)?,
        BitmapAlphaMode::Ignore,
    )?)
}

fn side(n: u32) -> Result<i32, Failure> {
    i32::try_from(n).map_err(|_| Failure::Failed)
}

fn buffer(len: usize, fill: impl FnOnce(&mut [u8])) -> Result<Buffer, Failure> {
    let short = u32::try_from(len).map_err(|_| Failure::Memory)?;
    let buffer = Buffer::Create(short)?;
    buffer.SetLength(short)?;
    let access: IBufferByteAccess = buffer.cast()?;
    // SAFETY: the buffer has room for `len` bytes and nobody else has it yet.
    // https://learn.microsoft.com/en-us/windows/win32/api/robuffer/nf-robuffer-ibufferbyteaccess-buffer
    fill(unsafe {
        let at = access.Buffer()?;
        at.write_bytes(0, len);
        std::slice::from_raw_parts_mut(at, len)
    });
    Ok(buffer)
}

/// `fill` gets one byte for each pixel. Call with the runtime entered.
pub fn recognize_grey(
    language: &str,
    (width, height): (u32, u32),
    fill: impl FnOnce(&mut [u8]),
    stop: &Arc<Stop>,
) -> Result<OcrResult, Failure> {
    let len = width as usize * height as usize;
    let bitmap = SoftwareBitmap::CreateCopyFromBuffer(
        &buffer(len, fill)?,
        BitmapPixelFormat::Gray8,
        side(width)?,
        side(height)?,
    )?;
    let language = Language::CreateLanguage(&HSTRING::from(language))?;
    run(&OcrEngine::TryCreateFromLanguage(&language)?, &bitmap, stop)
}

/// The engine sees no transparency. Dark text usually lies on transparent
/// black, where nothing could be read. As for a JPEG file (SC-REQ-913).
fn on_white(bgra: &mut [u8]) {
    for [colour @ .., alpha] in bgra.as_chunks_mut::<4>().0 {
        if *alpha != 255 {
            for c in colour {
                let dark = u16::from(255 - *c) * u16::from(*alpha);
                *c = 255 - ((dark + 127) / 255) as u8;
            }
            *alpha = 255;
        }
    }
}

#[cfg(test)]
#[test]
fn transparency_becomes_white_and_an_opaque_picture_stays_as_it_is() {
    let mut picture = [0, 0, 0, 0, 0, 127, 255, 128, 7, 8, 9, 255];
    on_white(&mut picture);
    assert_eq!(
        picture,
        [255, 255, 255, 255, 127, 191, 255, 255, 7, 8, 9, 255]
    );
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

fn page(result: &OcrResult) -> Result<Page, Failure> {
    let (mut page, mut last) = (Page::default(), 0);
    words(result, |line, text, at| {
        if line != last {
            page.end_line();
            last = line;
        }
        page.word(text, at).map_err(|_| Failure::Memory)
    })?;
    Ok(page)
}

/// Each word with the number of its line, in order.
/// https://learn.microsoft.com/en-us/uwp/api/windows.media.ocr.ocrword.boundingrect
pub fn words(
    result: &OcrResult,
    mut each: impl FnMut(u32, &[u16], Area) -> Result<(), Failure>,
) -> Result<(), Failure> {
    let lines = result.Lines()?;
    for line in 0..lines.Size()? {
        let words = lines.GetAt(line)?.Words()?;
        for word in 0..words.Size()? {
            let word = words.GetAt(word)?;
            let r = word.BoundingRect()?;
            let at = Area {
                left: r.X,
                top: r.Y,
                right: r.X + r.Width,
                bottom: r.Y + r.Height,
            };
            each(line, &word.Text()?, at)?;
        }
    }
    Ok(())
}
