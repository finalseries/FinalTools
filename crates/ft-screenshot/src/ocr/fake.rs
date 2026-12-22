//! A stand-in that never touches the system. Only for tests and acceptance runs.
use super::engine::{Engine, Failure, Installed, Picture, Stop};
use ft_shot_core::ocr::Language;
use std::{
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    },
    time::Duration,
};

#[derive(Clone, Copy)]
pub enum Outcome {
    Text(&'static str),
    /// This many lines of twenty characters each.
    Lines(usize),
    Fail(Failure),
    /// Until asked to stop.
    Never,
    /// Not even then.
    Stuck,
}

pub struct Fake {
    /// None makes the lookup itself fail.
    pub tags: Option<&'static [&'static str]>,
    pub preferred: Option<usize>,
    pub max: u32,
    pub lookup: Duration,
    pub delay: Duration,
    pub outcome: Outcome,
    pub calls: AtomicUsize,
}

impl Default for Fake {
    fn default() -> Self {
        Self {
            tags: Some(&["en-US", "zh-Hans-CN"]),
            preferred: Some(1),
            max: 10_000,
            lookup: Duration::ZERO,
            delay: Duration::ZERO,
            outcome: Outcome::Text("Clean Room 2026\r\n离线辨识测试"),
            calls: AtomicUsize::new(0),
        }
    }
}

/// Black text on white, so no test needs a picture of the user's screen.
pub fn picture(text: &str, font_px: u32) -> Option<Picture> {
    use ft_screenshot::annotate::TextRasterizer;
    const MARGIN: usize = 24;
    let mask = crate::annotate_win::gdi_text::GdiTextRasterizer
        .rasterize(text, font_px, 4000, 4000)
        .ok()?;
    let (w, h) = (mask.width as usize, mask.height as usize);
    let (width, height) = (w + 2 * MARGIN, h + 2 * MARGIN);
    let mut bgra = vec![255; width * height * 4];
    for (i, alpha) in mask.alpha.iter().enumerate() {
        let at = ((i / w + MARGIN) * width + i % w + MARGIN) * 4;
        bgra[at..at + 3].fill(255 - alpha);
    }
    Picture::new(width as u32, height as u32, bgra)
}

pub fn blank(width: u32, height: u32) -> Option<Picture> {
    let len = width as usize * height as usize * 4;
    Picture::new(width, height, vec![255; len])
}

impl Engine for Fake {
    fn installed(&self) -> Option<Installed> {
        std::thread::sleep(self.lookup);
        let languages = self.tags?.iter().map(|tag| Language {
            tag: (*tag).into(),
            name: (*tag).into(),
        });
        Some(Installed {
            languages: languages.collect::<Vec<_>>().try_into().ok()?,
            preferred: self.preferred,
            max: self.max,
        })
    }

    fn recognize(&self, _: &str, picture: Picture, stop: &Arc<Stop>) -> Result<Vec<u16>, Failure> {
        self.calls.fetch_add(1, Ordering::Relaxed);
        drop(picture);
        std::thread::sleep(self.delay);
        match self.outcome {
            Outcome::Text(text) => Ok(text.encode_utf16().collect()),
            Outcome::Lines(n) => Ok("一二三四五六七八九十一二三四五六七八九十\r\n"
                .repeat(n)
                .encode_utf16()
                .collect()),
            Outcome::Fail(failure) => Err(failure),
            Outcome::Never => {
                stop.wait();
                Err(Failure::Failed)
            }
            Outcome::Stuck => loop {
                std::thread::park();
            },
        }
    }
}
