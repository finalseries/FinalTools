//! 錄屏時標注 (SC-REQ-1120 to 1128). The marks lie in a window over the region,
//! which lets the mouse through. While the tools are unfolded on the bar, a
//! second one that cannot be seen takes the mouse there. None of these windows
//! is in the film: it gets the marks from [`Over`]. The keyboard stays with the
//! program below, except for the box a text is typed into. The tools and the
//! style panel are on the bar of the recording, which says here what is pressed.
use super::{
    controls::{Layer, Marks, Plan, StylePanel},
    job::now,
    left_out,
    mouse::{self, point, Heard, On},
    over::{local, Over},
};
use crate::{
    annotate_win::{
        color_picker::{ColorPickerJob, ColorPickerResult},
        gdi_text::{extent, GdiTextRasterizer},
        text_edit::{Event, FinishReason, TextEdit},
    },
    capture,
    overlay::{
        focus, layer_shape,
        toolbar::{self, Button},
    },
    pin_window::{upload, Class, Window},
};
use ft_screenshot::{
    annotate::live::{Drawn, Stack},
    glass::Hsv,
};
use ft_shot_core::{
    annotate::{AnnotatePrefs, AnnotateSession, Color, LocalPoint, LocalRect, Tool},
    notice::Notice,
    record::SECOND,
    region::{DesktopRect, Monitor, Point},
};
use std::sync::Arc;
use windows::{
    core::{w, PCWSTR},
    Win32::{
        Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, WPARAM},
        UI::WindowsAndMessaging::*,
    },
};

#[cfg(test)]
mod tests;

const MARKS: PCWSTR = w!("FinalTools.Screenshot.Record.Marks");
const REGION: PCWSTR = w!("FinalTools.Screenshot.Record.Region");
const TIMER: usize = 1;
/// From one look at what is below a redaction to the next. That is only for the
/// screen, for the film has its own.
const EVERY: u64 = SECOND / 15;
/// One notch of the wheel.
const NOTCH: i32 = 120;

pub struct Annotate {
    region: DesktopRect,
    monitor: Monitor,
    session: AnnotateSession,
    over: Arc<Over>,
    stack: Stack,
    /// Both go before the windows that own them.
    editor: Option<TextEdit>,
    picker: Option<ColorPickerJob>,
    /// In front before one of these was.
    back: HWND,
    /// It gets the keyboard back when the button of the mouse is up.
    owed: bool,
    marks: Window,
    catcher: Window,
    /// The bar of the recording, which stays above both.
    strip: HWND,
    /// The tools are unfolded.
    open: bool,
    /// The tool that was used last.
    last: Tool,
    /// Keeps the hue while a colour has none.
    hsv: Hsv,
    wheel: i32,
    /// Something on the bar follows the pointer.
    sliding: bool,
    /// The border and the handles of the mark at hand.
    frame: Option<Drawn>,
    /// The marks, or what is around them, are not on the screen yet.
    stale: bool,
    shown: bool,
    /// The recording is over, and nothing is shown any more.
    left: bool,
    /// When a redaction is to be looked at again.
    next: u64,
}

impl Annotate {
    /// `session` can have marks, which are shown from now on. The windows are
    /// below `strip`, whose buttons have to stay in reach.
    pub fn new(
        region: DesktopRect,
        monitor: Monitor,
        mut session: AnnotateSession,
        over: Arc<Over>,
        strip: HWND,
    ) -> Result<Self, Notice> {
        static CLASSES: [Class; 2] = [Class::new(), Class::new()];
        CLASSES[0].register(MARKS, Some(marks_proc))?;
        CLASSES[1].register(REGION, Some(region_proc))?;
        let window = |class, extra| {
            let window = Window::new(class, WS_EX_TOPMOST | extra)?;
            // In the film they would be over what they hide.
            match left_out(&window) {
                true => Ok(window),
                false => Err(Notice::RecordFailed),
            }
        };
        let none = WINDOW_EX_STYLE::default();
        let (marks, catcher) = (window(MARKS, WS_EX_TRANSPARENT)?, window(REGION, none)?);
        // Without any alpha the mouse would go through it.
        let black = COLORREF(0);
        unsafe { SetLayeredWindowAttributes(catcher.hwnd(), black, 1, LWA_ALPHA) }
            .map_err(|_| Notice::OutOfMemory)?;
        let size = (region.width(), region.height());
        unsafe {
            let flags = SWP_NOACTIVATE | SWP_NOZORDER;
            SetWindowPos(
                catcher.hwnd(),
                None,
                region.left,
                region.top,
                size.0,
                size.1,
                flags,
            )
        }
        .map_err(|_| Notice::OutOfMemory)?;
        session.measure = extent;
        session.reach = toolbar_px(monitor.dpi, 6);
        session.set_tool(None);
        let mut this = Self {
            region,
            monitor,
            session,
            over,
            stack: Stack::new((size.0 as u32, size.1 as u32)),
            editor: None,
            picker: None,
            back: HWND::default(),
            owed: false,
            marks,
            catcher,
            strip,
            open: false,
            last: Tool::Arrow,
            hsv: Hsv::default(),
            wheel: 0,
            sliding: false,
            frame: None,
            stale: true,
            shown: false,
            left: false,
            next: 0,
        };
        this.draw()?;
        Ok(this)
    }

