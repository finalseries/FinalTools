//! 长截图: the user scrolls, and this reads the region again and again and puts
//! the frames together. It sends no input, hooks nothing and asks no other
//! program anything. The screen stays live, so the border and the bar are
//! windows of their own beside the region, which never take the focus.
mod bar;
mod preview;
mod progress;
mod reader;
#[cfg(test)]
mod tests;

use crate::{
    capture,
    overlay::snapshot,
    pin_window::{upload, Class, PinBoard, Window},
    platform::{escape_to_host, host_in_front},
};
use bar::{Button, Place};
use ft_shot_core::{
    notice::Notice,
    pin::PinPlacement,
    region::{DesktopRect, Layout, Point},
    wire::State,
};
use progress::{Progress, Status};
use reader::{Frame, Reader};
use std::{cell::Cell, sync::OnceLock};
use windows::{
    core::{s, w, PCWSTR},
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM},
        Graphics::Dwm::DwmFlush,
        System::{
            LibraryLoader::{GetModuleHandleW, GetProcAddress},
            SystemInformation::OSVERSIONINFOW,
        },
        UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
};

const CLASS: PCWSTR = w!("FinalTools.Screenshot.Scroll");
const TIMER: usize = 1;
const ESCAPE: i32 = 1;
/// Between two pictures of the preview, in milliseconds.
const PREVIEW: u64 = 80;
/// Of a side of the region. Less leaves too little to compare.
const LEAST: i32 = 64;

thread_local! {
    /// There is one bar at a time. Its window procedure only leaves a note.
    static PLACE: Cell<Option<Place>> = const { Cell::new(None) };
    static DOWN: Cell<Option<Button>> = const { Cell::new(None) };
    static CHOICE: Cell<Option<Button>> = const { Cell::new(None) };
}

/// Whether a window can be left out of what is read from the screen. Before
/// Windows 10 version 2004 there would be a black area instead.
// https://learn.microsoft.com/windows/win32/api/winuser/nf-winuser-setwindowdisplayaffinity
fn can_leave_out() -> bool {
    static BUILD: OnceLock<u32> = OnceLock::new();
    // https://learn.microsoft.com/windows/win32/devnotes/rtlgetversion
    let build = BUILD.get_or_init(|| unsafe {
        type Version = unsafe extern "system" fn(*mut OSVERSIONINFOW) -> i32;
        let mut info = OSVERSIONINFOW {
            dwOSVersionInfoSize: size_of::<OSVERSIONINFOW>() as u32,
            ..Default::default()
        };
        let address = GetModuleHandleW(w!("ntdll.dll"))
            .ok()
            .and_then(|ntdll| GetProcAddress(ntdll, s!("RtlGetVersion")));
        // SAFETY: the documented signature of this function.
        let version = address.map(|f| std::mem::transmute::<_, Version>(f));
        match version {
            Some(version) if version(&mut info) == 0 => info.dwBuildNumber,
            _ => 0,
        }
    });
    *build >= 19_041
}

fn placed(layout: &Layout, region: DesktopRect) -> Option<Place> {
    bar::place(layout, region).filter(|p| !p.inside || can_leave_out())
}

/// Whether a region is large enough, with a place for the bar.
pub fn possible(layout: &Layout, region: DesktopRect) -> bool {
    region.width().min(region.height()) >= LEAST && placed(layout, region).is_some()
}

pub struct Scrolling {
    region: DesktopRect,
    layout: Layout,
    topmost: bool,
    progress: Progress,
    place: Place,
    bar: Window,
    _border: Vec<Window>,
    /// Esc comes here and not to the program with the keyboard, unless that is
    /// the host: its prompt about this very screenshot takes Esc for itself.
    escape: bool,
    /// Whether it was last asked for. False while the host is in front.
    wanted: bool,
    shown: Option<Status>,
    /// What was missing when 完成 was last pressed and refused. The bar can
    /// have failed to show it, and the second press counts all the same.
    asked: Option<Status>,
    reader: Reader,
    /// None if there is no room, or if it would be in the frames.
    preview: Option<(preview::Place, Window)>,
    /// The length of the picture in it, and whether the end was lost.
    previewed: Option<(usize, bool)>,
    /// When it can be drawn again.
    next: u64,
}

impl Drop for Scrolling {
    fn drop(&mut self) {
        PLACE.set(None);
        // It was registered for the window that goes next.
        self.leave_escape();
    }
}

