//! A single boundary for toolbar, automatic actions and keyboard/mouse copy.
//! Production adapters are installed in O5b and P4. An unavailable target
//! must never allocate a crop, signal success or dismiss the overlay.
use super::*;

#[cfg(feature = "shot-test-actions")]
mod preview;

pub(super) fn available(action: Selection) -> bool {
    cfg!(feature = "shot-test-actions") && !matches!(action, Selection::Toolbar)
}

#[derive(Default)]
pub(crate) struct Output {
    #[cfg(feature = "shot-test-actions")]
    preview: Option<Rc<preview::Preview>>,
}

impl Output {
    pub fn merge_state(&self, state: State) -> State {
        #[cfg(feature = "shot-test-actions")]
        if self.preview.is_some() {
            return State {
                results: state.results + 1,
                ..state
            };
        }
        state
    }

    pub fn reset(&mut self) {
        #[cfg(feature = "shot-test-actions")]
        {
            self.preview = None;
        }
    }

    pub fn after_dispatch(&mut self) {
        #[cfg(feature = "shot-test-actions")]
        if let Some(p) = &self.preview {
            if p.closed.get() {
                self.reset();
            } else if !p.shown.replace(true) {
                p.show();
            }
        }
    }

    fn submit(
        &mut self,
        action: Selection,
        shot: capture::Shot,
        overlay: &Overlay,
    ) -> Result<bool, Notice> {
        #[cfg(feature = "shot-test-actions")]
        {
            let errors =
                probe::count_errors(overlay.region.borrow().layout(), shot.rect, &shot.bgra);
            self.preview = Some(preview::Preview::prepare(action, shot, errors)?);
            Ok(true)
        }
        #[cfg(not(feature = "shot-test-actions"))]
        {
            let _ = (action, shot, overlay);
            Ok(false)
        }
    }
}

impl Overlay {
    /// Run only after cancellation and display changes have been checked.
    pub fn dispatch_output(&self, output: &mut Output) -> Result<bool, Notice> {
        let Some((action, rect)) = self.pending.take() else {
            return Ok(false);
        };
        let crop = || {
            #[cfg(feature = "shot-test-actions")]
            if self.fail_output.replace(false) {
                return Err(Notice::OutOfMemory);
            }
            self.frozen.copy_rect(rect)
        };
        let result = crop().and_then(|shot| output.submit(action, shot, self));
        if result.is_err() {
            self.select_bar_for(Some(rect));
        }
        result
    }
}
