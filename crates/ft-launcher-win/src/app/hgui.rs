//! The clipboard history's window drawn by GPUI (`ft_ui::history_window`), as the app sees it.
//!
//! It is joined to the app the way the input window is (see `gui`): made hidden once, shown, hidden and placed
//! through its native handle, with the app's procedure in front of GPUI's. What the window tells is queued and
//! handled in a message of the app's own window ([`WM_HISTORY_UI`]), never from inside GPUI's callback; what the app
//! tells the window is left for its next frame. While the window has the keyboard, GPUI's loop takes the messages;
//! when the keyboard leaves it, the own loop is asked for.

use std::collections::VecDeque;
use std::rc::Rc;

use ft_ui::history_window::{self as ui, HistoryEvent, HistoryHandle, HistoryHost};

use super::*;

/// The history window told the app something: the events wait in this thread's queue.
pub(super) const WM_HISTORY_UI: u32 = WM_APP + 33;

thread_local! {
    static WINDOW: RefCell<Option<HistoryHandle>> = const { RefCell::new(None) };
    static EVENTS: RefCell<VecDeque<HistoryEvent>> = const { RefCell::new(VecDeque::new()) };
    /// The scene drawn last: drawn again when a frame is asked for while the app state is in use.
    static LAST_SCENE: RefCell<ui::Scene> = RefCell::new(ui::Scene::default());
    /// GPUI's own procedure of the history window, which ours stands in front of.
    static GPUI_PROC: Cell<WNDPROC> = const { Cell::new(None) };
    /// While the app itself places the window: the rectangle it asked for, which a DPI change then takes instead of
    /// the system's suggestion.
    static PLACING: Cell<Option<RECT>> = const { Cell::new(None) };
}

struct Host;

impl HistoryHost for Host {
    fn scene(&self, _width_px: i32, _height_px: i32, _scale: f32) -> ui::Scene {
        // A hidden history has let go of its rows and its preview: nothing of them is read again for a frame nobody
        // sees, and the pictures of the last showing are not kept for it.
        let scene = with(|a| if a.history.session.visible() { a.history.scene() } else { Some(ui::Scene::default()) });
        match scene {
            Some(Some(scene)) => {
                LAST_SCENE.with(|l| *l.borrow_mut() = scene.clone());
                scene
            }
            _ => LAST_SCENE.with(|l| l.borrow().clone()),
        }
    }

    fn event(&self, event: HistoryEvent) {
        queue(event);
    }
}

fn queue(event: HistoryEvent) {
    EVENTS.with(|q| q.borrow_mut().push_back(event));
    // SAFETY: posting to our own window.
    if unsafe { PostMessageW(Some(handles().hwnd), WM_HISTORY_UI, WPARAM(0), LPARAM(0)) }.is_err() {
        log("history window: an event is queued; its message could not be posted");
    }
}

/// Asks GPUI for the window; it exists, hidden, a moment later. Without it the history cannot be shown, and the
/// program ends as it does without the input window.
pub(super) fn open(cx: &mut ft_ui::gpui::App) {
    ui::open(cx, Rc::new(Host), |opened| match opened {
        Ok(handle) => ready(handle),
        Err(e) => {
            log(&format!("history window: not made ({e:#}); the program ends"));
            // SAFETY: ends this thread's message loop.
            unsafe { PostQuitMessage(0) };
        }
    });
}

/// The window exists, hidden: the app's procedure goes in front of GPUI's.
fn ready(handle: HistoryHandle) {
    let hwnd = HWND(handle.hwnd() as *mut _);
    // SAFETY: our own window on this thread; the procedure it had is kept and called for everything not taken here.
    unsafe {
        let ours: unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT = history_proc;
        let old = SetWindowLongPtrW(hwnd, GWLP_WNDPROC, ours as *const () as isize);
        GPUI_PROC.with(|p| p.set(std::mem::transmute::<isize, WNDPROC>(old)));
        // The frame is worked out again, now that `WM_NCCALCSIZE` is ours.
        let _ = SetWindowPos(hwnd, None, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED);
        // Rounded corners where the system draws them (Windows 11); elsewhere the call fails and the corners are square.
        let round = DWMWCP_ROUND;
        let rounded = DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, std::ptr::from_ref(&round).cast(), std::mem::size_of_val(&round) as u32);
        handle.set_rounded(rounded.is_ok());
        if with(|a| a.detach_input_method).unwrap_or(false) {
            windows::Win32::UI::Input::Ime::ImmAssociateContext(hwnd, windows::Win32::UI::Input::Ime::HIMC::default());
        }
    }
    H.with(|c| c.set(Handles { history: hwnd, ..c.get() }));
    WINDOW.with(|w| *w.borrow_mut() = Some(handle));
    log("history window: made");
    // A summon held until both windows exist is handled from the input window's message, not from inside GPUI.
    // SAFETY: posting to our own window.
    if unsafe { PostMessageW(Some(handles().hwnd), gui::WM_UI, WPARAM(0), LPARAM(0)) }.is_err() {
        log("history window: made; the message that lets a held summon through could not be posted");
    }
}

