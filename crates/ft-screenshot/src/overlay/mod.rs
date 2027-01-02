//! One UI-thread selection, one borderless window per physical monitor.
//! WndProc never destroys the windows. The outer message loop owns the
//! last strong reference and consumes cancellation after dispatch.
mod canvas;
mod detect;
pub(crate) mod frame;
mod interaction;
mod loupe;
mod output;
pub(crate) mod pick;
mod recognize;
pub(crate) mod toolbar;
use ft_screenshot::{glass::Hsv, output::capture::Capture};
use ft_shot_core::{settings::Settings, wire::SaveOptions};
pub(super) use output::Output;
use toolbar::Button;
#[cfg(feature = "shot-test-actions")]
mod probe;
#[cfg(test)]
mod tests;

use crate::{
    annotate_win::{
        color_picker::ColorPickerJob, discard_confirm::DiscardConfirm, gdi_text,
        text_edit::TextEdit,
    },
    capture::{self, controls::Reader, Frozen},
    made::Number,
    pin_window::{enumerate_displays, PinBoard},
};
use frame::{Focus, Frame, Outline};
use ft_shot_core::{
    annotate::{AnnotatePrefs, AnnotateSession, Draft, Grip, LocalPoint, LocalRect},
    notice::Notice,
    region::{
        DesktopRect, Direction, Effect, Hit, Input, Layout, Marks, Monitor, Point, Purpose, Region,
    },
    settings::Selection,
    wire::{Kind, ProgramName, State, Taken},
};
use recognize::Recognition;
use std::{
    cell::{Cell, RefCell},
    rc::{Rc, Weak},
    sync::OnceLock,
    time::Instant,
};
use windows::{
    core::{w, PCWSTR},
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM},
        Graphics::{Dwm::DwmFlush, Gdi::*},
        System::LibraryLoader::GetModuleHandleW,
        UI::{HiDpi::GetDpiForWindow, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
};

const CLASS: PCWSTR = w!("FinalTools.Screenshot.Region");
// https://learn.microsoft.com/windows/win32/inputdev/wm-mousemove
const MK_LBUTTON: usize = 0x0001;
thread_local! {
    static ACTIVE: RefCell<Weak<Overlay>> = const {RefCell::new(Weak::new())};
}

struct Window(HWND);
impl Drop for Window {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.0);
        }
    }
}

struct Pane {
    window: Window,
    monitor: Monitor,
    frame: RefCell<Frame>,
}

// Allows the same event and output paths to run over synthetic pixels in tests.
pub(crate) trait Background {
    fn copy_rect(&self, rect: DesktopRect) -> Result<capture::Shot, Notice>;
    fn pixel(&self, point: Point) -> Option<[u8; 4]>;
    fn screens(&self) -> impl Iterator<Item = (DesktopRect, &[u8])>;
}

impl Background for Frozen {
    fn copy_rect(&self, rect: DesktopRect) -> Result<capture::Shot, Notice> {
        self.copy_rect(rect)
    }
    fn pixel(&self, point: Point) -> Option<[u8; 4]> {
        self.pixel(point)
    }
    fn screens(&self) -> impl Iterator<Item = (DesktopRect, &[u8])> {
        self.screens()
    }
}

pub(crate) struct Overlay<F = Frozen> {
    panes: Vec<Pane>,
    frozen: F,
    region: RefCell<Region>,
    purpose: Purpose,
    loupe: Option<loupe::Loupe>,
    detect: detect::Detect,
    pick: RefCell<pick::Pick>,
    annotate: RefCell<AnnotateSession>,
    canvas: RefCell<canvas::Canvas>,
    editor: RefCell<Option<TextEdit>>,
    finish_edit: Cell<bool>,
    picker: RefCell<Option<ColorPickerJob>>,
    confirm: RefCell<Option<DiscardConfirm>>,
    confirm_requested: Cell<bool>,
    /// The text is wanted, not the end of the capture.
    confirm_recognition: Cell<bool>,
    render_error: Cell<Option<Notice>>,
    view_stale: Cell<bool>,
    toolbar: Cell<Option<toolbar::Bar>>,
    glass: RefCell<toolbar::Cache>,
    palette: Cell<bool>,
    /// Keeps the hue while a colour has none, such as black.
    hsv: Cell<Hsv>,
    wheel: Cell<i32>,
    right_down: Cell<bool>,
    bar_origin: Cell<Option<Point>>,
    bar_drag: Cell<Option<Point>>,
    pressed: Cell<Option<Button>>,
    pending: Cell<Option<Button>>,
    recognition: Cell<Recognition>,
    scroll: Cell<bool>,
    record: Cell<bool>,
    /// A GIF is being made, and there is no recording meanwhile.
    pub making: Cell<bool>,
    paused: Cell<bool>,
    #[cfg(test)]
    away: Cell<bool>,
    topmost: bool,
    controller: RefCell<Capture<crate::save::Job>>,
    number: Number,
    /// Was in use when this began.
    program: Option<ProgramName>,
    recovery: Cell<bool>,
    #[cfg(feature = "shot-test-actions")]
    fail_output: Cell<bool>,
    trigger: HWND,
    primary: HWND,
    close: Cell<bool>,
    error: Cell<Option<Notice>>,
    check_layout: Cell<bool>,
    #[cfg(feature = "shot-test-actions")]
    simulate_change: Cell<bool>,
    #[cfg(feature = "shot-test-actions")]
    frozen_at: u64,
}

