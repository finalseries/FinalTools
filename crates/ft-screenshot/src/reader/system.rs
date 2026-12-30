//! The engine, the decoders and the shell of Windows.
use super::{
    file, film,
    parts::{Line, Part, Word},
    picture,
    read::{self, Grey},
    shrink::{fit, Shrink},
    Eyes, Image, Stops,
};
use crate::ocr::{self, winrt, Runtime};
use ft_shot_core::source::Pixels;
use ft_shots_core::wire::{Language, Source, PICTURE_MOST, THUMB_MOST};
use windows::{
    Media::Ocr::OcrEngine,
    Win32::System::Threading::{
        GetCurrentProcess, ProcessMemoryPriority, SetPriorityClass, SetProcessInformation,
        IDLE_PRIORITY_CLASS, MEMORY_PRIORITY_INFORMATION, MEMORY_PRIORITY_NORMAL,
        MEMORY_PRIORITY_VERY_LOW, NORMAL_PRIORITY_CLASS,
    },
};

/// Parts of a long picture at once, or it would take too long (REQ-1529).
const HANDS: usize = 2;

pub struct Windows;

impl Eyes for Windows {
    fn languages(&self) -> Option<Vec<Language>> {
        let list = ocr::languages()?;
        let language = |l: &ft_shot_core::ocr::Language| Language {
            tag: l.tag.clone(),
            name: l.name.clone(),
        };
        Some(list.iter().map(language).collect())
    }

    fn read(&self, source: &Source, language: &str, stops: &Stops) -> Option<String> {
        if is_film(source) {
            return None;
        }
        let _runtime = Runtime::enter().ok()?;
        let engine = Ocr {
            language,
            // https://learn.microsoft.com/en-us/uwp/api/windows.media.ocr.ocrengine.maximagedimension
            side: OcrEngine::MaxImageDimension().ok()?,
        };
        let grey = Grey::of(picture::open(source, true)?, stops)?;
        read::text(grey, &engine, stops, read::ENOUGH)
    }

    fn thumb(&self, source: &Source, width: u32, height: u32) -> Option<Image> {
        let _runtime = Runtime::enter().ok()?;
        let within = (width.min(THUMB_MOST), height.min(THUMB_MOST));
        if let (true, Source::File { path }) = (is_film(source), source) {
            let path = file::path(path);
            return file::is_here(&file::Drive, &path)
                .then(|| film::frame(&path, within.0, within.1))?;
        }
        let picture = picture::open(source, false)?;
        let (from, turn) = (picture.size(), picture.turn);
        let swapped = |(w, h): (u32, u32)| if turn.swaps_sides() { (h, w) } else { (w, h) };
        let to = swapped(fit(swapped(from), within)?);
        let mut shrink = Shrink::new(from, to);
        picture.rows(&mut |bgra| {
            shrink.rows(bgra);
            Some(())
        })?;
        let small = Pixels::new(to.0, to.1, shrink.finish()?, false).ok()?;
        Some(image(small.upright(turn).ok()?))
    }

    fn picture(&self, source: &Source) -> Option<Image> {
        if is_film(source) {
            return None;
        }
        let _runtime = Runtime::enter().ok()?;
        let picture = picture::open(source, false)?;
        let ((width, height), turn) = (picture.size(), picture.turn);
        if u64::from(width) * u64::from(height) * 4 > PICTURE_MOST {
            return None;
        }
        let whole = Pixels::new(width, height, picture.whole()?, false).ok()?;
        Some(image(whole.upright(turn).ok()?))
    }

    /// Of the whole process, because the engine works on threads of its own.
    /// What someone waits for does not give way (PERF-1501).
    /// https://learn.microsoft.com/en-us/windows/win32/api/processthreadsapi/nf-processthreadsapi-setprocessinformation
    fn give_way(&self, on: bool) {
        let (class, memory) = match on {
            true => (IDLE_PRIORITY_CLASS, MEMORY_PRIORITY_VERY_LOW),
            false => (NORMAL_PRIORITY_CLASS, MEMORY_PRIORITY_NORMAL),
        };
        let info = MEMORY_PRIORITY_INFORMATION {
            MemoryPriority: memory,
        };
        // SAFETY: only this process is changed, and the structure outlives the
        // call that reads it. Without them the work is done all the same.
        unsafe {
            let process = GetCurrentProcess();
            let _ = SetPriorityClass(process, class);
            let _ = SetProcessInformation(
                process,
                ProcessMemoryPriority,
                (&raw const info).cast(),
                size_of_val(&info) as u32,
            );
        }
    }
}

fn image(pixels: Pixels) -> Image {
    Image {
        width: pixels.width(),
        height: pixels.height(),
        bgra: pixels.into_bgra(),
    }
}

fn is_film(source: &Source) -> bool {
    matches!(source, Source::File { path } if film::is_film(&file::path(path)))
}

struct Ocr<'a> {
    language: &'a str,
    side: u32,
}

impl read::Engine for Ocr<'_> {
    fn side(&self) -> u32 {
        self.side
    }

    fn hands(&self) -> usize {
        HANDS
    }

    fn lines(&self, grey: &Grey, part: Part, scale: u32, stops: &Stops) -> Option<Vec<Line>> {
        let _runtime = Runtime::enter().ok()?;
        let (width, height) = (part.width * scale, part.height * scale);
        let stop = stops.one();
        let result = winrt::recognize_grey(
            self.language,
            (width, height),
            |light| grey.enlarge(part, scale as usize, light),
            &stop,
        )
        .ok()?;
        let mut lines: Vec<Line> = Vec::new();
        let mut last = None;
        winrt::words(&result, |line, text, at| {
            let word = Word {
                text: text.to_vec(),
                at,
            };
            match lines.last_mut() {
                Some(open) if last == Some(line) => open.push(word),
                _ => lines.push(vec![word]),
            }
            last = Some(line);
            Ok(())
        })
        .ok()?;
        Some(lines)
    }
}
