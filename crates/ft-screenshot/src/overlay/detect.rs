//! Marks what a click would select: the window under the cursor, or else the
//! whole monitor. Drawn into the frames like a selection, never a window.
use super::*;
use ft_shot_core::region::TopLevel;

#[derive(Default)]
pub(super) struct Detect {
    /// Where the last mouse message was, with or without a loupe.
    pub cursor: Cell<Option<Point>>,
    pub shown: Cell<Option<DesktopRect>>,
    /// The last input picked a candidate, and the toolbar followed.
    pub picked: Cell<bool>,
}

impl<F: Background> Overlay<F> {
    /// Fixed for the whole capture. Without this call the setting is off.
    pub(super) fn detect_windows(&mut self, front_to_back: &[TopLevel]) -> Result<(), Notice> {
        let region = self.region.get_mut();
        *region = Region::with_windows(region.layout().clone(), self.purpose, front_to_back)
            .map_err(|_| Notice::OutOfMemory)?;
        Ok(())
    }

    pub(super) fn candidate(&self) -> Option<DesktopRect> {
        self.region.borrow().candidate(self.detect.cursor.get()?)
    }

    /// Compare what should be marked with what is, after any message.
    pub(super) fn update_candidate(&self) {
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