impl Scrolling {
    /// Call when the capture screen is gone and the pins are hidden.
    pub fn open(region: DesktopRect, topmost: bool) -> Result<Self, Notice> {
        let layout = snapshot()?;
        let place = placed(&layout, region).ok_or(Notice::CaptureFailed)?;
        static REGISTERED: Class = Class::new();
        REGISTERED.register(CLASS, Some(proc))?;
        let mut border = Vec::new();
        for r in bar::border(region, place.dpi) {
            let window = Window::new(CLASS, WS_EX_TOPMOST | WS_EX_TRANSPARENT)?;
            // As the selection had it: BGRA.
            let color = [240, 200, 40, 255];
            show(
                &window,
                r,
                &color.repeat(r.width() as usize * r.height() as usize),
            )?;
            border.push(window);
        }
        let bar = Window::new(CLASS, WS_EX_TOPMOST)?;
        let left_out = unsafe { SetWindowDisplayAffinity(bar.hwnd(), WDA_EXCLUDEFROMCAPTURE) };
        if place.inside && left_out.is_err() {
            return Err(Notice::CaptureFailed);
        }
        let preview = preview::place(&layout, region, place.rect).and_then(|at| {
            // The wheel goes through it, to the page below.
            let window = Window::new(CLASS, WS_EX_TOPMOST | WS_EX_TRANSPARENT).ok()?;
            let left_out =
                unsafe { SetWindowDisplayAffinity(window.hwnd(), WDA_EXCLUDEFROMCAPTURE) };
            let clear = !at.inside || can_leave_out() && left_out.is_ok();
            clear.then_some((at, window))
        });
        DOWN.set(None);
        CHOICE.set(None);
        PLACE.set(Some(place));
        // One frame without the capture screen, before the first is read.
        unsafe { DwmFlush() }.map_err(|_| Notice::CaptureFailed)?;
        // Before the bar says to scroll, or the top could be gone already. And
        // before the reader begins, or what it has could be older.
        let mut progress = Progress::new(region);
        if let Some(pixels) = capture::read(region)? {
            progress.frame(pixels.as_ref(), crate::now())?;
        }
        let mut this = Self {
            region,
            layout,
            topmost,
            progress,
            place,
            bar,
            _border: border,
            escape: false,
            wanted: false,
            shown: None,
            asked: None,
            reader: Reader::new(region)?,
            preview,
            previewed: None,
            next: 0,
        };
        this.follow_escape();
        if unsafe { SetTimer(Some(this.bar.hwnd()), TIMER, USER_TIMER_MINIMUM, None) } == 0 {
            return Err(Notice::OutOfMemory);
        }
        this.show_status()?;
        Ok(this)
    }

    /// The program below has the keyboard, so Esc comes this way while it
    /// lasts. Another program can hold it already: then there is only the
    /// button, and it does not name the key.
    // https://learn.microsoft.com/windows/win32/api/winuser/nf-winuser-registerhotkey
    fn follow_escape(&mut self) {
        let wanted = !host_in_front();
        if wanted == self.wanted {
            return;
        }
        self.wanted = wanted;
        let before = self.escape;
        if wanted {
            let (bar, key) = (Some(self.bar.hwnd()), VK_ESCAPE.0.into());
            self.escape = unsafe { RegisterHotKey(bar, ESCAPE, MOD_NOREPEAT, key) }.is_ok();
        } else {
            self.leave_escape();
        }
        if self.escape != before {
            // The bar names the key only while it works.
            self.shown = None;
        }
    }

    fn leave_escape(&mut self) {
        if std::mem::take(&mut self.escape) {
            unsafe {
                let _ = UnregisterHotKey(Some(self.bar.hwnd()), ESCAPE);
            }
        }
    }

    pub fn merge_state(&self, mut state: State) -> State {
        // The host asks before it ends one (SC-REQ-1014).
        state.unexported_marks = true;
        state.overlay = true;
        state.overlay_window = Some(self.bar.hwnd().0 as u64);
        state
    }

