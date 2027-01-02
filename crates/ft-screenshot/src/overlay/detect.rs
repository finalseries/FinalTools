//! Marks what a click would select: the smallest box or control under the cursor, the
//! window, or the whole monitor. Drawn into the frames like a selection, never
//! a window.
use super::*;
use crate::capture::controls::Reading;
use ft_shot_core::region::TopLevel;

#[derive(Default)]
pub(super) struct Detect {
    /// Where the last mouse message was, with or without a loupe.
    pub cursor: Cell<Option<Point>>,
    pub shown: Cell<Option<DesktopRect>>,
    /// The last input picked a candidate, and the toolbar followed.
    pub picked: Cell<bool>,
    /// Monitors that have not been searched for boxes yet.
    pub unread: Cell<usize>,
    boxes: RefCell<Vec<DesktopRect>>,
    /// None if the controls of other programs are not wanted.
    pub controls: Option<Reading>,
}

impl<F: Background> Overlay<F> {
    /// Fixed for the whole capture. Without this call the setting is off.
    pub(super) fn detect_windows(&mut self, front_to_back: &[TopLevel]) -> Result<(), Notice> {
        let region = self.region.get_mut();
        *region = Region::with_windows(region.layout().clone(), self.purpose, front_to_back)
            .map_err(|_| Notice::OutOfMemory)?;
        Ok(())
    }

    /// Boxes in the picture of one more monitor: buttons, fields, pictures.
    /// Only the frozen pixels are looked at, never the other programs. The
    /// overlay is on screen by now, so this delays nothing that is seen.
    pub(super) fn read_boxes(&self) {
        let Some(at) = self.detect.unread.get().checked_sub(1) else {
            return;
        };
        self.detect.unread.set(at);
        let region = self.region.borrow();
        if !region.detects() || region.rect().is_some() {
            self.detect.unread.set(0);
            return;
        }
        let Some((rect, pixels)) = self.frozen.screens().nth(at) else {
            return;
        };
        let dpi = region.layout().monitors()[at].dpi;
        drop(region);
        // Without them the windows are still found.
        if let Ok(found) = ft_shot_core::region::boxes(rect, pixels, dpi) {
            let mut boxes = self.detect.boxes.borrow_mut();
            boxes.extend(found);
            self.region.borrow_mut().set_boxes(boxes.clone());
        }
        self.wake();
    }

    /// What other programs have told about their controls since the last look.
    pub(super) fn take_controls(&self) {
        let Some(reading) = &self.detect.controls else {
            return;
        };
        let mut region = self.region.borrow_mut();
        for (window, told) in reading.take() {
            region.set_controls(window, &told);
        }
        if region.rect().is_some() && !region.dragging() {
            reading.stop();
        }
    }

    pub(super) fn candidate(&self) -> Option<DesktopRect> {
        self.region.borrow().candidate(self.detect.cursor.get()?)
    }

    /// Compare what should be marked with what is, after any message.
    pub(super) fn update_candidate(&self) {
        if let Some(at) = self.detect.cursor.get() {
            self.region.borrow_mut().hover(at);
        }
        if self.candidate() != self.detect.shown.get() {
            self.redraw(self.region.borrow().rect());
        }
    }

    /// The second click right after a pick. The toolbar may have appeared
    /// under the cursor by then, but it was not there for the first click.
    pub(super) fn double_click(&self) -> bool {
        let picked = self.detect.picked.take();
        let rect = self.region.borrow().rect().filter(|_| picked);
        if let Some(r) = rect {
            // Any point inside will do. The cursor may be just outside.
            let (x, y) = (r.left, r.top);
            self.canvas_input(Input::DoubleClick(Point { x, y }));
        }
        rect.is_some()
    }
}
