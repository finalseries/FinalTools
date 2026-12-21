//! Native windows are opened and destroyed after dispatch. Window procedures
//! only change the model or enqueue a request for the outer pump.
use super::*;
use crate::annotate_win::{
    color_picker::ColorPickerResult,
    text_edit::{Event, FinishReason},
};
use ft_shot_core::watch::Choice;

impl<F: Background> Overlay<F> {
    pub fn prefs(&self) -> AnnotatePrefs {
        self.annotate.borrow().prefs()
    }

    pub fn confirm_hwnd(&self) -> Option<HWND> {
        self.confirm.borrow().as_ref().map(DiscardConfirm::hwnd)
    }

    pub(super) fn dialog_open(&self) -> bool {
        self.confirm_requested.get()
            || self.confirm_hwnd().is_some()
            || self.picker.borrow().is_some()
            || crate::save::dialog_open()
    }

    // Consumed by the acceptance probe and the forthcoming loupe.
    #[cfg_attr(not(feature = "shot-test-actions"), allow(dead_code))]
    pub fn allows_loupe(&self) -> bool {
        self.region.borrow().aiming(self.annotate.borrow().marks()) && !self.dialog_open()
    }

    pub(super) fn enabled(&self, button: Button) -> bool {
        if self.dialog_open() || !button.active(self.busy()) {
            return false;
        }
        let session = self.annotate.borrow();
        let editing = session.text_editor().is_some_and(|e| e.has_nonempty_text());
        match button {
            Button::Undo => editing || session.can_undo(),
            Button::Redo => !editing && session.can_redo(),
            _ => true,
        }
    }

    pub(super) fn history(&self, button: Button) {
        let changed = match button {
            Button::Undo => self.annotate.borrow_mut().undo(),
            Button::Redo => self.annotate.borrow_mut().redo(),
            _ => return,
        };
        if changed {
            self.redraw(self.region.borrow().rect());
        }
    }

    pub(super) fn cancel(&self) {
        if self.dialog_open() {
            return;
        }
        if self.annotate.borrow().marks().text_editing {
            self.finish_edit.set(true);
            self.queue(Button::Cancel);
        } else {
            self.input(Input::Cancel);
        }
    }

    pub(super) fn tool_input(&self, input: Input) -> bool {
        let Some(rect) = self.region.borrow().rect() else {
            return false;
        };
        let mut session = self.annotate.borrow_mut();
        if self.purpose == Purpose::Ocr || !session.marks().tool_selected {
            return false;
        }
        let local = |p| {
            let Point { x, y } = rect.local(p);
            LocalPoint { x, y }
        };
        let shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
        let release = match input {
            Input::Down(p) | Input::DoubleClick(p) => {
                if session.text_editor().is_some() {
                    self.finish_edit.set(true);
                } else {
                    session.pointer_down(
                        local(p),
                        (rect.width() as u32, rect.height() as u32),
                        shift,
                    );
                }
                session.draft().is_none()
            }
            Input::Move(p) if session.draft().is_some() => {
                session.pointer_move(local(p), shift);
                false
            }
            Input::Up(p) if session.draft().is_some() => {
                session.pointer_up(local(p), shift);
                true
            }
            Input::CaptureLost if session.draft().is_some() => {
                session.cancel_drag();
                true
            }
            Input::Move(_) | Input::Up(_) | Input::CaptureLost => return true,
            _ => return false,
        };
        drop(session);
        if release {
            self.release();
        }
        self.redraw(Some(rect));
        true
    }

    fn focus(&self) {
        unsafe {
            let _ = SetForegroundWindow(self.primary);
        }
    }