pub(crate) fn snapshot() -> Result<Layout, Notice> {
    let displays = enumerate_displays()?;
    let monitors = displays
        .monitors()
        .iter()
        .map(|m| Monitor {
            rect: m.monitor,
            dpi: m.dpi,
        })
        .collect();
    Layout::new(monitors).ok_or(Notice::CaptureFailed)
}

fn register() -> Result<(), Notice> {
    static REGISTERED: OnceLock<()> = OnceLock::new();
    if REGISTERED.get().is_none() {
        unsafe {
            let class = WNDCLASSW {
                style: CS_DBLCLKS,
                hInstance: GetModuleHandleW(None)
                    .map_err(|_| Notice::CaptureFailed)?
                    .into(),
                lpszClassName: CLASS,
                lpfnWndProc: Some(proc),
                ..Default::default()
            };
            if RegisterClassW(&class) == 0 {
                return Err(Notice::OutOfMemory);
            }
        }
        let _ = REGISTERED.set(());
    }
    Ok(())
}

fn shot(program: Option<ProgramName>) -> Taken {
    Taken {
        kind: Kind::Shot,
        program,
    }
}

fn changed(marks: Marks) -> Notice {
    Notice::DisplayChanged {
        discarded_marks: marks.unexported,
    }
}

impl Overlay {
    pub fn open(
        trigger: u64,
        purpose: Purpose,
        settings: &Settings,
        prefs: AnnotatePrefs,
        pins: &[(HWND, DesktopRect)],
        program: Option<ProgramName>,
        controls: &mut Reader,
    ) -> Result<Option<Rc<Self>>, Notice> {
        let began = Instant::now();
        if !capture::input_desktop() {
            return Ok(None);
        }
        let layout = snapshot()?;
        let mut windows = None;
        let read_windows = || {
            if settings.detect_windows {
                windows = capture::windows::snapshot(&layout, pins)?;
            }
            Ok(())
        };
        let Some(frozen) = capture::freeze_after(read_windows)? else {
            return Ok(None);
        };
        #[cfg(feature = "shot-test-actions")]
        let frozen_at = crate::platform::now();
        // As close to the pixels as possible. Nothing below waits for it.
        let reading = windows
            .as_ref()
            .filter(|_| settings.detect_controls)
            .and_then(|w| controls.start(&layout, w, cursor(), began, crate::platform::is_host));
        if !frozen
            .screens()
            .map(|(r, _)| r)
            .eq(layout.monitors().iter().map(|m| m.rect))
        {
            return Err(changed(Marks::default()));
        }
        register()?;
        let trigger = HWND(trigger as *mut _);
        let mut panes = Vec::new();
        panes
            .try_reserve_exact(layout.monitors().len())
            .map_err(|_| Notice::OutOfMemory)?;
        let mut primary = None;
        // All windows stay hidden until every allocation and first frame
        // succeeds. Dropping a partial set rolls back without activation.
        unsafe {
            let instance = GetModuleHandleW(None).map_err(|_| Notice::CaptureFailed)?;
            let target = MonitorFromWindow(trigger, MONITOR_DEFAULTTOPRIMARY);
            for (&monitor, (r, src)) in layout.monitors().iter().zip(frozen.screens()) {
                let frame = Frame::new(monitor, src)?;
                let window = Window(
                    CreateWindowExW(
                        WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
                        CLASS,
                        None,
                        WS_POPUP,
                        r.left,
                        r.top,
                        r.width(),
                        r.height(),
                        None,
                        None,
                        Some(instance.into()),
                        None,
                    )
                    .map_err(|_| Notice::OutOfMemory)?,
                );
                if MonitorFromWindow(window.0, MONITOR_DEFAULTTONULL) == target {
                    primary = Some(window.0);
                }
                panes.push(Pane {
                    window,
                    monitor,
                    frame: RefCell::new(frame),
                });
            }
        }
        let primary = primary.unwrap_or(panes[0].window.0);
        let loupe = loupe::Loupe::new(settings, &layout)?;
        let mut overlay = Self::new(layout, purpose, frozen, primary, settings, prefs);
        overlay.loupe = loupe;
        overlay.program = program;
        if let Some(windows) = windows {
            overlay.detect_windows(&windows.list)?;
        }
        if let Some(reading) = &reading {
            reading.wake(primary);
        }
        overlay.detect.controls = reading;
        overlay.pick.get_mut().commit = Some(pick::adapter(primary));
        #[cfg(not(feature = "shot-test-actions"))]
        {
            let clipboard = crate::image_clipboard::adapter(primary);
            let options = SaveOptions::from(settings);
            let owner = (primary, overlay.taken());
            overlay.controller = RefCell::new(Capture::new(owner, options, Some(clipboard)));
            overlay.number = crate::image_clipboard::number(primary);
        }
        overlay.trigger = trigger;
        overlay.panes = panes;
        #[cfg(feature = "shot-test-actions")]
        {
            overlay.frozen_at = frozen_at;
        }
        let overlay = Rc::new(overlay);
        if !capture::input_desktop() {
            return Ok(None);
        }
        if overlay.layout_changed()? {
            return Err(changed(Marks::default()));
        }
        // The first frame already has both, before any mouse message.
        let at = cursor();
        overlay.detect.cursor.set(at);
        overlay.update_candidate();
        if let Some(n) = overlay.render_error.take() {
            return Err(n);
        }
        overlay.point_at(at);
        overlay.update_loupe()?;
        ACTIVE.with_borrow_mut(|slot| *slot = Rc::downgrade(&overlay));
        unsafe {
            for pane in &overlay.panes {
                let h = pane.window.0;
                let _ = ShowWindow(h, SW_SHOWNA);
                if !InvalidateRect(Some(h), None, false).as_bool() || !UpdateWindow(h).as_bool() {
                    return Err(Notice::CaptureFailed);
                }
            }
            let _ = SetForegroundWindow(overlay.primary);
            // Report State.overlay only after the first complete composition.
            DwmFlush().map_err(|_| Notice::CaptureFailed)?;
        }
        overlay.detect.unread.set(overlay.panes.len());
        overlay.wake();
        if !capture::input_desktop() {
            return Ok(None);
        }
        if let Some(n) = overlay.error.take() {
            return Err(n);
        }
        Ok(Some(overlay))
    }
}

