//! A single boundary for toolbar, automatic actions and keyboard/mouse copy.
//! An unavailable target must never crop, signal success or dismiss the overlay.
use super::*;
use ft_screenshot::output::capture::Update;

#[cfg(feature = "shot-test-actions")]
mod preview;

pub(super) fn available(action: Selection) -> bool {
    matches!(action, Selection::Save | Selection::Pin)
        || (cfg!(feature = "shot-test-actions") && action != Selection::Toolbar)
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

    #[cfg(feature = "shot-test-actions")]
    fn submit(
        &mut self,
        action: Selection,
        rect: DesktopRect,
        overlay: &Overlay,
    ) -> Result<bool, Notice> {
        if overlay.fail_output.replace(false) {
            return Err(Notice::OutOfMemory);
        }
        let shot = overlay.frozen.copy_rect(rect)?;
        let errors = probe::count_errors(overlay.region.borrow().layout(), shot.rect, &shot.bgra);
        self.preview = Some(preview::Preview::prepare(action, shot, errors)?);
        Ok(true)
    }
}

impl Overlay {
    /// Run only after cancellation and display changes have been checked.
    pub(super) fn dispatch_output(
        &self,
        _output: &mut Output,
        board: &mut PinBoard,
    ) -> Result<bool, Notice> {
        let request = self.pending.take();
        let update = if let Some(button) = request {
            #[cfg(feature = "shot-test-actions")]
            if let Button::Output(action) = button {
                let Some(rect) = self.region.borrow().rect() else {
                    return Ok(false);
                };
                let result = _output.submit(action, rect, self);
                if result.is_err() {
                    self.select_bar_for(Some(rect));
                }
                return result;
            }
            if button == Button::Output(Selection::Pin) {
                let Some(rect) = self.region.borrow().rect() else {
                    return Ok(false);
                };
                // Release the region borrow before creating a native window.
                // PinBoard already reports creation errors. Only crop errors
                // need a notice from the overlay.
                let result = self
                    .frozen
                    .copy_rect(rect)
                    .map(|shot| board.create_from_shot(shot, self.topmost).is_ok());
                if result != Ok(true) {
                    self.select_bar_for(Some(rect));
                }
                return result;
            }
            let crop = |rect| self.frozen.copy_rect(rect).ok().map(|shot| shot.bgra);
            let region = self.region.borrow();
            let mut controller = self.controller.borrow_mut();
            match button {
                Button::Output(action) => {
                    controller.handle(Effect::Selected(action), &region, crop)
                }
                Button::SaveAs => controller.save_as(&region, crop),
                Button::Cancel => unreachable!("cancel is handled synchronously"),
            }
        } else if self.busy() {
            self.controller.borrow_mut().poll(crate::platform::now())
        } else {
            return Ok(false);
        };
        // No controller borrow across UI calls. Workers report their own
        // errors, while crop and startup failures need a notice here.
        match update {
            Update::Finish { notice } => {
                if let Some(n) = notice {
                    crate::report(ft_shot_core::wire::FromHelper::Notice(n));
                }
                return Ok(true);
            }
            Update::Recover { save_as, notice } => {
                self.recovery.set(save_as);
                let rect = self.region.borrow().rect();
                self.select_bar_for(rect);
                self.repaint_bar(self.toolbar.get());
                if let Some(n) = notice {
                    return Err(n);
                }
            }
            Update::Poll if request.is_some() => self.repaint_bar(self.toolbar.get()),
            _ => {}
        }
        Ok(false)
    }
}