    fn sync_editor(&self) -> Result<(), Notice> {
        let finish = self.finish_edit.replace(false) || self.pending.get().is_some();
        let editor = self.editor.take();
        if let Some(mut editor) = editor {
            let mut reason = finish.then_some(FinishReason::Commit);
            {
                let text = (!editor.is_composing() && editor.text_changed()).then(|| editor.text());
                let mut session = self.annotate.borrow_mut();
                if editor.is_composing() {
                    session.ime_start_composition();
                } else {
                    session.ime_end_composition();
                }
                while let Some(event) = editor.take_event() {
                    match event {
                        Event::Finish(why) => reason = Some(why),
                        Event::Key(key) => {
                            session.key(key);
                        }
                    }
                }
                if let Some(text) = text {
                    session.set_text(text);
                    self.repaint_bar(self.toolbar.get());
                }
            }
            if let Some(reason) = reason {
                let text = editor.finish_and_read();
                drop(editor);
                {
                    let mut session = self.annotate.borrow_mut();
                    session.ime_end_composition();
                    session.set_text(text);
                    session.commit_text_edit();
                }
                self.redraw(self.region.borrow().rect());
                if reason == FinishReason::Commit {
                    self.focus();
                }
            } else {
                self.editor.replace(Some(editor));
            }
        } else {
            let params = self
                .annotate
                .borrow()
                .text_editor()
                .map(|e| (e.origin, e.color, e.font_px));
            let rect = self.region.borrow().rect();
            if let (Some((origin, color, px)), Some(rect)) = (params, rect) {
                match TextEdit::open(self.primary, rect, origin, color, px) {
                    Ok(editor) => {
                        self.editor.replace(Some(editor));
                    }
                    Err(e) => {
                        self.annotate.borrow_mut().commit_text_edit();
                        return Err(e);
                    }
                }
            }
        }
        Ok(())
    }

    pub(super) fn after_input(&self, colors: &mut [u32; 16]) -> Result<(), Notice> {
        self.sync_editor()?;
        let choice = self
            .confirm
            .borrow()
            .as_ref()
            .and_then(DiscardConfirm::choice);
        if let Some(choice) = choice {
            self.confirm.take();
            if choice == Choice::Confirm {
                self.close.set(true);
            } else {
                self.focus();
                self.repaint_bar(self.toolbar.get());
            }
            return Ok(());
        }
        let picked = self
            .picker
            .borrow()
            .as_ref()
            .and_then(ColorPickerJob::try_finish);
        if let Some(result) = picked {
            self.picker.take();
            *colors = match result {
                ColorPickerResult::Picked {
                    color,
                    custom_colors,
                } => {
                    self.annotate.borrow_mut().set_color(color);
                    custom_colors
                }
                ColorPickerResult::Cancelled { custom_colors } => custom_colors,
            };
            self.focus();
            self.repaint_bar(self.toolbar.get());
        }
        if let Some(button) = self.pending.take() {
            match button {
                Button::Output(_) | Button::SaveAs => self.pending.set(Some(button)),
                Button::Cancel => self.input(Input::Cancel),
                Button::Tool(tool) => {
                    self.annotate.borrow_mut().select_tool(tool);
                    self.refresh_stale_view();
                }
                Button::Undo | Button::Redo => self.history(button),
                Button::Weight(weight) => self.annotate.borrow_mut().set_thickness(weight),
                Button::Swatch(color) => self.annotate.borrow_mut().set_color(color),
                Button::More => {
                    let picker = ColorPickerJob::open(self.primary, self.prefs().color, *colors)?;
                    self.picker.replace(Some(picker));
                }
                Button::Current => (),
            }
            self.repaint_bar(self.toolbar.get());
        }
        if self.confirm_requested.replace(false) {
            let displays = enumerate_displays()?;
            let work = cursor()
                .and_then(|at| displays.monitors().iter().find(|m| m.monitor.contains(at)))
                .map_or(displays.primary_work(), |m| m.work);
            let dialog = DiscardConfirm::open(self.primary, work)?;
            self.confirm.replace(Some(dialog));
            self.repaint_bar(self.toolbar.get());
        }
        Ok(())
    }
}
