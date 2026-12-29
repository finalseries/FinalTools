//! What the mouse does on the bar of a recording and over the region while
//! marks are made. The window procedures only leave notes here, in the order
//! things happened.
use ft_shot_core::region::Point;
use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
};
use windows::{
    core::PCWSTR,
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM},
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

// https://learn.microsoft.com/windows/win32/inputdev/wm-mousemove
const MK_SHIFT: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum On {
    Region,
    /// Also what belongs to the bar: the panel and the notes.
    Bar,
}

/// Places are on the desktop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Heard {
    /// With whether Shift was held.
    Down(Point, bool),
    Move(Point, bool),
    Up(Point, bool),
    /// The right button was pressed and let go.
    Right,
    Wheel(i32),
    /// The mouse went elsewhere, perhaps while a button was held.
    Lost,
    /// It is not over the window any more.
    Left,
}

#[derive(Default)]
struct Notes {
    heard: RefCell<VecDeque<(On, Heard)>>,
    right: Cell<bool>,
    shape: Cell<Option<PCWSTR>>,
}

thread_local! {
    static NOTES: Notes = Notes::default();
}

pub fn note(on: On, heard: Heard) {
    NOTES.with(|n| n.heard.borrow_mut().push_back((on, heard)));
}

/// All since the last call.
pub fn take() -> VecDeque<(On, Heard)> {
    NOTES.with(|n| n.heard.take())
}

pub fn forget() {
    NOTES.with(|n| {
        n.heard.borrow_mut().clear();
        n.right.take();
        n.shape.take();
    });
}

/// What the pointer looks like from now on, also if it does not move again.
pub fn point(shape: PCWSTR) {
    if NOTES.with(|n| n.shape.replace(Some(shape))) != Some(shape) {
        wear(shape);
    }
}

// https://learn.microsoft.com/windows/win32/api/winuser/nf-winuser-setcursor
fn wear(shape: PCWSTR) {
    // SAFETY: the shapes are those of Windows, which nobody has to free.
    unsafe {
        if let Ok(shape) = LoadCursorW(None, shape) {
            SetCursor(Some(shape));
        }
    }
}

/// For the procedure of a window. None if the message is not about the mouse.
pub fn hear(on: On, h: HWND, m: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
    let at = || {
        let mut at = POINT {
            x: l.0 as i16 as i32,
            y: (l.0 >> 16) as i16 as i32,
        };
        // SAFETY: the point is of our own.
        let _ = unsafe { ClientToScreen(h, &mut at) };
        Point { x: at.x, y: at.y }
    };
    let shift = w.0 & MK_SHIFT != 0;
    match m {
        WM_MOUSEACTIVATE => return Some(LRESULT(MA_NOACTIVATE as isize)),
        WM_LBUTTONDOWN => {
            // A release beside the window has to come here as well.
            unsafe { SetCapture(h) };
            note(on, Heard::Down(at(), shift));
        }
        WM_MOUSEMOVE => {
            note(on, Heard::Move(at(), shift));
            if on == On::Bar {
                let mut track = TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: h,
                    dwHoverTime: 0,
                };
                let _ = unsafe { TrackMouseEvent(&mut track) };
            }
        }
        WM_LBUTTONUP => {
            note(on, Heard::Up(at(), shift));
            let _ = unsafe { ReleaseCapture() };
        }
        // On release, or the menu of the program below would open.
        WM_RBUTTONDOWN => NOTES.with(|n| n.right.set(true)),
        WM_RBUTTONUP => {
            if NOTES.with(|n| n.right.take()) {
                note(on, Heard::Right);
            }
        }
        WM_CAPTURECHANGED => note(on, Heard::Lost),
        WM_MOUSELEAVE => note(on, Heard::Left),
        // https://learn.microsoft.com/windows/win32/inputdev/wm-mousewheel
        WM_MOUSEWHEEL => note(on, Heard::Wheel((w.0 >> 16) as i16 as i32)),
        WM_SETCURSOR => {
            wear(NOTES.with(|n| n.shape.get()).unwrap_or(IDC_ARROW));
            return Some(LRESULT(1));
        }
        _ => return None,
    }
    Some(LRESULT(0))
}
