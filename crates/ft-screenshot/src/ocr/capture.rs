//! "文字识别" from the hotkey or the launcher: the text of a selection
//! (SC-REQ-804–807, SC-EDGE-801–805, 809).
use super::{engine::Picture, pins::Entries};
use crate::{
    capture::Shot,
    overlay::{Background, Overlay},
};
use ft_screenshot::pin::PinImage;
use ft_shot_core::{notice::Notice, ocr::Source};

impl Entries {
    /// Call before anything on the desktop changes. False after a notice that
    /// says why there is nothing to capture for.
    pub fn begin_capture(&mut self, notify: &mut dyn FnMut(Notice)) -> bool {
        self.prepare(notify);
        self.ready.is_some()
    }

    fn prepare(&mut self, notify: &mut dyn FnMut(Notice)) {
        let language = self.prefs().language;
        self.ready = self.recognizer.prepare(language.as_deref(), notify);
    }

    /// Call after `Overlay::finished` left the overlay open, unless it is
    /// paused. The answer means the same as there.
    pub fn capture<F: Background>(
        &mut self,
        overlay: &Overlay<F>,
        now: u64,
        notify: &mut dyn FnMut(Notice),
    ) -> Result<bool, Notice> {
        if !overlay.recognizing() {
            // Also after a cancelled one, from which the overlay goes on.
            self.recognizer.cancel(Source::Capture);
            self.captured = None;
            self.reading = None;
            return Ok(false);
        }
        let selection = overlay.take_selection();
        if selection.is_some() && self.ready.is_none() {
            // An ordinary capture does not need a language before this.
            self.prepare(notify);
            if self.ready.is_none() {
                overlay.start_over();
                return Ok(false);
            }
        }
        let started = selection.map_or(Ok(()), |shot| self.start_capture(shot?, now));
        self.collect(now);
        let ended = match (started, self.captured.take()) {
            (Err(notice), _) => Err(notice),
            (Ok(()), None) => return Ok(false),
            (Ok(()), Some(Err(Notice::OcrNoText))) if overlay.only_text() => {
                return Err(Notice::OcrNoText)
            }
            // The window is there before the overlay goes. If there is none,
            // the overlay stays for another try.
            (Ok(()), Some(result)) => result.and_then(|read| {
                let image = self.reading.take().ok_or(Notice::OcrFailed)?;
                self.results.open(read, image, &overlay.origin())
            }),
        };
        if let Err(notice) = ended {
            overlay.start_over();
            notify(notice);
            return Ok(false);
        }
        Ok(true)
    }

    fn start_capture(&mut self, shot: Shot, now: u64) -> Result<(), Notice> {
        let ready = self.ready.clone().ok_or(Notice::OcrFailed)?;
        let (width, height) = (shot.rect.width() as u32, shot.rect.height() as u32);
        // The result shows the same pixels beside the text.
        let image = PinImage::from_vec(width, height, shot.bgra)?;
        let picture = Picture::new(width, height, image.clone_bgra()).ok_or(Notice::OcrFailed)?;
        let started = self
            .recognizer
            .start(Source::Capture, ready, picture, now)?;
        self.reading = Some(image);
        started.then_some(()).ok_or(Notice::OcrFailed)
    }

    /// Call once the overlay is closed, for whatever reason.
    pub fn end_capture(&mut self) {
        self.recognizer.cancel(Source::Capture);
        self.ready = None;
        self.captured = None;
        self.reading = None;
    }
}