impl<F: Background> Overlay<F> {
    fn new(
        layout: Layout,
        purpose: Purpose,
        frozen: F,
        primary: HWND,
        settings: &Settings,
        prefs: AnnotatePrefs,
    ) -> Self {
        let mut annotate = AnnotateSession::new(prefs);
        annotate.measure = gdi_text::extent;
        Self {
            primary,
            trigger: HWND::default(),
            panes: Vec::new(),
            frozen,
            region: RefCell::new(Region::new(layout, purpose)),
            purpose,
            loupe: None,
            detect: detect::Detect::default(),
            pick: RefCell::default(),
            annotate: RefCell::new(annotate),
            canvas: RefCell::default(),
            editor: RefCell::default(),
            finish_edit: Cell::default(),
            picker: RefCell::default(),
            confirm: RefCell::default(),
            confirm_requested: Cell::default(),
            confirm_recognition: Cell::default(),
            render_error: Cell::default(),
            view_stale: Cell::default(),
            controller: RefCell::new(Capture::new(
                (primary, shot(None)),
                SaveOptions::from(settings),
                None,
            )),
            number: Box::new(|| None),
            program: None,
            recovery: Cell::new(false),
            toolbar: Cell::new(None),
            glass: RefCell::default(),
            palette: Cell::default(),
            hsv: Cell::default(),
            wheel: Cell::default(),
            right_down: Cell::default(),
            bar_origin: Cell::default(),
            bar_drag: Cell::default(),
            pressed: Cell::new(None),
            pending: Cell::new(None),
            recognition: Cell::default(),
            scroll: Cell::default(),
            record: Cell::default(),
            making: Cell::default(),
            paused: Cell::default(),
            #[cfg(test)]
            away: Cell::default(),
            topmost: settings.topmost,
            #[cfg(feature = "shot-test-actions")]
            fail_output: Cell::new(false),
            close: Cell::new(false),
            error: Cell::new(None),
            check_layout: Cell::new(false),
            #[cfg(feature = "shot-test-actions")]
            simulate_change: Cell::new(false),
            #[cfg(feature = "shot-test-actions")]
            frozen_at: 0,
        }
    }

    /// The window in the foreground, or else the one that was there first.
    fn front(&self) -> HWND {
        let fg = unsafe { GetForegroundWindow() };
        self.panes
            .iter()
            .find(|p| p.window.0 == fg)
            .map_or(self.primary, |p| p.window.0)
    }

    pub fn program(&self) -> Option<ProgramName> {
        self.program.clone()
    }

    fn taken(&self) -> Taken {
        shot(self.program())
    }

    /// The region to go on with as a long picture, once this has finished, and
    /// whether the pin stays on top.
    pub fn scroll(&self) -> Option<(DesktopRect, bool)> {
        let rect = self.region.borrow().rect()?;
        self.scroll.get().then_some((rect, self.topmost))
    }

    /// The region to record, once this has finished.
    pub fn record(&self) -> Option<DesktopRect> {
        let rect = self.region.borrow().rect()?;
        self.record.get().then_some(rect)
    }

    /// The marks on it, with all that was done to them. They go on in the film.
    pub fn take_marks(&self) -> AnnotateSession {
        let mut session = self.annotate.take();
        session.set_tool(None);
        session
    }