fn window() -> Option<HistoryHandle> {
    WINDOW.with(|w| w.borrow().clone())
}

/// The window exists and can be shown.
pub(super) fn is_ready() -> bool {
    !handles().history.is_invalid()
}

/// At a summon the search box starts empty (REQ-250), whatever it held: a text typed after the last hide, or an
/// input method's text that was never committed, which is no part of the committed text and is dropped with it.
pub(super) fn clear_text() {
    if let Some(w) = window() {
        w.set_text("");
    }
}

/// The text of the search box as committed.
pub(super) fn set_text(text: &str) {
    if let Some(w) = window() {
        if w.text() != text {
            w.set_text(text);
        }
    }
}

/// The session's picture changed: the next frame asks for it.
pub(super) fn refresh() {
    if let Some(w) = window() {
        w.refresh();
    }
}

/// Whether an input method holds uncommitted text in the search box (REQ-272).
pub(super) fn composing() -> bool {
    window().is_some_and(|w| w.composing())
}

/// Moves and sizes the window, on top, without activating it. A DPI change this causes keeps the rectangle asked
/// for (WIN-03 is about a drag, where the system's suggestion is taken).
pub(super) fn place_at(x: i32, y: i32, width: i32, height: i32) {
    let history = handles().history;
    PLACING.with(|p| p.set(Some(RECT { left: x, top: y, right: x + width, bottom: y + height })));
    // SAFETY: moving our own window; no borrow is held.
    unsafe {
        let _ = SetWindowPos(history, Some(HWND_TOPMOST), x, y, width, height, SWP_NOACTIVATE);
    }
    PLACING.with(|p| p.set(None));
    refresh();
}

/// Shows the window and gives it the foreground and the keyboard (REQ-248); the input window goes when this is the
/// other half of a switch (REQ-255).
pub(super) fn show() {
    let h = handles();
    if let Some(w) = window() {
        w.comes_up();
    }
    // SAFETY: showing and activating our own window; no borrow is held.
    unsafe {
        let _ = ShowWindow(h.history, SW_SHOW);
        let front = SetForegroundWindow(h.history).as_bool();
        if IsWindowVisible(h.input).as_bool() {
            let _ = ShowWindow(h.input, SW_HIDE);
        }
        // The first frame is drawn now, not at the next refresh of the screen.
        let _ = UpdateWindow(h.history);
        trace(|| format!("history shown: foreground taken {front}, foreground now {}", describe(GetForegroundWindow())));
    }
}

/// The window, shown without the keyboard, comes to the front with it, as it is (REQ-248).
pub(super) fn focus() {
    let h = handles();
    refresh();
    // SAFETY: activating our own window; no borrow is held.
    unsafe {
        let front = SetForegroundWindow(h.history).as_bool();
        trace(|| format!("history focused again: foreground taken {front}"));
    }
}

/// [`WM_HISTORY_UI`]: what the window told since the last one, in order.
pub(super) fn drain() {
    while let Some(event) = EVENTS.with(|q| q.borrow_mut().pop_front()) {
        if guarded("history window event", || on_event(event)).is_none() {
            break;
        }
    }
}

fn on_event(event: HistoryEvent) {
    // What was done in a showing that has ended is not for the next one.
    if !history_shown() {
        return;
    }
    match event {
        HistoryEvent::TextChanged(text) => history_dispatch(clip::Event::TextChanged(text)),
        HistoryEvent::Key { key, mods, composing } => {
            if matches!(key, clip::Key::Apps | clip::Key::F10 | clip::Key::M) {
                with(|a| a.menu_at = MenuAt::Row);
            }
            history_dispatch(clip::Event::Key { key, mods, composing });
        }
        // D10: Alt+F4 acts as Esc; the program ends through 退出 alone.
        HistoryEvent::CloseKey => {
            log("history window: Alt+F4, taken as Esc");
            history_dispatch(clip::Event::Key { key: clip::Key::Escape, mods: clip::Mods::NONE, composing: false });
        }
        HistoryEvent::LeftDown { double: false, .. } => {
            with(|a| a.history_pressed = true);
        }
        // A double click on a row takes it as Enter does (REQ-276), when its first press was in the history. The row
        // is the item that was drawn under the pointer: the list may have changed since (REQ-258), and an item that
        // has left it is not replaced by the one now in its place.
        HistoryEvent::LeftDown { row, double: true, .. } => {
            if with(|a| std::mem::take(&mut a.history_pressed)).unwrap_or(false) {
                if let Some(r) = row.and_then(history_row_of) {
                    history_dispatch(clip::Event::RowDoubleClicked(r));
                }
            }
        }
        HistoryEvent::Scrolled(rows) => history_dispatch(clip::Event::Scrolled(rows)),
        HistoryEvent::LeftUp { x, y, row } => history_click(x, y, row),
        // A right-click on a row opens its item menu (REQ-276, REQ-278); anywhere else in the window, the window menu.
        HistoryEvent::RightUp { row, .. } => {
            with(|a| a.menu_at = MenuAt::Pointer);
            match row {
                Some(id) => {
                    if let Some(r) = history_row_of(id) {
                        history_dispatch(clip::Event::RowMenu(r));
                    }
                }
                None => history_window_menu(),
            }
        }
    }
}

