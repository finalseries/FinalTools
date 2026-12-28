//! 錄屏時標注 (SC-REQ-1120 to 1128). The marks lie in a window over the region,
//! which lets the mouse through. While the bar with the tools is open, a second
//! one that cannot be seen takes the mouse there. None of these windows is in
//! the film: it gets the marks from [`Over`]. The keyboard stays with the
//! program below, except for the box a text is typed into.
use super::{
    job::now,
    left_out,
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
        toolbar::{self, Bar, Button, Cache, Shown, Slid, Sub},
    },
    pin_window::{upload, Class, Window},
};
use ft_screenshot::{
    annotate::live::{Drawn, Stack},
    glass::Hsv,
};
use ft_shot_core::{
    annotate::{AnnotatePrefs, AnnotateSession, Color, LocalPoint, LocalRect},
    notice::Notice,
    record::SECOND,
    region::{DesktopRect, Monitor, Point},
};
use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    sync::Arc,
};
use windows::{
    core::{w, PCWSTR},
    Win32::{
        Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, WPARAM},
        Graphics::Gdi::ClientToScreen,
        UI::{
            Controls::WM_MOUSELEAVE,
            Input::KeyboardAndMouse::{
                ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
            },
            WindowsAndMessaging::*,
        },
    },
};

#[cfg(test)]
mod tests;