    pub fn merge_state(&self, mut state: State) -> State {
        state.unexported_marks = self.annotate.borrow().marks().unexported;
        state.dialog |= self.dialog_open();
        state.overlay = true;
        state.overlay_window = Some(self.front().0 as u64);
        state
    }

    fn layout_changed(&self) -> Result<bool, Notice> {
        let latest = snapshot()?;
        #[cfg(feature = "shot-test-actions")]
        let latest = if self.simulate_change.get() {
            let mut monitors = latest.monitors().to_vec();
            monitors[0].dpi += 1;
            Layout::new(monitors).unwrap()
        } else {
            latest
        };
        Ok(self.region.borrow().layout() != &latest
            || self
                .panes
                .iter()
                .any(|p| unsafe { GetDpiForWindow(p.window.0) } != p.monitor.dpi))
    }

    pub fn finished(
        &self,
        tick: bool,
        output: &mut Output,
        board: &mut PinBoard,
        custom_colors: &mut [u32; 16],
    ) -> Result<bool, Notice> {
        if self.close.get() {
            return Ok(true);
        }
        if let Some(n) = self.error.take() {
            return Err(n);
        }
        if self.check_layout.replace(false)
            || tick
            || self.pending.get().is_some()
            || self.recognizing()
        {
            // Until this turn has seen both the desktop and the same screens.
            self.paused.set(true);
            if !self.on_input_desktop() {
                self.pending.take();
                return Ok(false);
            }
            match self.layout_changed() {
                Ok(true) => return Err(changed(self.annotate.borrow().marks())),
                // Enumeration can straddle a topology change. The next
                // timer compares a fresh snapshot, never a partial one.
                Err(Notice::CaptureFailed) => return Ok(false),
                Ok(false) => self.paused.set(false),
                Err(n) => {
                    crate::report(crate::FromHelper::Notice(n));
                    return Ok(false);
                }
            }
        }
        self.read_boxes();
        self.take_controls();
        self.update_candidate();
        if let Some(n) = self.render_error.take() {
            crate::report(crate::FromHelper::Notice(n));
        }
        if let Err(n) = self.after_input(custom_colors) {
            crate::report(crate::FromHelper::Notice(n));
            return Ok(false);
        }
        if self.close.get() {
            return Ok(true);
        }
        self.update_loupe()?;
        if self.picking() {
            // Escape and a display change were handled above, without a write.
            let notice = self.poll_pick(crate::platform::now());
            let done = matches!(notice, Some(Notice::ColorCopied { .. }));
            if let Some(n) = notice {
                crate::report(crate::FromHelper::Notice(n));
            }
            return Ok(done);
        }
        if self.confirm.borrow().is_some() || self.picker.borrow().is_some() {
            return Ok(false);
        }
        // A failed crop keeps the selection editable for a retry.
        match self.dispatch_output(output, board) {
            Ok(done) => Ok(done),
            Err(notice) => {
                crate::report(ft_shot_core::wire::FromHelper::Notice(notice));
                Ok(false)
            }
        }
    }

    fn repaint_bar(&self, bar: Option<toolbar::Bar>) {
        if let Some(bar) = bar {
            self.repaint(bar.monitor, bar.area());
        }
    }

    fn repaint(&self, monitor: Monitor, rect: DesktopRect) {
        if let Some(p) = self.panes.iter().find(|p| p.monitor == monitor) {
            let dirty = frame::local(rect, p.monitor.rect);
            if !unsafe { InvalidateRect(Some(p.window.0), Some(&dirty), false) }.as_bool() {
                self.error.set(Some(Notice::CaptureFailed));
            }
        }
    }

    fn set_bar(&self, bar: Option<toolbar::Bar>) {
        let old = self.toolbar.replace(bar);
        if old != bar {
            self.repaint_bar(old);
            self.repaint_bar(bar);
        }
    }

    fn button(&self, at: Point) -> Option<Button> {
        toolbar::hit(self.toolbar.get()?, at)
    }

    fn busy(&self) -> bool {
        self.pending.get().is_some()
            || self.controller.borrow().busy()
            || self.dialog_open()
            || self.picking()
            || self.recognizing()
    }

    fn select(&self, action: Selection) {
        let rect = self.region.borrow().rect();
        if action == Selection::Toolbar {
            self.select_bar_for(rect);
        } else if output::available(action) {
            self.queue(Button::Output(action));
        }
    }

    fn queue(&self, request: Button) {
        if !self.busy() && self.region.borrow().rect().is_some() && !self.close.get() {
            if matches!(request, Button::Output(_) | Button::SaveAs) && self.refresh_stale_view() {
                return;
            }
            // The outer pump owns allocation and publication, including for
            // synchronous messages dispatched inside GetMessage.
            self.pending.set(Some(request));
            self.wake();
        }
    }

    fn wake(&self) {
        unsafe {
            let _ = PostMessageW(Some(self.primary), WM_NULL, WPARAM(0), LPARAM(0));
        }
    }

    fn input(&self, input: Input) {
        self.detect.picked.set(false);
        if !self.bar_input(input) {
            self.canvas_input(input);
        }
        self.sync_bar();
    }

