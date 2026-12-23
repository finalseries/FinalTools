//! "识别文字" in the menu of a pin (SC-REQ-808, 809). Owns the running
//! recognitions, their hints and the results, also those of `capture`.
use super::{
    engine::{Engine, Picture},
    hint::{Hint, Place},
    recognizer::{Ready, Recognizer},
};
use crate::{
    pin_window::{MenuProvider, Original, PinBoard},
    result_window::{Commit, Origin, Results},
};
use ft_screenshot::pin::PinImage;
use ft_shot_core::{
    notice::Notice,
    ocr::Source,
    pin::{MenuExtension, PinId},
    region::Point,
    wire::State,
};
use std::{cell::RefCell, rc::Rc, sync::Arc};
use windows::Win32::{
    Foundation::HWND,
    UI::WindowsAndMessaging::{GetForegroundWindow, MSG},
};

/// Shared with the menu, which the board owns.
#[derive(Default)]
struct Menu {
    asked: RefCell<Vec<PinId>>,
    /// Every pin that is being recognised, with its hint.
    running: RefCell<Vec<(PinId, Hint)>>,
}

impl Menu {
    fn running(&self, id: PinId) -> bool {
        self.running.borrow().iter().any(|(pin, _)| *pin == id)
    }
}

impl MenuProvider for Rc<Menu> {
    fn items(&self, id: PinId) -> &'static [MenuExtension] {
        const fn item(enabled: bool) -> [MenuExtension; 1] {
            [MenuExtension {
                id: 1,
                label: "识别文字",
                enabled,
            }]
        }
        static READY: [MenuExtension; 1] = item(true);
        static BUSY: [MenuExtension; 1] = item(false);
        if self.running(id) {
            &BUSY
        } else {
            &READY
        }
    }

    fn selected(&mut self, id: PinId, _: u32) {
        self.asked.borrow_mut().push(id);
    }
}

type Outcome = Result<Vec<u16>, Notice>;

/// Both ways to a recognition, from a pin and from a capture.
pub struct Entries {
    pub(super) recognizer: Recognizer,
    pub(super) results: Results,
    menu: Rc<Menu>,
    ended: Vec<(PinId, Outcome)>,
    /// Checked at the start of a capture, for every selection in it.
    pub(super) ready: Option<Ready>,
    pub(super) captured: Option<Outcome>,
    /// The selection that is being read, for its result.
    pub(super) reading: Option<PinImage>,
}

impl Entries {
    /// `control` receives a message whenever `poll` has something to do.
    pub fn new(engine: Arc<dyn Engine>, commit: Commit, control: HWND) -> Self {
        Self {
            recognizer: Recognizer::new(engine, crate::now, super::wake(control)),
            results: Results::new(commit),
            menu: Rc::default(),
            ended: Vec::new(),
            ready: None,
            captured: None,
            reading: None,
        }
    }

    /// For `PinBoard::set_menu_provider`.
    pub fn provider(&self) -> Box<dyn MenuProvider> {
        Box::new(self.menu.clone())
    }

    /// Call before translating a message. True if a prompt used it.
    pub fn prompt_message(&self, msg: &MSG) -> bool {
        self.results.prompt_message(msg)
    }

    /// `poll` does this too. Call it as soon as the pins were hidden for a
    /// capture, so that no hint is left in the picture.
    pub fn follow(&self, board: &PinBoard) {
        for (id, hint) in &*self.menu.running.borrow() {
            if let Some(place) = board.place(*id) {
                // One that stayed behind still works, and the next call tries again.
                let _ = hint.follow(&place);
            }
        }
    }

    /// Sorts what has ended by its entry.
    pub(super) fn collect(&mut self, now: u64) {
        while let Some((source, result)) = self.recognizer.poll(now) {
            match source {
                Source::Capture => self.captured = Some(result),
                Source::Pin(id) => self.ended.push((id, result)),
            }
        }
    }

