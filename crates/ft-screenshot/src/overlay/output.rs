//! A single boundary for toolbar, automatic actions and keyboard/mouse copy.
//! An unavailable target must never crop, signal success or dismiss the overlay.
use super::*;
use ft_screenshot::output::capture::Update;
use ft_shot_core::wire::FromHelper;

#[cfg(feature = "shot-test-actions")]
mod preview;

pub(super) fn available(action: Selection) -> bool {
    action != Selection::Toolbar
}

/// Wakes the outer pump for the next copy attempt, one shot at a time.
pub(super) const TIMER: usize = 2;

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
        overlay: &Overlay<impl Background>,
    ) -> Result<bool, Notice> {
        if overlay.fail_output.replace(false) {
            return Err(Notice::OutOfMemory);
        }
        let shot = overlay.flatten(rect)?;
        // Coordinate validation applies to the original pattern. Marks deliberately
        // change it, so compare the annotated output to an independent replay.
        let errors = if overlay.annotate.borrow().active_count() > 0 {
            let base = overlay.frozen.copy_rect(rect)?;
            let replay = ft_screenshot::annotate::compose(
                rect.width() as u32,
                rect.height() as u32,
                &base.bgra,
                overlay.annotate.borrow().active_marks(),
                None,
                &crate::annotate_win::gdi_text::GdiTextRasterizer,
            )?;
            replay
                .as_chunks::<4>()
                .0
                .iter()
                .zip(shot.bgra.as_chunks::<4>().0)
                .filter(|(a, b)| a != b)
                .count() as isize
        } else {
            probe::count_errors(overlay.region.borrow().layout(), shot.rect, &shot.bgra)
        };
        self.preview = Some(preview::Preview::prepare(action, shot, errors)?);
        Ok(true)
    }
}

impl<F: Background> Overlay<F> {
    pub(super) fn flatten(&self, rect: DesktopRect) -> Result<capture::Shot, Notice> {
        self.canvas
            .borrow_mut()
            .flatten(rect, &self.annotate.borrow(), |r| self.frozen.copy_rect(r))
    }

    pub(super) fn recover(&self, save_as: bool) {
        self.recovery.set(save_as);
        let rect = self.region.borrow().rect();
        self.select_bar_for(rect);
        self.repaint_bar(self.toolbar.get());
    }

    // https://learn.microsoft.com/windows/win32/api/winuser/nf-winuser-settimer
    fn wake_for_copy(&self) {
        unsafe {
            SetTimer(Some(self.primary), TIMER, USER_TIMER_MINIMUM, None);
        }
    }

    /// A save tells of itself.
    pub(super) fn copied(&self, notice: Option<&Notice>) -> Option<FromHelper> {
        let number = (notice == Some(&Notice::Copied)).then(|| (self.number)());
        Some(crate::made::copied(&self.taken(), number??))
    }

    /// Run only after cancellation and display changes have been checked.
    pub(super) fn dispatch_output(
        &self,
        _output: &mut Output,
        board: &mut PinBoard,
    ) -> Result<bool, Notice> {
        let request = self.pending.take();
        let update = if let Some(button) = request {
            // Committing the text editor can fail to redraw after queue().
            if self.refresh_stale_view() {
                return self.render_error.take().map_or(Ok(false), Err);
            }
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
                let result = self.flatten(rect).map(|shot| {
                    board
                        .create_from_shot(shot, self.taken(), self.topmost)
                        .is_ok()
                });
                if result != Ok(true) {
                    self.select_bar_for(Some(rect));
                }
                return result;
            }
            let crop = |rect| self.flatten(rect).ok().map(|shot| shot.bgra);
            let region = self.region.borrow();
            let mut controller = self.controller.borrow_mut();
            match button {
                Button::Output(action) => {
                    controller.handle(Effect::Selected(action), &region, crop)
                }
                Button::SaveAs => controller.save_as(&region, crop),
                _ => unreachable!("only output requests reach the controller"),
            }
        } else if self.controller.borrow().busy() {
            self.controller.borrow_mut().poll(crate::platform::now())
        } else {
            return Ok(false);
        };
        // No controller borrow across UI calls. Workers report their own
        // errors, while crop and startup failures need a notice here.
        match update {
            Update::Finish { notice } => {
                let made = self.copied(notice.as_ref());
                let notice = notice.map(FromHelper::Notice);
                notice.into_iter().chain(made).for_each(crate::report);
                return Ok(true);
            }
            Update::Recover { save_as, notice } => {
                self.recover(save_as);
                if let Some(n) = notice {
                    return Err(n);
                }
            }
            Update::Poll if request.is_some() => {
                self.repaint_bar(self.toolbar.get());
                // A save worker wakes the pump by itself.
                if request == Some(Button::Output(Selection::Copy)) {
                    self.wake_for_copy();
                }
            }
            Update::RetryAt(_) => self.wake_for_copy(),
            _ => {}
        }
        Ok(false)
    }
}