const MARKS: PCWSTR = w!("FinalTools.Screenshot.Record.Marks");
const REGION: PCWSTR = w!("FinalTools.Screenshot.Record.Region");
const TOOLS: PCWSTR = w!("FinalTools.Screenshot.Record.Tools");
const TIMER: usize = 1;
/// From one look at what is below a redaction to the next. That is only for the
/// screen, for the film has its own.
const EVERY: u64 = SECOND / 15;
// https://learn.microsoft.com/windows/win32/inputdev/wm-mousemove
const MK_SHIFT: usize = 4;
/// One notch of the wheel.
const NOTCH: i32 = 120;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum On {
    Region,
    Tools,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Heard {
    Down(On, Point, bool),
    Move(On, Point, bool),
    Up(On, Point, bool),
    /// The right button was pressed and let go over the region.
    Right,
    Wheel(i32),
    /// The mouse went elsewhere while a button was held.
    Lost,
    /// It is not on the bar any more.
    Left,
}

/// The window procedures only leave notes here.
#[derive(Default)]
struct Notes {
    heard: RefCell<VecDeque<Heard>>,
    right: Cell<bool>,
    shape: Cell<Option<PCWSTR>>,
}

thread_local! {
    static NOTES: Notes = Notes::default();
}

fn note(heard: Heard) {
    NOTES.with(|n| n.heard.borrow_mut().push_back(heard));
}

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
    tools: Window,
    /// The bar of the recording, which stays above the first two.
    strip: HWND,
    /// It is open.
    bar: Option<Bar>,
    /// Where the user has put it.
    origin: Option<Point>,
    /// Where the user has put the bar of the recording.
    dragged: Option<Point>,
    cache: Cache,
    palette: bool,
    /// Keeps the hue while a colour has none.
    hsv: Hsv,
    wheel: i32,
    pressed: Option<Button>,
    /// Where on the bar it is held.
    held: Option<Point>,
    /// The border and the handles of the mark at hand.
    frame: Option<Drawn>,
    /// The marks, or what is around them, are not on the screen yet.
    stale: bool,
    /// The same for the bar.
    worn: bool,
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
        static CLASSES: [Class; 3] = [Class::new(), Class::new(), Class::new()];
        CLASSES[0].register(MARKS, Some(marks_proc))?;
        CLASSES[1].register(REGION, Some(region_proc))?;
        CLASSES[2].register(TOOLS, Some(tools_proc))?;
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
        let tools = window(TOOLS, none)?;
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
        NOTES.with(|n| {
            n.heard.borrow_mut().clear();
            n.right.take();
            n.shape.take();
        });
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
            tools,
            strip,
            bar: None,
            origin: None,
            dragged: None,
            cache: Cache::default(),
            palette: false,
            hsv: Hsv::default(),
            wheel: 0,
            pressed: None,
            held: None,
            frame: None,
            stale: true,
            worn: false,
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
        self.bar.is_some()
    }

    /// The keyboard is for a window of this.
    pub fn types(&self) -> bool {
        self.editor.is_some() || self.picker.is_some()
    }

    /// There is something that would be lost.
    pub fn unexported(&self) -> bool {
        self.session.marks().unexported
    }

    /// Where the bar is, with everything that belongs to it.
    pub fn rect(&self) -> Option<DesktopRect> {
        self.bar.map(Bar::area)
    }

    /// `strip` is where the bar of the recording is, and `dragged` where the user
    /// has put it. This one goes along, unless it has been put elsewhere.
    pub fn follow(&mut self, strip: DesktopRect, dragged: Option<Point>) {
        let moved = std::mem::replace(&mut self.dragged, dragged) != dragged;
        let Some(bar) = &mut self.bar else { return };
        let Some(before) = bar.avoid.replace(strip).filter(|before| *before != strip) else {
            return;
        };
        self.worn = true;
        if self.origin.is_some() {
            return;
        }
        let along = match moved {
            true => bar.at(Point {
                x: bar.rect.left + strip.left - before.left,
                y: bar.rect.top + strip.top - before.top,
            }),
            false => *bar,
        };
        // At the edge of the screen it has to go to another side.
        *bar = match along.rows().intersection(strip) {
            None => along,
            Some(_) => {
                let mut new = toolbar::for_film(self.monitor, self.region, strip);
                (new.sub, new.palette, new.hover) = (bar.sub, bar.palette, bar.hover);
                new
            }
        };
    }

    /// `strip` is where the bar of the recording is.
    pub fn open(&mut self, strip: DesktopRect) -> Result<(), Notice> {
        if self.is_open() || self.left {
            return Ok(());
        }
        let bar = toolbar::for_film(self.monitor, self.region, strip);
        self.bar = Some(self.origin.map_or(bar, |origin| bar.at(origin)));
        self.put_below(&self.catcher)?;
        (self.stale, self.worn) = (true, true);
        self.sync_bar();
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
        (self.pressed, self.held, self.palette) = (None, None, false);
        if self.bar.take().is_some() {
            self.catcher.hide();
            self.tools.hide();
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
        (self.stale, self.worn) = (true, true);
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

    /// `busy` is while something else is asked. What the mouse does counts for
    /// nothing then, but what it held is let go.
    pub fn poll(&mut self, busy: bool, colors: &mut [u32; 16]) -> Result<(), Notice> {
        let heard = NOTES.with(|n| n.heard.take());
        if self.left {
            return Ok(());
        }
        self.follow_picker(colors);
        let mut result = Ok(());
        for heard in heard {
            if !self.is_open() {
                continue;
            }
            if !busy && self.picker.is_none() {
                result = result.and(self.hear(heard, *colors));
            } else if matches!(heard, Heard::Lost) {
                // The keyboard is for what is asked.
                self.owed = false;
                self.let_go();
            } else if matches!(heard, Heard::Left) {
                self.hover(None);
            }
        }
        self.follow_text();
        self.sync_bar();
        result.and(self.draw())
    }

    fn local(&self, at: Point) -> LocalPoint {
        let Point { x, y } = self.region.local(at);
        LocalPoint { x, y }
    }

    fn hear(&mut self, heard: Heard, colors: [u32; 16]) -> Result<(), Notice> {
        match heard {
            Heard::Down(On::Region, at, shift) => {
                self.palette = false;
                if self.editor.is_some() {
                    self.finish_text(false);
                    return Ok(());
                }
                let size = (self.region.width() as u32, self.region.height() as u32);
                self.session.pointer_down(self.local(at), size, shift);
                self.stale = true;
                self.open_text()?;
            }
            Heard::Move(On::Region, at, shift) => {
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
            Heard::Up(On::Region, at, shift) => {
                if self.session.dragging() {
                    self.session.pointer_up(self.local(at), shift);
                    self.stale = true;
                }
            }
            Heard::Down(On::Tools, at, _) => self.press(at),
            Heard::Move(On::Tools, at, _) => self.move_on_bar(at),
            Heard::Up(On::Tools, at, _) => {
                self.settle();
                self.held = None;
                if let Some(button) = self.pressed.take() {
                    self.worn = true;
                    if button.slides() {
                        self.session.end_change();
                    } else if self.button(at) == Some(button) && self.enabled(button) {
                        self.act(button, colors)?;
                    }
                }
            }
            Heard::Right => self.close(),
            Heard::Wheel(delta) => {
                let turned = self.wheel + delta;
                self.wheel = turned % NOTCH;
                let steps = turned / NOTCH;
                if steps != 0 && self.pressed.is_none() && self.session.turn_size(steps) {
                    (self.stale, self.worn) = (true, true);
                }
            }
            Heard::Lost => {
                self.settle();
                self.let_go();
            }
            Heard::Left => self.hover(None),
        }
        Ok(())
    }

    /// Nothing is held any more.
    fn let_go(&mut self) {
        self.session.end_change();
        self.held = None;
        self.worn |= self.pressed.take().is_some();
        if self.session.dragging() {
            self.session.cancel_drag();
            self.stale = true;
        }
    }

    fn button(&self, at: Point) -> Option<Button> {
        toolbar::hit(self.bar?, at)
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

    fn press(&mut self, at: Point) {
        let button = self.button(at).filter(|b| self.enabled(*b));
        // With another program in front, Windows would take the mouse from the
        // bar, and the release would never come.
        self.owed = self
            .editor
            .as_ref()
            .is_some_and(|editor| editor.hwnd() == unsafe { GetForegroundWindow() });
        self.finish_text(button.is_some_and(Button::styles));
        self.pressed = button;
        self.worn = true;
        match (button, self.bar) {
            (Some(button), _) if button.slides() => self.slide(button, at),
            (None, Some(bar)) if bar.grips(at) => self.held = Some(bar.rect.local(at)),
            _ => (),
        }
    }

    fn move_on_bar(&mut self, at: Point) {
        let Some(bar) = self.bar else { return };
        if let Some(held) = self.held {
            let moved = bar.at(Point {
                x: at.x - held.x,
                y: at.y - held.y,
            });
            self.origin = Some(Point {
                x: moved.rect.left,
                y: moved.rect.top,
            });
            self.bar = Some(moved);
            self.worn = true;
            return;
        }
        if let Some(button) = self.pressed.filter(|b| b.slides()) {
            self.slide(button, at);
            return;
        }
        let button = self.button(at);
        self.hover(button);
        point(match button {
            Some(button) if self.enabled(button) => IDC_HAND,
            None if bar.grips(at) => IDC_SIZEALL,
            _ => IDC_ARROW,
        });
    }

    fn hover(&mut self, button: Option<Button>) {
        if let Some(bar) = &mut self.bar {
            if bar.hover != button {
                bar.hover = button;
                self.worn = true;
            }
        }
    }

    fn slide(&mut self, button: Button, at: Point) {
        let Some(bar) = self.bar else { return };
        let now = toolbar::hsv_now(&self.session, self.hsv);
        match toolbar::slide(bar, button, at, now) {
            Some(Slid::Size(size)) => self.session.set_size(size),
            Some(Slid::Color(hsv, color)) => {
                self.hsv = hsv;
                self.session.set_color(color);
            }
            None => return,
        }
        (self.stale, self.worn) = (true, true);
    }

    fn act(&mut self, button: Button, colors: [u32; 16]) -> Result<(), Notice> {
        let session = &mut self.session;
        match button {
            Button::Tool(tool) => session.select_tool(tool),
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
            Button::Color => self.palette = !self.palette,
            Button::Swatch(color) => self.set_color(color),
            Button::More => {
                self.back = unsafe { GetForegroundWindow() };
                let color = toolbar::color_now(session);
                self.picker = Some(ColorPickerJob::open(self.tools.hwnd(), color, colors)?);
            }
            Button::End => {
                self.close();
                return Ok(());
            }
            // These act while they are held down.
            Button::Size | Button::Shade | Button::Hue => (),
            // Not on this bar.
            Button::Scroll
            | Button::Record
            | Button::Recognize
            | Button::Output(_)
            | Button::SaveAs
            | Button::Cancel => (),
        }
        (self.stale, self.worn) = (true, true);
        Ok(())
    }

    fn set_color(&mut self, color: Color) {
        self.session.set_color(color);
        self.session.end_change();
        (self.stale, self.worn) = (true, true);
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
        self.worn = true;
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
        let owner = self.tools.hwnd();
        match TextEdit::left_out(owner, self.region, origin, color, px) {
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
                (self.stale, self.worn) = (true, true);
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

    /// The second row and the palette follow from the session.
    fn sync_bar(&mut self) {
        let style = self.session.style();
        self.palette &= style.is_some_and(|s| s.color.is_some());
        let layer = self.session.selected().is_some();
        let sub = style.map(|s| Sub {
            mask: s.mask,
            layer,
        });
        if let Some(bar) = &mut self.bar {
            if bar.sub != sub || bar.palette != self.palette {
                (bar.sub, bar.palette) = (sub, self.palette);
                self.worn = true;
            }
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
        if self.worn {
            self.show_bar()?;
            self.worn = false;
        }
        Ok(())
    }

    fn whole(&self) -> LocalRect {
        local(self.region, self.region)
    }

    fn frame(&self) -> Result<Option<Drawn>, Notice> {
        let focus = self.bar.and_then(|_| focus(self.region, &self.session));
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

    fn show_bar(&mut self) -> Result<(), Notice> {
        let Some(bar) = self.bar else {
            return Ok(());
        };
        let mut cache = std::mem::take(&mut self.cache);
        let shown = Shown {
            session: &self.session,
            pressed: self.pressed,
            enabled: &|button| self.enabled(button),
            hsv: toolbar::hsv_now(&self.session, self.hsv),
        };
        let plates = toolbar::plates(&mut cache, bar, &shown);
        self.cache = cache;
        let (area, pixels) = plates?;
        crate::scroll::show(&self.tools, area, &pixels)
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

/// What the pointer looks like from now on.
fn point(shape: PCWSTR) {
    NOTES.with(|n| n.shape.set(Some(shape)));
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
        // On release, or the menu of the program below would open.
        WM_RBUTTONDOWN => NOTES.with(|n| n.right.set(true)),
        WM_RBUTTONUP => {
            if NOTES.with(|n| n.right.take()) {
                note(Heard::Right);
            }
        }
        _ => return unsafe { hear(On::Region, h, m, w, l) },
    }
    LRESULT(0)
}

unsafe extern "system" fn tools_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe { hear(On::Tools, h, m, w, l) }
}

unsafe fn hear(on: On, h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let at = || {
        let mut at = POINT {
            x: l.0 as i16 as i32,
            y: (l.0 >> 16) as i16 as i32,
        };
        let _ = ClientToScreen(h, &mut at);
        Point { x: at.x, y: at.y }
    };
    let shift = w.0 & MK_SHIFT != 0;
    match m {
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_LBUTTONDOWN => {
            // A release beside the window has to come here as well.
            SetCapture(h);
            note(Heard::Down(on, at(), shift));
        }
        WM_MOUSEMOVE => {
            note(Heard::Move(on, at(), shift));
            if on == On::Tools {
                let mut track = TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: h,
                    dwHoverTime: 0,
                };
                let _ = TrackMouseEvent(&mut track);
            }
        }
        WM_LBUTTONUP => {
            note(Heard::Up(on, at(), shift));
            let _ = ReleaseCapture();
        }
        WM_CAPTURECHANGED => note(Heard::Lost),
        WM_MOUSELEAVE => note(Heard::Left),
        // https://learn.microsoft.com/windows/win32/inputdev/wm-mousewheel
        WM_MOUSEWHEEL => note(Heard::Wheel((w.0 >> 16) as i16 as i32)),
        WM_SETCURSOR => {
            let shape = NOTES.with(|n| n.shape.get()).unwrap_or(IDC_ARROW);
            if let Ok(shape) = LoadCursorW(None, shape) {
                SetCursor(Some(shape));
            }
            return LRESULT(1);
        }
        WM_CLOSE => (),
        _ => return crate::session_message(h, m, w, l),
    }
    LRESULT(0)
}