    pub fn prefs(&self) -> AnnotatePrefs {
        self.session.prefs()
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    /// The keyboard is for a window of this.
    pub fn types(&self) -> bool {
        self.editor.is_some() || self.picker.is_some()
    }

    #[cfg(test)]
    pub fn editor_hwnd(&self) -> Option<HWND> {
        self.editor.as_ref().map(TextEdit::hwnd)
    }

    /// There is something that would be lost.
    pub fn unexported(&self) -> bool {
        self.session.marks().unexported
    }

    /// What the tools show. None while they are folded.
    pub fn shown(&self) -> Option<Marks> {
        self.open.then(|| Marks {
            tool: self.session.selected_tool(),
            color: toolbar::color_now(&self.session),
            styled: self.session.style().is_some(),
            undo: self.enabled(Button::Undo),
            redo: self.enabled(Button::Redo),
            clear: self.enabled(Button::Clear),
        })
    }

    /// What the style panel shows. None if there is nothing it is for.
    pub fn style(&self) -> Option<StylePanel> {
        let session = &self.session;
        let style = session.style().filter(|_| self.open)?;
        let hsv = toolbar::hsv_now(session, self.hsv);
        Some(StylePanel {
            mask: style.mask,
            size: style.size,
            color: style.color.map(|color| (color, hsv)),
            layer: session.selected().map(|at| Layer {
                at: at + 1,
                of: session.active_count(),
                up: self.enabled(Button::LayerUp),
                down: self.enabled(Button::LayerDown),
            }),
        })
    }

    /// With the tool that was used last, so that the next press draws.
    pub fn open(&mut self) -> Result<(), Notice> {
        if self.open || self.left {
            return Ok(());
        }
        self.put_below(&self.catcher)?;
        self.session.set_tool(Some(self.last));
        (self.open, self.stale) = (true, true);
        self.draw()
    }

    /// Shows it right below the bar of the recording.
    fn put_below(&self, window: &Window) -> Result<(), Notice> {
        let flags = SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW;
        unsafe { SetWindowPos(window.hwnd(), Some(self.strip), 0, 0, 0, 0, flags) }
            .map_err(|_| Notice::OutOfMemory)
    }

    /// The marks stay, and the mouse is for the program below again.
    pub fn close(&mut self) {
        self.settle();
        self.finish_text(false);
        self.picker = None;
        self.session.cancel_drag();
        self.session.deselect();
        self.sliding = false;
        if std::mem::take(&mut self.open) {
            self.catcher.hide();
            self.stale = true;
        }
    }

    /// The recording is over. What the film got of the marks stays in it.
    pub fn leave(&mut self) {
        self.close();
        self.marks.hide();
        (self.shown, self.left) = (false, true);
        unsafe {
            let _ = KillTimer(Some(self.marks.hwnd()), TIMER);
        }
    }

    /// What is drawn, for another recording of the same region.
    pub fn into_marks(mut self) -> AnnotateSession {
        self.leave();
        let mut marks = std::mem::take(&mut self.session);
        marks.set_tool(None);
        marks
    }

    /// Commits the text that is being typed. `styled`: the press that ended it
    /// was for its looks, so it is at hand from now on.
    pub fn finish_text(&mut self, styled: bool) {
        let Some(mut editor) = self.editor.take() else {
            return;
        };
        let text = editor.finish_and_read();
        // Before it goes, or Windows chooses who is next.
        if unsafe { GetForegroundWindow() } == editor.hwnd() && !self.owed {
            self.give_back();
        }
        drop(editor);
        self.session.ime_end_composition();
        self.session.set_text(text);
        if self.session.commit_text_edit() && styled {
            self.session.select_last();
        }
        self.stale = true;
    }

    /// The button is up, or what it was pressed for is over.
    fn settle(&mut self) {
        // The user can have gone on elsewhere already.
        if std::mem::take(&mut self.owed) && in_front() {
            self.give_back();
        }
    }

    fn give_back(&self) {
        unsafe {
            if IsWindow(Some(self.back)).as_bool() {
                let _ = SetForegroundWindow(self.back);
            }
        }
    }

    /// Once for each turn of the loop, after what the mouse did.
    pub fn poll(&mut self, colors: &mut [u32; 16]) -> Result<(), Notice> {
        if self.left {
            return Ok(());
        }
        self.follow_picker(colors);
        self.follow_text();
        self.draw()
    }

    /// What is asked for takes the mouse, and the keyboard is for that. True if
    /// what the mouse does counts for nothing here.
    pub fn held_up(&mut self, busy: bool, heard: Heard) -> bool {
        let ignored = busy || self.picker.is_some() || !self.open;
        if ignored && self.open && heard == Heard::Lost {
            self.owed = false;
            self.let_go();
        }
        ignored
    }

    fn local(&self, at: Point) -> LocalPoint {
        let Point { x, y } = self.region.local(at);
        LocalPoint { x, y }
    }

    /// The mouse over the region, while the tools are unfolded.
    pub fn hear(&mut self, heard: Heard) -> Result<(), Notice> {
        match heard {
            Heard::Down(at, shift) => {
                if self.editor.is_some() {
                    self.finish_text(false);
                    return Ok(());
                }
                let size = (self.region.width() as u32, self.region.height() as u32);
                self.session.pointer_down(self.local(at), size, shift);
                self.stale = true;
                self.open_text()?;
            }
            Heard::Move(at, shift) => {
                if self.session.dragging() {
                    self.session.pointer_move(self.local(at), shift);
                    self.stale = true;
                } else {
                    let grip = self.session.grip_at(self.local(at));
                    point(match grip {
                        Some((_, grip)) => layer_shape(grip),
                        None if self.session.selected_tool().is_some() => IDC_CROSS,
                        None => IDC_ARROW,
                    });
                }
            }
            Heard::Up(at, shift) => {
                if self.session.dragging() {
                    self.session.pointer_up(self.local(at), shift);
                    self.stale = true;
                }
            }
            Heard::Right => self.close(),
            Heard::Wheel(delta) => {
                let turned = self.wheel + delta;
                self.wheel = turned % NOTCH;
                let steps = turned / NOTCH;
                if steps != 0 && !self.sliding && self.session.turn_size(steps) {
                    self.stale = true;
                }
            }
            Heard::Lost => {
                self.settle();
                self.let_go();
            }
            Heard::Left => (),
        }
        Ok(())
    }

    /// Nothing is held any more.
    pub fn let_go(&mut self) {
        self.session.end_change();
        self.sliding = false;
        if self.session.dragging() {
            self.session.cancel_drag();
            self.stale = true;
        }
    }

    fn enabled(&self, button: Button) -> bool {
        if self.picker.is_some() {
            return false;
        }
        let session = &self.session;
        let typed = session.text_editor().is_some_and(|e| e.has_nonempty_text());
        match button {
            Button::Undo => typed || session.can_undo(),
            Button::Redo => !typed && session.can_redo(),
            Button::Clear => typed || session.active_count() > 0,
            Button::LayerUp => session.can_reorder(true),
            Button::LayerDown => session.can_reorder(false),
            _ => true,
        }
    }

    /// One of the tools, or of what is in the style panel, is pressed.
    /// `styles`: it is about the looks of the text that is being typed.
    pub fn press(&mut self, styles: bool) {
        // With another program in front, Windows would take the mouse from the
        // bar, and the release would never come.
        self.owed = self
            .editor
            .as_ref()
            .is_some_and(|editor| editor.hwnd() == unsafe { GetForegroundWindow() });
        self.finish_text(styles);
    }

    /// The button of the mouse is up on the bar.
    pub fn release(&mut self) {
        self.settle();
        if std::mem::take(&mut self.sliding) {
            self.session.end_change();
        }
    }

    /// What is held on the panel follows the pointer. `plan` is where that is.
    pub fn slide(&mut self, button: Button, at: Point, plan: &Plan) {
        let field = plan.field(super::controls::Button::Mark(button));
        let style = self.session.style().filter(|_| self.enabled(button));
        let Some((field, style)) = field.zip(style) else {
            return;
        };
        self.sliding = true;
        if button == Button::Size {
            let track = (field.left, field.right);
            let size = toolbar::size_at(style.mask, track, at.x);
            self.session.set_size(size);
        } else {
            let now = toolbar::hsv_now(&self.session, self.hsv);
            let (hsv, color) = toolbar::picked(button, toolbar::place_in(field, at), now);
            self.hsv = hsv;
            self.session.set_color(color);
        }
        self.stale = true;
    }

    /// A click on one of them.
    pub fn act(&mut self, button: Button, colors: [u32; 16]) -> Result<(), Notice> {
        if !self.enabled(button) {
            return Ok(());
        }
        let session = &mut self.session;
        match button {
            Button::Tool(tool) => {
                session.select_tool(tool);
                self.last = tool;
            }
            Button::Pointer => session.set_tool(None),
            Button::Undo => {
                session.undo();
            }
            Button::Redo => {
                session.redo();
            }
            Button::Clear => {
                session.clear();
            }
            Button::LayerUp | Button::LayerDown => {
                session.reorder(button == Button::LayerUp);
            }
            Button::LayerDelete => {
                session.delete_selected();
            }
            Button::Swatch(color) => self.set_color(color),
            Button::More => {
                self.back = unsafe { GetForegroundWindow() };
                let color = toolbar::color_now(session);
                self.picker = Some(ColorPickerJob::open(self.strip, color, colors)?);
            }
            // These act while they are held down.
            Button::Size | Button::Shade | Button::Hue => (),
            // Not on this bar.
            Button::Color
            | Button::Scroll
            | Button::Record
            | Button::Recognize
            | Button::Output(_)
            | Button::SaveAs
            | Button::Cancel => (),
        }
        self.stale = true;
        Ok(())
    }

    fn set_color(&mut self, color: Color) {
        self.session.set_color(color);
        self.session.end_change();
        self.stale = true;
    }

    /// The colours of Windows.
    fn follow_picker(&mut self, colors: &mut [u32; 16]) {
        let picked = self.picker.as_ref().and_then(ColorPickerJob::try_finish);
        let Some(result) = picked else { return };
        self.picker = None;
        *colors = match result {
            ColorPickerResult::Picked {
                color,
                custom_colors,
            } => {
                self.set_color(color);
                custom_colors
            }
            ColorPickerResult::Cancelled { custom_colors } => custom_colors,
        };
        // The user can have gone on elsewhere already.
        if in_front() {
            self.give_back();
        }
    }

    /// The box for the text that was begun.
    fn open_text(&mut self) -> Result<(), Notice> {
        let begun = self.session.text_editor();
        let Some((origin, color, px)) = begun.map(|e| (e.origin, e.color, e.font_px)) else {
            return Ok(());
        };
        self.back = unsafe { GetForegroundWindow() };
        match TextEdit::left_out(self.strip, self.region, origin, color, px) {
            Ok(editor) => {
                self.editor = Some(editor);
                Ok(())
            }
            Err(n) => {
                self.session.commit_text_edit();
                Err(n)
            }
        }
    }

    fn follow_text(&mut self) {
        let Some(editor) = &self.editor else { return };
        let composing = editor.is_composing();
        if composing {
            self.session.ime_start_composition();
        } else {
            self.session.ime_end_composition();
            if editor.text_changed() {
                self.session.set_text(editor.text());
                self.stale = true;
            }
        }
        let mut over = false;
        while let Some(event) = editor.take_event() {
            // What a key did to the text is in the text.
            over |= matches!(
                event,
                Event::Finish(FinishReason::Commit | FinishReason::FocusLost)
            );
        }
        if over {
            self.finish_text(false);
        }
    }

    fn draw(&mut self) -> Result<(), Notice> {
        if self.stale {
            let marks = self.session.seen();
            // The film first. It draws them for itself.
            self.over.mark(marks.clone());
            self.stack.set(&marks, &GdiTextRasterizer, extent)?;
            self.frame = self.frame()?;
        }
        if self.stale || (self.stack.has_masks() && now() >= self.next) {
            let began = now();
            self.show_marks()?;
            self.stale = false;
            let done = now();
            self.next = done + EVERY.max(2 * (done - began));
        }
        Ok(())
    }

    fn whole(&self) -> LocalRect {
        local(self.region, self.region)
    }

    fn frame(&self) -> Result<Option<Drawn>, Notice> {
        let focus = self
            .open
            .then(|| focus(self.region, &self.session))
            .flatten();
        let dpi = self.monitor.dpi;
        let area = focus.as_ref().and_then(|focus| focus.area(dpi));
        let area = area.and_then(|area| area.intersection(self.region));
        let Some((focus, area)) = focus.zip(area) else {
            return Ok(None);
        };
        let draw = |pixels: &mut [u8]| {
            let painted = focus.paint(pixels, area, self.region, dpi);
            painted.ok_or(Notice::CaptureFailed)
        };
        Drawn::of(local(area, self.region), draw).map(Some)
    }

    fn show_marks(&mut self) -> Result<(), Notice> {
        let frame = self.frame.as_ref().map(Drawn::area);
        let area = [self.stack.bounds(), frame]
            .into_iter()
            .flatten()
            .reduce(LocalRect::union);
        let window = self.marks.hwnd();
        let Some(area) = area else {
            if std::mem::take(&mut self.shown) {
                self.marks.hide();
            }
            unsafe {
                let _ = KillTimer(Some(window), TIMER);
            }
            return Ok(());
        };
        debug_assert!(area.union(self.whole()) == self.whole());
        let at = DesktopRect {
            left: self.region.left + area.left,
            top: self.region.top + area.top,
            right: self.region.left + area.right,
            bottom: self.region.top + area.bottom,
        };
        let masks = self.stack.has_masks();
        let under = match masks {
            false => None,
            true => match capture::read(at)? {
                Some(under) => Some(under),
                // The lock screen is there, and nobody sees this one.
                None => return Ok(()),
            },
        };
        let mut pixels = self.stack.over(area, under.as_ref().map(AsRef::as_ref))?;
        if let Some(frame) = &self.frame {
            frame.lay(&mut pixels, area);
        }
        let origin = POINT {
            x: at.left,
            y: at.top,
        };
        upload(window, (at.width(), at.height()), &pixels, origin, 255)?;
        if !self.shown {
            self.put_below(&self.marks)?;
            self.shown = true;
        }
        unsafe {
            if masks {
                SetTimer(Some(window), TIMER, (EVERY / 10_000) as u32, None);
            } else {
                let _ = KillTimer(Some(window), TIMER);
            }
        }
        Ok(())
    }
}

fn toolbar_px(dpi: u32, n: i32) -> i32 {
    crate::scroll::bar::px(dpi, n).max(1)
}

/// A window of this program is in front, or none at all.
fn in_front() -> bool {
    let mut process = 0;
    unsafe {
        let front = GetForegroundWindow();
        if front.is_invalid() {
            return true;
        }
        GetWindowThreadProcessId(front, Some(&mut process));
    }
    process == std::process::id()
}

unsafe extern "system" fn marks_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match m {
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        // The timer only wakes the outer loop.
        WM_CLOSE | WM_TIMER => LRESULT(0),
        _ => unsafe { crate::session_message(h, m, w, l) },
    }
}

unsafe extern "system" fn region_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match m {
        WM_CLOSE => LRESULT(0),
        _ => mouse::hear(On::Region, h, m, w, l)
            .unwrap_or_else(|| unsafe { crate::session_message(h, m, w, l) }),
    }
}
