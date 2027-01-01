//! Native windows are opened and destroyed after dispatch. Window procedures
//! only change the model or enqueue a request for the outer pump.
use super::*;
use crate::annotate_win::{
    color_picker::ColorPickerResult,
    text_edit::{Event, FinishReason},
};
use ft_shot_core::{
    annotate::{Color, Thickness},
    watch::Choice,
};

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

    pub(super) fn enabled(&self, button: Button) -> bool {
        if self.dialog_open() || !button.active(self.busy()) {
            return false;
        }
        let session = self.annotate.borrow();
        let editing = session.text_editor().is_some_and(|e| e.has_nonempty_text());
        match button {
            Button::Undo => editing || session.can_undo(),
            Button::Redo => !editing && session.can_redo(),
            // The page moves on below the marks, so there can be none.
            Button::Scroll => {
                let region = self.region.borrow();
                let fits = |r| crate::scroll::possible(region.layout(), r);
                !editing && session.active_count() == 0 && region.rect().is_some_and(fits)
            }
            // The marks go along, if they can (SC-REQ-1101, SC-EDGE-1113).
            Button::Record => {
                let none = !editing && session.active_count() == 0;
                (none || crate::scroll::can_leave_out()) && self.region.borrow().rect().is_some()
            }
            Button::LayerUp => session.can_reorder(true),
            Button::LayerDown => session.can_reorder(false),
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

    /// The right button: a step back from the palette, else out of here.
    pub(super) fn dismiss(&self) {
        if self.close_palette() {
            return;
        }
        if self.pressed.take().is_some() {
            self.annotate.borrow_mut().end_change();
            self.release();
        }
        self.cancel();
    }

    /// True if it was open.
    pub(super) fn close_palette(&self) -> bool {
        let open = self.palette.replace(false);
        self.sync_bar();
        open
    }

    /// The second row, the palette and the highlight follow from the state.
    pub(super) fn sync_bar(&self) {
        let Some(mut bar) = self.toolbar.get() else {
            self.palette.set(false);
            return;
        };
        let session = self.annotate.borrow();
        let style = session.style();
        if style.is_none_or(|s| s.color.is_none()) {
            self.palette.set(false);
        }
        bar.sub = style.map(|s| toolbar::Sub {
            mask: s.mask,
            layer: session.selected().is_some(),
        });
        bar.palette = self.palette.get();
        self.set_bar(Some(bar));
    }

    pub(super) fn hover(&self, at: Point) {
        if let Some(mut bar) = self.toolbar.get() {
            bar.hover = self.button(at).filter(|_| !self.busy());
            self.set_bar(Some(bar));
        }
    }

    pub(super) fn color_now(&self) -> Color {
        toolbar::color_now(&self.annotate.borrow())
    }

    pub(super) fn hsv_now(&self) -> Hsv {
        toolbar::hsv_now(&self.annotate.borrow(), self.hsv.get())
    }

    /// One of the controls that follow the pointer.
    pub(super) fn slide(&self, button: Button, at: Point) {
        let Some(bar) = self.toolbar.get() else {
            return;
        };
        match toolbar::slide(bar, button, at, self.hsv_now()) {
            Some(toolbar::Slid::Size(size)) => self.set_size(size),
            Some(toolbar::Slid::Color(hsv, color)) => {
                self.hsv.set(hsv);
                self.set_color(color);
            }
            None => (),
        }
    }

    fn set_size(&self, size: Thickness) {
        self.restyle(|session| session.set_size(size));
    }

    fn set_color(&self, color: Color) {
        self.restyle(|session| session.set_color(color));
    }

    fn restyle(&self, change: impl FnOnce(&mut AnnotateSession)) {
        let (before, after) = {
            let mut session = self.annotate.borrow_mut();
            let before = session.revision();
            change(&mut session);
            (before, session.revision())
        };
        if before != after {
            self.redraw(self.region.borrow().rect());
        }
        self.repaint_bar(self.toolbar.get());
    }

    /// Before there is a selection the wheel goes from the box under the
    /// cursor out to the window and the screen. Later it sets the size.
    // https://learn.microsoft.com/windows/win32/inputdev/wm-mousewheel
    pub(super) fn turn_wheel(&self, delta: i32) {
        let turned = self.wheel.get() + delta;
        let steps = turned / 120;
        self.wheel.set(turned % 120);
        if steps == 0 || self.busy() || self.pressed.get().is_some() {
            return;
        }
        if self.region.borrow().rect().is_none() {
            if let Some(at) = self.detect.cursor.get() {
                let mut region = self.region.borrow_mut();
                for _ in 0..steps.abs() {
                    region.change_level(at, steps > 0);
                }
            }
            return;
        }
        self.restyle(|session| {
            session.turn_size(steps);
        });
    }

    /// Arrows and Delete belong to the selected layer.
    pub(super) fn layer_key(&self, key: VIRTUAL_KEY, shift: bool) -> bool {
        if self.busy() {
            return false;
        }
        let by = if shift { 10 } else { 1 };
        let used = {
            let mut session = self.annotate.borrow_mut();
            match key {
                VK_LEFT => session.nudge(-by, 0),
                VK_RIGHT => session.nudge(by, 0),
                VK_UP => session.nudge(0, -by),
                VK_DOWN => session.nudge(0, by),
                VK_DELETE | VK_BACK => session.delete_selected(),
                _ => false,
            }
        };
        if used {
            self.redraw(self.region.borrow().rect());
            self.sync_bar();
        }
        used
    }

    /// What a press on the picture would take hold of.
    pub(super) fn layer_grip(&self, at: Point) -> Option<Grip> {
        let rect = self.region.borrow().rect().filter(|r| r.contains(at))?;
        let Point { x, y } = rect.local(at);
        let session = self.annotate.borrow();
        session.grip_at(LocalPoint { x, y }).map(|(_, grip)| grip)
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
        let tool = session.marks().tool_selected;
        // Without a tool the layers come first, and then the selection.
        if self.purpose == Purpose::Ocr || !(tool || session.active_count() > 0) {
            return false;
        }
        let local = |p| {
            let Point { x, y } = rect.local(p);
            LocalPoint { x, y }
        };
        let shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
        let size = (rect.width() as u32, rect.height() as u32);
        let release = match input {
            Input::Down(p) | Input::DoubleClick(p) if tool => {
                if session.text_editor().is_some() {
                    self.finish_edit.set(true);
                } else {
                    session.pointer_down(local(p), size, shift);
                }
                !session.dragging()
            }
            Input::Down(p) => {
                let selected = session.selected();
                let used = session.pointer_down(local(p), size, shift);
                if !used {
                    if selected.is_some() {
                        drop(session);
                        self.redraw(Some(rect));
                    }
                    return false;
                }
                !session.dragging()
            }
            Input::Move(p) if session.dragging() => {
                session.pointer_move(local(p), shift);
                false
            }
            Input::Up(p) if session.dragging() => {
                session.pointer_up(local(p), shift);
                true
            }
            Input::CaptureLost if session.dragging() => {
                session.cancel_drag();
                true
            }
            Input::Move(_) | Input::Up(_) | Input::CaptureLost if tool => return true,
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
                    // Pressing a control for its looks is still about it.
                    let styled = [self.pressed.get(), self.pending.get()]
                        .into_iter()
                        .flatten()
                        .any(Button::styles);
                    if session.commit_text_edit() && styled {
                        session.select_last();
                    }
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
            let recognition = self.confirm_recognition.replace(false);
            if choice == Choice::Confirm && recognition {
                self.focus();
                self.recognize();
            } else if choice == Choice::Confirm {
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
                    self.set_color(color);
                    self.annotate.borrow_mut().end_change();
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
                Button::Pointer | Button::Tool(_) => {
                    let rect = self.region.borrow().rect();
                    {
                        let mut session = self.annotate.borrow_mut();
                        match button {
                            Button::Tool(tool) => session.select_tool(tool),
                            _ => session.set_tool(None),
                        }
                    }
                    self.redraw(rect);
                }
                Button::Undo | Button::Redo => self.history(button),
                // Text that was still being typed is a mark by now.
                Button::Scroll if self.enabled(button) => {
                    self.scroll.set(true);
                    self.close.set(true);
                }
                // The capture goes on, with all that is on it (SC-EDGE-1120).
                Button::Record if self.making.get() => {
                    crate::report(crate::FromHelper::Notice(Notice::MakingGif));
                }
                Button::Record if self.enabled(button) => {
                    self.record.set(true);
                    self.close.set(true);
                }
                Button::Scroll | Button::Record => (),
                Button::Recognize if self.annotate.borrow().marks().unexported => {
                    // The result takes the place of the capture.
                    self.confirm_recognition.set(true);
                    self.confirm_requested.set(true);
                }
                Button::Recognize => self.recognize(),
                Button::Color => self.palette.set(!self.palette.get()),
                Button::Swatch(color) => {
                    self.set_color(color);
                    self.annotate.borrow_mut().end_change();
                }
                Button::More => {
                    let picker = ColorPickerJob::open(self.primary, self.color_now(), *colors)?;
                    self.picker.replace(Some(picker));
                }
                Button::LayerUp | Button::LayerDown | Button::LayerDelete => {
                    let changed = {
                        let mut session = self.annotate.borrow_mut();
                        match button {
                            Button::LayerDelete => session.delete_selected(),
                            _ => session.reorder(button == Button::LayerUp),
                        }
                    };
                    if changed {
                        self.redraw(self.region.borrow().rect());
                    }
                }
                // These act while they are held down.
                Button::Size | Button::Shade | Button::Hue => (),
                // Not on this bar.
                Button::Clear => (),
            }
            self.sync_bar();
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
