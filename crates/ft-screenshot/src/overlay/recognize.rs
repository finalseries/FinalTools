//! A selection made for its text (SC-REQ-805–807). The overlay asks for the
//! recognition and shows that it runs. `ocr::capture` does the rest.
use super::*;
use crate::result_window::Origin;

#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Recognition {
    #[default]
    None,
    /// The outer loop has not seen the finished selection yet.
    Asked,
    Running,
}

impl<F: Background> Overlay<F> {
    pub fn recognizing(&self) -> bool {
        self.recognition.get() != Recognition::None
    }

    pub(super) fn ask_recognition(&self) {
        self.recognition.set(Recognition::Asked);
        self.wake();
    }

    /// The button on the toolbar. The hint takes its place while it runs.
    pub(super) fn recognize(&self) {
        // The next turn looks at the desktop before anything starts.
        self.paused.set(true);
        self.ask_recognition();
        self.palette.set(false);
        self.set_bar(None);
        self.redraw(self.region.borrow().rect());
    }

    /// `finished` could not tell if this is still the user's desktop with the
    /// same screens. A recognition neither starts nor opens a result until then.
    pub fn paused(&self) -> bool {
        self.paused.get()
    }

    pub(super) fn on_input_desktop(&self) -> bool {
        #[cfg(test)]
        if self.away.get() {
            return false;
        }
        capture::input_desktop()
    }

    /// The pixels of a finished selection, once, as they would be exported:
    /// what a redaction covers is not read. Call only after `finished`, which
    /// checks for cancellation and display changes.
    pub fn take_selection(&self) -> Option<Result<capture::Shot, Notice>> {
        if self.recognition.get() != Recognition::Asked {
            return None;
        }
        self.recognition.set(Recognition::Running);
        let rect = self.region.borrow().rect()?;
        Some(self.flatten(rect))
    }

    /// Whether nothing but the text was wanted.
    pub fn only_text(&self) -> bool {
        self.purpose == Purpose::Ocr
    }

    /// For another try (SC-EDGE-802, 804, 805): back to no selection, or to
    /// the toolbar with everything as it was.
    pub fn start_over(&self) {
        self.recognition.set(Recognition::None);
        let old = self.region.borrow().rect();
        if !self.only_text() {
            self.redraw(old);
            self.select_bar_for(old);
            return;
        }
        self.region.borrow_mut().reset();
        self.redraw(old);
    }

    /// The result takes the focus over from this overlay. Closing the overlay
    /// then leaves the foreground alone.
    pub fn origin(&self) -> Origin {
        let region = self.region.borrow();
        let r = region.rect().unwrap_or(region.layout().bounds());
        Origin {
            center: Point {
                x: r.left.midpoint(r.right),
                y: r.top.midpoint(r.bottom),
            },
            from: self.front(),
            back: self.trigger,
        }
    }
}