    fn canvas_input(&self, input: Input) {
        if self.close.get()
            || self.dialog_open()
            || (self.busy() && !matches!(input, Input::Cancel | Input::Escape | Input::CaptureLost))
        {
            return;
        }
        if self.recognizing()
            && self.purpose != Purpose::Ocr
            && matches!(input, Input::Cancel | Input::Escape)
        {
            // Back to the marks. Only the next one closes the capture.
            self.start_over();
            return;
        }
        if self.tool_input(input) {
            return;
        }
        let (old, new, effect, dragging, picked) = {
            let mut region = self.region.borrow_mut();
            let old = region.rect();
            let candidate = match input {
                Input::Up(at) => region.candidate(at),
                _ => None,
            };
            let effect = region.input(input, self.annotate.borrow().marks());
            let new = region.rect();
            let picked = candidate.is_some() && candidate == new;
            (old, new, effect, region.dragging(), picked)
        };
        if old != new {
            self.bar_origin.take();
            self.annotate.borrow_mut().on_selection_changed();
            self.canvas.replace(canvas::Canvas::default());
        }
        if effect == Effect::ConfirmDiscard {
            self.annotate.borrow_mut().cancel_drag();
            self.redraw(new);
            self.confirm_requested.set(true);
            self.pending.take();
            self.pressed.take();
            self.release();
            return;
        }
        if matches!(effect, Effect::Close | Effect::Record) {
            self.record.set(effect == Effect::Record);
            self.release();
            self.close.set(true);
            return;
        }
        if !dragging {
            self.release();
        }
        if let Effect::Selected(action) = effect {
            self.select(action);
        } else if self.toolbar.get().is_some() && old != new {
            self.select_bar_for(new);
        }
        if effect == Effect::Recognize {
            self.ask_recognition();
        }
        if old != new || effect == Effect::Recognize {
            self.redraw(old);
        }
        // Last, because losing the mouse capture above is an input as well.
        let toolbar = effect == Effect::Selected(Selection::Toolbar);
        self.detect.picked.set(picked && toolbar);
    }

    fn release(&self) {
        unsafe {
            let captured = GetCapture();
            if self.panes.iter().any(|p| p.window.0 == captured) {
                let _ = ReleaseCapture();
            }
        }
    }

    // Consume the request even on recovery. The user must see the new
    // pixels before confirming an export, especially after undoing a mask.
    fn refresh_stale_view(&self) -> bool {
        if !self.view_stale.get() {
            return false;
        }
        let rect = self.region.borrow().rect();
        if self.toolbar.get().is_none() {
            self.select_bar_for(rect);
        }
        self.redraw(rect);
        true
    }

    fn redraw(&self, old: Option<DesktopRect>) {
        // A partial update may have left an older selection on another pane.
        let retry = self.view_stale.replace(true);
        let old = if retry {
            Some(self.region.borrow().layout().bounds())
        } else {
            // Never both. Only one of them is on screen at a time.
            old.or(self.detect.shown.get())
        };
        self.repaint_bar(self.toolbar.get());
        let selection = self.region.borrow().rect();
        let candidate = self.candidate();
        let new = selection.or(candidate);
        let mut canvas = self.canvas.borrow_mut();
        let session = self.annotate.borrow();
        let focus = selection
            .filter(|_| !self.recognizing())
            .and_then(|rect| focus(rect, &session));
        let image = if let Some(rect) = selection {
            match canvas.render(rect, &session, |r| self.frozen.copy_rect(r)) {
                Ok(image) => image,
                Err(n) => {
                    self.render_error.set(Some(n));
                    return;
                }
            }
        } else {
            None
        };
        let outline = match selection {
            None => Outline::Candidate,
            _ if self.recognizing() => Outline::Recognizing,
            _ if session.marks().locked => Outline::Locked,
            _ => Outline::Selection,
        };
        for (pane, (_, src)) in self.panes.iter().zip(self.frozen.screens()) {
            let mut frame = pane.frame.borrow_mut();
            frame.focus = focus.clone();
            let update = frame.render(src, self.region.borrow().layout(), old, new, image, outline);
            match update {
                Ok(Some(rect)) => unsafe {
                    if !InvalidateRect(Some(pane.window.0), Some(&rect), false).as_bool() {
                        self.error.set(Some(Notice::CaptureFailed));
                        return;
                    }
                },
                Ok(None) => (),
                Err(n) => {
                    self.render_error.set(Some(n));
                    return;
                }
            }
        }
        if retry {
            drop(session);
            drop(canvas);
            for pane in &self.panes {
                if !unsafe { UpdateWindow(pane.window.0) }.as_bool() {
                    self.error.set(Some(Notice::CaptureFailed));
                    return;
                }
            }
        }
        if let Some(error) = self.error.take() {
            self.error.set(Some(error));
            return;
        }
        self.view_stale.set(false);
        self.detect.shown.set(candidate);
    }