    /// True once it is over. An error ends it as well.
    pub fn poll(&mut self, tick: bool, board: &mut PinBoard) -> Result<bool, Notice> {
        if CHOICE.get() == Some(Button::Cancel) {
            return Ok(true);
        }
        // The lock screen can have other screens. What counts is what is there
        // when the user is back (SC-EDGE-109).
        if tick && capture::input_desktop() {
            // Enumeration can straddle a change. The next tick looks again.
            if snapshot().is_ok_and(|latest| latest != self.layout) {
                return Err(Notice::DisplayChanged {
                    discarded_marks: false,
                });
            }
        }
        let finish = CHOICE.take() == Some(Button::Finish);
        let progress = &mut self.progress;
        if finish {
            if !self
                .reader
                .last(|frame, last| follow(progress, frame, last))?
            {
                // What was scrolled since then would be missing.
                progress.missed(crate::now());
            }
        } else {
            for frame in self.reader.waiting() {
                follow(progress, frame, false)?;
            }
        }
        if finish {
            let known = [self.shown.as_ref(), self.asked.as_ref()];
            if self.progress.settled(known) {
                if self.finish(board) {
                    return Ok(true);
                }
            } else {
                self.asked = Some(self.progress.status().clone());
            }
        } else if self.asked.as_ref() != Some(self.progress.status()) {
            self.asked = None;
        }
        self.follow_escape();
        // The picture is worth more than what the bar says. It tries again.
        let _ = self.show_status();
        let _ = self.show_preview();
        Ok(false)
    }

    /// Whether there is a pin now. If not, the picture stays, and the user can
    /// try again when less is open, or go on.
    fn finish(&self, board: &mut PinBoard) -> bool {
        let at = PinPlacement::AtDesktop {
            left: self.region.left,
            top: self.region.top,
        };
        // The board reports its own errors.
        let pinned = self
            .progress
            .finish(|image| board.create_pin(image, at, self.topmost).is_ok());
        pinned.unwrap_or_else(|n| {
            crate::report(crate::FromHelper::Notice(n));
            false
        })
    }

    fn show_status(&mut self) -> Result<(), Notice> {
        let status = self.progress.status();
        if self.shown.as_ref() != Some(status) {
            let pixels = self.place.paint(&status.text(), self.escape)?;
            show(&self.bar, self.place.rect, &pixels)?;
            self.shown = Some(status.clone());
        }
        Ok(())
    }

    fn show_preview(&mut self) -> Result<(), Notice> {
        let (Some((place, window)), Some(picture)) = (&self.preview, self.progress.picture())
        else {
            return Ok(());
        };
        let now = crate::now();
        let state = Some((picture.bgra.len(), self.progress.lost()));
        if self.previewed == state || now < self.next {
            return Ok(());
        }
        // Also if it fails, or it would be tried with every frame.
        self.next = now + PREVIEW;
        let pixels = place.paint(picture, self.progress.lost())?;
        show(window, place.rect, &pixels)?;
        self.previewed = state;
        Ok(())
    }
}

/// `last` is for the view that is to be the end of the picture.
fn follow(progress: &mut Progress, frame: Frame, last: bool) -> Result<(), Notice> {
    let now = crate::now();
    match frame {
        Frame::New(pixels) if last => return progress.last_frame(&pixels, now),
        Frame::New(pixels) => return progress.frame(&pixels, now),
        Frame::Same => progress.same(now),
        // There is nothing to go on with later.
        Frame::Failed(n) if !progress.started() => return Err(n),
        Frame::Failed(_) => progress.missed(now),
        // The lock screen or a prompt for rights. It goes on after that.
        Frame::Away if last => progress.missed(now),
        Frame::Away => (),
    }
    Ok(())
}

fn show(window: &Window, r: DesktopRect, bgra: &[u8]) -> Result<(), Notice> {
    let origin = POINT {
        x: r.left,
        y: r.top,
    };
    upload(window.hwnd(), (r.width(), r.height()), bgra, origin, 255)?;
    window.show(true)
}

unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let at = || {
        let at = Point {
            x: l.0 as i16 as i32,
            y: (l.0 >> 16) as i16 as i32,
        };
        PLACE.get().and_then(|p| p.hit(at))
    };
    match m {
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_LBUTTONDOWN => {
            DOWN.set(at());
            // A release beside the bar has to come here as well.
            unsafe { SetCapture(h) };
        }
        WM_LBUTTONUP => {
            let pressed = DOWN.take();
            if pressed.is_some() && pressed == at() {
                CHOICE.set(pressed);
            }
            unsafe {
                let _ = ReleaseCapture();
            }
        }
        WM_CAPTURECHANGED => DOWN.set(None),
        WM_HOTKEY if w.0 == ESCAPE as usize => {
            // The host can have come to the front since the last look. With its
            // window in front, Esc is for that and does not end this
            // (SC-REQ-1009). The user has just called it up to quit, so there
            // it only means 取消, and nothing is lost.
            if host_in_front() {
                escape_to_host();
            } else {
                CHOICE.set(Some(Button::Cancel));
            }
        }
        WM_CLOSE => CHOICE.set(Some(Button::Cancel)),
        // It only wakes the outer loop.
        WM_TIMER => (),
        _ => return unsafe { crate::session_message(h, m, w, l) },
    }
    LRESULT(0)
}