unsafe extern "system" fn history_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let handled = guarded("history window message", || on_message(hwnd, msg, wp, lp)).flatten();
    match handled {
        Some(r) => r,
        None => gpui_proc(hwnd, msg, wp, lp),
    }
}

fn gpui_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // SAFETY: the procedure the window had, called with the message as it came.
    unsafe { CallWindowProcW(GPUI_PROC.with(|p| p.get()), hwnd, msg, wp, lp) }
}

/// What the app takes of the history window's messages before GPUI: `Some` when GPUI is not to see the message.
fn on_message(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
    match msg {
        WM_ACTIVATE => {
            let inactive = (wp.0 & 0xFFFF) as u32 == WA_INACTIVE;
            let other = HWND(lp.0 as *mut _);
            if inactive {
                trace(|| format!("history deactivated: to {}", describe(other)));
            }
            // REQ-252. A test build can ask that the next loss of activation leaves the history shown (CW-12).
            if inactive && !modal_open() && !counts_as_ours(other) && history_shown() && !with(|a| std::mem::take(&mut a.history.hold)).unwrap_or(false) {
                // Toward this program's settings window or its notes, once up, the hide waits until that activation has
                // finished (04's D9); every other deactivation is handled here.
                if crate::dialogs::works_like_another(other) {
                    defer_deactivation(Mode::History);
                } else {
                    history_dispatch(clip::Event::Deactivated);
                }
            }
            if !inactive {
                // The history is active again: a deactivation waiting to be settled has nothing left to do.
                SETTLING.with(|s| s.set(None));
            }
            None
        }
        // The whole window is its client area: GPUI would keep a sizing frame's width free on the left, right and
        // bottom, and the window would be that much smaller than the session's layout says.
        WM_NCCALCSIZE if wp.0 != 0 => Some(LRESULT(0)),
        // The keyboard left GPUI's windows: the own loop takes over.
        WM_KILLFOCUS => {
            gui::ask_own_loop();
            None
        }
        // D10: a close asked of the history's window as a window acts as Esc; the program ends through 退出 alone.
        WM_SYSCOMMAND if (wp.0 & 0xFFF0) as u32 == SC_CLOSE => {
            close_asked("SC_CLOSE");
            Some(LRESULT(0))
        }
        WM_CLOSE => {
            close_asked("WM_CLOSE");
            Some(LRESULT(0))
        }
        // The row that moves the window answers as a caption: a double click on it does nothing, and a right-click
        // there opens the window menu, not the system's.
        WM_NCLBUTTONDBLCLK | WM_NCRBUTTONDOWN | WM_CONTEXTMENU => Some(LRESULT(0)),
        WM_NCRBUTTONUP => {
            queue(HistoryEvent::RightUp { x: -1, y: -1, row: None });
            Some(LRESULT(0))
        }
        WM_ENTERSIZEMOVE => {
            gui::grabbed(hwnd);
            None
        }
        WM_EXITSIZEMOVE => {
            let r = gpui_proc(hwnd, msg, wp, lp);
            let mut rc = RECT::default();
            // SAFETY: plain query.
            unsafe {
                let _ = GetWindowRect(hwnd, &mut rc);
            }
            let moved = gui::let_go_elsewhere(&rc);
            refresh_monitors();
            if let Some(monitor) = with(|a| a.monitors.of_window(hwnd)) {
                if history_shown() {
                    history_dispatch(clip::Event::DragEnded { top_left: PointPx { x: rc.left, y: rc.top }, monitor, moved });
                }
            }
            Some(r)
        }
        // Placed by the app onto a monitor with another scale: GPUI learns the scale and keeps the rectangle the app
        // asked for. Dragged there, the system's suggestion stands until the drag ends (WIN-03).
        WM_DPICHANGED => {
            let asked = PLACING.with(|p| p.get())?;
            Some(gpui_proc(hwnd, msg, wp, LPARAM(std::ptr::from_ref(&asked) as isize)))
        }
        _ => None,
    }
}

fn close_asked(how: &str) {
    log(&format!("history window: {how}, taken as Esc"));
    if history_shown() {
        history_dispatch(clip::Event::Key { key: clip::Key::Escape, mods: clip::Mods::NONE, composing: false });
    }
}