    /// Call after every dispatch. True while a copy waits for the clipboard.
    pub fn poll(
        &mut self,
        board: &PinBoard,
        language: Option<&str>,
        now: u64,
        notify: &mut dyn FnMut(Notice),
    ) -> bool {
        // Before the results: neither a closed pin nor a cancelled hint may
        // still open one.
        let unwanted =
            |(id, hint): &(PinId, Hint)| (hint.cancelled() || !board.contains(*id)).then_some(*id);
        let ids: Vec<_> = (self.menu.running.borrow().iter())
            .filter_map(unwanted)
            .collect();
        for id in ids {
            self.recognizer.cancel(Source::Pin(id));
            self.ended.retain(|(pin, _)| *pin != id);
            self.end(board, id);
        }
        for id in self.menu.asked.take() {
            if let Err(notice) = self.start(board, id, language, notify) {
                notify(notice);
            }
        }
        self.collect(now);
        for (id, result) in std::mem::take(&mut self.ended) {
            self.end(board, id);
            let Some(pin) = board.place(id) else { continue };
            let image = |(bgra, w, h, _): Original| PinImage::from_arc(w, h, bgra);
            let image = board.pin_image(id).ok_or(Notice::OcrFailed).and_then(image);
            if let Err(notice) = result.and_then(|text| self.open(text, image?, &pin)) {
                notify(notice);
            }
        }
        self.follow(board);
        self.results.poll(now, notify)
    }

    fn start(
        &mut self,
        board: &PinBoard,
        id: PinId,
        language: Option<&str>,
        notify: &mut dyn FnMut(Notice),
    ) -> Result<(), Notice> {
        // SC-EDGE-808
        if self.menu.running(id) {
            return Ok(());
        }
        let (Some(pin), Some((bgra, width, height, _))) = (board.place(id), board.pin_image(id))
        else {
            return Ok(());
        };
        let Some(ready) = self.recognizer.prepare(language, notify) else {
            return Ok(());
        };
        let picture = Picture::new(width, height, bgra).ok_or(Notice::OcrFailed)?;
        self.menu
            .running
            .borrow_mut()
            .try_reserve(1)
            .map_err(|_| Notice::OutOfMemory)?;
        let hint = Hint::new(pin.window)?;
        let source = Source::Pin(id);
        // A refusal, such as for the size, leaves nothing to be seen.
        if !(self.recognizer).start(source, ready, picture, crate::now())? {
            return Ok(());
        }
        if let Err(notice) = hint.follow(&pin) {
            self.recognizer.cancel(source);
            return Err(notice);
        }
        self.menu.running.borrow_mut().push((id, hint));
        board.refresh_menu(id);
        Ok(())
    }

    /// Takes the hint away and enables the menu item again.
    fn end(&self, board: &PinBoard, id: PinId) {
        let mut running = self.menu.running.borrow_mut();
        let at = running.iter().position(|(pin, _)| *pin == id);
        let ended = at.map(|at| running.remove(at));
        // The window goes only after the borrow.
        drop(running);
        drop(ended);
        board.refresh_menu(id);
    }

    fn open(&mut self, text: Vec<u16>, image: PinImage, pin: &Place) -> Result<(), Notice> {
        let r = pin.content;
        let origin = Origin {
            center: Point {
                x: r.left.midpoint(r.right),
                y: r.top.midpoint(r.bottom),
            },
            from: pin.window,
            back: unsafe { GetForegroundWindow() },
        };
        self.results.open(text, image, &origin)
    }

    pub fn merge_state(&self, mut state: State) -> State {
        state.recognizing |= self.recognizer.active();
        self.results.merge_state(state)
    }

    #[cfg(test)]
    pub(super) fn hint(&self, id: PinId) -> Option<HWND> {
        let running = self.menu.running.borrow();
        let (_, hint) = running.iter().find(|(pin, _)| *pin == id)?;
        Some(hint.hwnd())
    }
}