    fn select_bar_for(&self, rect: Option<DesktopRect>) {
        let bar = rect.and_then(|r| {
            toolbar::for_purpose(
                self.region.borrow().layout(),
                r,
                self.recovery.get(),
                self.purpose,
            )
        });
        if let Some(bar) = bar {
            self.annotate.borrow_mut().reach = frame::px(bar.monitor.dpi, 6);
        }
        if let (Some(bar), Some(origin)) = (bar, self.bar_origin.get()) {
            self.move_bar(bar, origin);
        } else {
            self.set_bar(bar);
        }
        self.sync_bar();
    }

    fn move_bar(&self, bar: toolbar::Bar, origin: Point) {
        let bar = bar.at(origin);
        self.bar_origin.set(Some(Point {
            x: bar.rect.left,
            y: bar.rect.top,
        }));
        self.set_bar(Some(bar));
    }

    /// Whether a press here moves the toolbar.
    fn grips(&self, at: Point) -> bool {
        self.toolbar.get().is_some_and(|bar| bar.grips(at))
    }

    fn bar_input(&self, input: Input) -> bool {
        if let Some(offset) = self.bar_drag.get() {
            match input {
                Input::Move(at) | Input::Up(at) => {
                    if let Some(bar) = self.toolbar.get().filter(|_| !self.busy()) {
                        self.move_bar(
                            bar,
                            Point {
                                x: at.x - offset.x,
                                y: at.y - offset.y,
                            },
                        );
                    }
                    if matches!(input, Input::Move(_)) {
                        return true;
                    }
                }
                Input::CaptureLost | Input::Escape | Input::Cancel => (),
                _ => return true,
            }
            self.bar_drag.take();
            self.release();
            return !matches!(input, Input::Escape | Input::Cancel);
        }
        if let Input::Down(at) | Input::DoubleClick(at) = input {
            if let Some(bar) = self.toolbar.get().filter(|bar| bar.grips(at)) {
                if !self.busy() && !self.close.get() {
                    self.finish_edit.set(true);
                    self.bar_drag.set(Some(bar.rect.local(at)));
                }
                return true;
            }
        }
        false
    }

    fn key(&self, key: VIRTUAL_KEY, ctrl: bool, shift: bool) {
        if self.dialog_open()
            || self.annotate.borrow().marks().text_editing
            || ((self.pressed.get().is_some() || self.bar_drag.get().is_some()) && key != VK_ESCAPE)
        {
            return;
        }
        if key == VK_ESCAPE && self.close_palette() {
            return;
        }
        if self.annotate.borrow().dragging() && key == VK_RETURN {
            let Some(at) = cursor() else {
                return;
            };
            let stale = self.view_stale.get();
            self.input(Input::Up(at));
            if stale {
                return;
            }
        }
        if ctrl && matches!(key, VK_Z | VK_Y) {
            let button = if key == VK_Y || shift {
                Button::Redo
            } else {
                Button::Undo
            };
            if self.enabled(button) {
                self.history(button);
            }
            return;
        }
        if self.annotate.borrow().dragging() && !matches!(key, VK_ESCAPE | VK_RETURN) {
            return;
        }
        if !ctrl && self.layer_key(key, shift) {
            return;
        }
        let input = match key {
            VK_ESCAPE => Input::Escape,
            VK_RETURN => Input::Enter,
            VK_A if ctrl => {
                let Some(p) = cursor() else { return };
                Input::SelectAll(p)
            }
            _ if ctrl => return,
            _ => Input::Arrow {
                shift,
                direction: match key {
                    VK_LEFT => Direction::Left,
                    VK_RIGHT => Direction::Right,
                    VK_UP => Direction::Up,
                    VK_DOWN => Direction::Down,
                    _ => return,
                },
            },
        };
        self.input(input);
    }
}

impl<F> Drop for Overlay<F> {
    fn drop(&mut self) {
        // Revoke the worker before its owner HWND or original pixels go away.
        self.controller.get_mut().invalidate();
        self.picker.get_mut().take();
        self.confirm.get_mut().take();
        self.editor.get_mut().take();
        // https://learn.microsoft.com/windows/win32/api/winuser/nf-winuser-setforegroundwindow
        unsafe {
            let foreground = GetForegroundWindow();
            if self.panes.iter().any(|p| p.window.0 == foreground)
                && IsWindow(Some(self.trigger)).as_bool()
            {
                let _ = SetForegroundWindow(self.trigger);
            }
        }
    }
}

fn cursor() -> Option<Point> {
    let mut p = POINT::default();
    unsafe { GetCursorPos(&mut p) }.ok()?;
    Some(Point { x: p.x, y: p.y })
}

/// What to show of the layer at hand: a mark on its way always has a border,
/// also a redaction, whose own edge can be hard to see.
pub(crate) fn focus(selection: DesktopRect, session: &AnnotateSession) -> Option<Focus> {
    let at = |p: LocalPoint| {
        let LocalPoint { x, y } = p;
        selection.desktop(Point { x, y })
    };
    let boxed = |r: LocalRect| {
        let (a, b) = (
            at(LocalPoint {
                x: r.left,
                y: r.top,
            }),
            at(LocalPoint {
                x: r.right,
                y: r.bottom,
            }),
        );
        DesktopRect {
            left: a.x,
            top: a.y,
            right: b.x,
            bottom: b.y,
        }
    };
    if let Some(draft) = session.draft() {
        let Draft::Shape(mark) = draft else {
            return None;
        };
        return mark.is_mask().then(|| Focus {
            bounds: Some(boxed(mark.bounds(session.measure))),
            handles: Vec::new(),
        });
    }
    let mark = session.selected_layer()?;
    // Around a stroke, not on top of its colour.
    let by = if mark.is_mask() { 0 } else { session.reach / 3 };
    let around = |r: DesktopRect| DesktopRect {
        left: r.left - by,
        top: r.top - by,
        right: r.right + by,
        bottom: r.bottom + by,
    };
    Some(Focus {
        bounds: (!mark.is_line()).then(|| around(boxed(mark.bounds(session.measure)))),
        handles: mark.handles().into_iter().map(|(_, p)| at(p)).collect(),
    })
}

pub(crate) fn layer_shape(grip: Grip) -> PCWSTR {
    match grip {
        Grip::Move => IDC_SIZEALL,
        Grip::Start | Grip::End => IDC_CROSS,
        Grip::Side { x: 0, .. } => IDC_SIZENS,
        Grip::Side { y: 0, .. } => IDC_SIZEWE,
        Grip::Side { x, y } if x == y => IDC_SIZENWSE,
        Grip::Side { .. } => IDC_SIZENESW,
    }
}

fn shape(hit: Hit) -> PCWSTR {
    match hit {
        Hit::Outside => IDC_CROSS,
        Hit::Interior => IDC_SIZEALL,
        Hit::Left | Hit::Right => IDC_SIZEWE,
        Hit::Top | Hit::Bottom => IDC_SIZENS,
        Hit::TopLeft | Hit::BottomRight => IDC_SIZENWSE,
        Hit::TopRight | Hit::BottomLeft => IDC_SIZENESW,
    }
}

// https://learn.microsoft.com/windows/win32/inputdev/wm-mousemove
fn point(screen: DesktopRect, l: LPARAM) -> Point {
    screen.desktop(Point {
        x: l.0 as i16 as i32,
        y: (l.0 >> 16) as i16 as i32,
    })
}

unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let Some(overlay) = ACTIVE.with_borrow(Weak::upgrade) else {
        return crate::session_message(h, m, w, l);
    };
    let Some(pane) = overlay.panes.iter().find(|p| p.window.0 == h) else {
        return crate::session_message(h, m, w, l);
    };
    let at = || point(pane.monitor.rect, l);
    // Hovering only moves the loupe and the candidate. The selection still
    // needs a held button.
    if matches!(
        m,
        WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_LBUTTONUP | WM_LBUTTONDBLCLK
    ) {
        overlay.point_at(Some(at()));
        overlay.detect.cursor.set(Some(at()));
    }
    // A press on the toolbar never gets to input().
    if m == WM_LBUTTONDOWN {
        overlay.detect.picked.set(false);
    }
    match m {
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(h, &mut ps);
            let frame = pane.frame.borrow();
            let dirty = DesktopRect {
                left: ps.rcPaint.left,
                top: ps.rcPaint.top,
                right: ps.rcPaint.right,
                bottom: ps.rcPaint.bottom,
            };
            let bar = overlay.toolbar.get().filter(|p| {
                let area = frame::local(p.area(), pane.monitor.rect);
                let area = DesktopRect {
                    left: area.left,
                    top: area.top,
                    right: area.right,
                    bottom: area.bottom,
                };
                p.monitor == pane.monitor && area.intersection(dirty).is_some()
            });
            if dc.is_invalid()
                || !overlay.paint_loupe(dc, pane.monitor)
                || bar.is_some_and(|p| !toolbar::paint(dc, p, &frame, &overlay))
                || !frame.present(dc, ps.rcPaint)
            {
                overlay.error.set(Some(Notice::CaptureFailed));
            }
            let _ = EndPaint(h, &ps);
        }
        WM_SETCURSOR => {
            let icon = cursor().map_or(IDC_CROSS, |p| match overlay.button(p) {
                _ if overlay.grips(p) && !overlay.busy() => IDC_SIZEALL,
                Some(button) if overlay.enabled(button) => IDC_HAND,
                Some(_) => IDC_ARROW,
                None if overlay.recognizing() => IDC_ARROW,
                None if overlay.layer_grip(p).is_some() => {
                    overlay.layer_grip(p).map_or(IDC_CROSS, layer_shape)
                }
                None if overlay.annotate.borrow().marks().tool_selected
                    || overlay.annotate.borrow().marks().locked =>
                {
                    IDC_CROSS
                }
                None => shape(overlay.region.borrow().hit(p)),
            });
            if let Ok(c) = LoadCursorW(None, icon) {
                SetCursor(Some(c));
            }
            return LRESULT(1);
        }
        // https://learn.microsoft.com/windows/win32/api/winuser/nf-winuser-setcapture
        WM_MOUSEACTIVATE if overlay.dialog_open() => {
            if let Some(dialog) = overlay.confirm.borrow().as_ref() {
                dialog.raise();
            }
            return LRESULT(MA_NOACTIVATEANDEAT as isize);
        }
        WM_MOUSEACTIVATE if overlay.annotate.borrow().marks().text_editing => {
            return LRESULT(MA_NOACTIVATE as isize);
        }
        WM_LBUTTONDBLCLK if overlay.double_click() => (),
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK if overlay.button(at()).is_some() => {
            let button = overlay.button(at()).filter(|b| overlay.enabled(*b));
            let Some(button) = button else {
                overlay.finish_edit.set(true);
                return LRESULT(0);
            };
            SetCapture(h);
            if GetCapture() == h {
                overlay.pressed.set(Some(button));
                if button.slides() {
                    overlay.finish_edit.set(true);
                    overlay.slide(button, at());
                }
                overlay.repaint_bar(overlay.toolbar.get());
            }
        }
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK
            if !overlay.busy()
                && (m == WM_LBUTTONDOWN
                    || overlay.grips(at())
                    || overlay.annotate.borrow().marks().tool_selected) =>
        {
            SetCapture(h);
            if GetCapture() == h {
                if !overlay.grips(at()) {
                    overlay.close_palette();
                }
                overlay.input(Input::Down(at()));
            }
        }
        WM_MOUSEMOVE
            if w.0 & MK_LBUTTON != 0 && GetCapture() == h && overlay.pressed.get().is_none() =>
        {
            overlay.input(Input::Move(at()))
        }
        WM_MOUSEMOVE => match overlay.pressed.get().filter(|b| b.slides()) {
            Some(button) if GetCapture() == h => overlay.slide(button, at()),
            _ => overlay.hover(at()),
        },
        // On release, or the menu of the window below would open.
        WM_RBUTTONDOWN | WM_RBUTTONDBLCLK => overlay.right_down.set(true),
        WM_RBUTTONUP if overlay.right_down.take() => overlay.dismiss(),
        WM_MOUSEWHEEL => overlay.turn_wheel((w.0 >> 16) as i16 as i32),
        WM_LBUTTONUP if overlay.pressed.get().is_some() => {
            overlay.finish_edit.set(true);
            let pressed = overlay.pressed.take();
            if GetCapture() == h {
                let _ = ReleaseCapture();
                if pressed.is_some_and(Button::slides) {
                    overlay.annotate.borrow_mut().end_change();
                } else if pressed == overlay.button(at()) {
                    match pressed {
                        Some(Button::Cancel) => overlay.cancel(),
                        Some(button) if button.enabled() => overlay.queue(button),
                        _ => (),
                    }
                }
            }
            overlay.repaint_bar(overlay.toolbar.get());
        }
        WM_LBUTTONUP => overlay.input(Input::Up(at())),
        WM_LBUTTONDBLCLK => overlay.input(Input::DoubleClick(at())),
        WM_CANCELMODE | WM_CAPTURECHANGED => {
            if overlay.pressed.take().is_some() {
                overlay.annotate.borrow_mut().end_change();
                overlay.repaint_bar(overlay.toolbar.get());
            }
            overlay.input(Input::CaptureLost)
        }
        // Holding Enter through a failed redraw is still a single confirmation.
        WM_KEYDOWN if w.0 == VK_RETURN.0 as usize && l.0 & (1 << 30) != 0 => (),
        WM_KEYDOWN if w.0 == VK_C.0 as usize && pick::chord() => {
            // The outer pump makes the first attempt right after this message.
            if overlay.pick_color(l.0 & (1 << 30) != 0, pick::mouse_down()) {
                SetTimer(Some(h), pick::TIMER, USER_TIMER_MINIMUM, None);
            }
        }
        // https://learn.microsoft.com/windows/win32/api/winuser/nf-winuser-settimer
        WM_TIMER if w.0 == pick::TIMER => {
            if !overlay.picking() {
                let _ = KillTimer(Some(h), pick::TIMER);
            }
        }
        WM_TIMER if w.0 == output::TIMER => {
            let _ = KillTimer(Some(h), output::TIMER);
        }
        WM_KEYDOWN => overlay.key(
            VIRTUAL_KEY(w.0 as u16),
            GetKeyState(VK_CONTROL.0 as i32) < 0,
            GetKeyState(VK_SHIFT.0 as i32) < 0,
        ),
        WM_CLOSE => overlay.cancel(),
        // Also sent when nothing moved or scaled, such as for a new refresh
        // rate. The frozen image still fits then, so compare before closing.
        WM_DISPLAYCHANGE | WM_DPICHANGED | WM_SETTINGCHANGE => overlay.check_layout.set(true),
        #[cfg(feature = "shot-test-actions")]
        probe::QUERY | probe::KEY | probe::CHANGE | probe::FAIL_OUTPUT => {
            return probe::handle(&overlay, m, w, l)
        }
        _ => return crate::session_message(h, m, w, l),
    }
    LRESULT(0)
}
