//! The strip over the input window (08-plugins: `docs/08-plugins/panel.md`, section 5) as the app sees it: a window of its
//! own above the input window's top, and the list under its capsule. Neither ever has the keyboard or the activation, so
//! the box goes on taking what is typed, and the input window stays what it is.
//!
//! They are made when a plug-in first has something to show. They follow the input window: shown after its first frame,
//! moved with it, hidden with it, and not there while a plug-in's panel or a confirm step has the window.

use std::collections::VecDeque;
use std::rc::Rc;

use ft_plugin_core::strip::Act;
use ft_ui::gpui::AsyncApp;
use ft_ui::strip::{self as ui, ListHandle, Shown, StripEvent, StripHandle, StripHost};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST};

use super::*;

/// One of the two windows: which is made, and what stands in front of GPUI's own procedure.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Which {
    Strip = 0,
    List = 1,
}

/// A window's native side.
#[derive(Clone, Copy, Default)]
struct Native {
    hwnd: HWND,
    /// GPUI's own procedure.
    proc: WNDPROC,
    /// It was asked for, and is there or on its way.
    asked: bool,
    /// While it is placed: the rectangle asked for, which a DPI change then takes instead of the system's suggestion.
    placing: Option<RECT>,
}

thread_local! {
    /// The way into GPUI, for making the windows.
    static GPUI: RefCell<Option<AsyncApp>> = const { RefCell::new(None) };
    static STRIP: RefCell<Option<StripHandle>> = const { RefCell::new(None) };
    static LIST: RefCell<Option<ListHandle>> = const { RefCell::new(None) };
    static NATIVE: [Cell<Native>; 2] = const { [const { Cell::new(Native { hwnd: HWND(std::ptr::null_mut()), proc: None, asked: false, placing: None }) }; 2] };
    /// What is on the strip, while it is to be seen.
    static SHOWN: RefCell<Option<Shown>> = const { RefCell::new(None) };
    static LIST_OPEN: Cell<bool> = const { Cell::new(false) };
    static EVENTS: RefCell<VecDeque<StripEvent>> = const { RefCell::new(VecDeque::new()) };
}

struct Host;

impl StripHost for Host {
    fn shown(&self) -> Option<Shown> {
        SHOWN.with(|s| s.borrow().clone())
    }

    fn list_open(&self) -> bool {
        LIST_OPEN.with(|l| l.get())
    }

    fn still(&self) -> bool {
        !crate::centre::animates()
    }

    fn event(&self, event: StripEvent) {
        EVENTS.with(|q| q.borrow_mut().push_back(event));
        let _ = post_to(handles().hwnd.0 as isize, gui::WM_UI);
    }
}

pub(super) fn begin(cx: &ft_ui::gpui::App) {
    GPUI.with(|g| *g.borrow_mut() = Some(cx.to_async()));
}

fn native(which: Which) -> Native {
    NATIVE.with(|n| n[which as usize].get())
}

fn set_native(which: Which, change: impl FnOnce(&mut Native)) {
    NATIVE.with(|n| {
        let mut now = n[which as usize].get();
        change(&mut now);
        n[which as usize].set(now);
    });
}

/// Asks GPUI for the window, once; it is there a moment later, and [`settle`] is due again.
fn make(which: Which) {
    if native(which).asked {
        return;
    }
    set_native(which, |n| n.asked = true);
    let failed = |e| log(&format!("strip: a window was not made ({e:#}); nothing shows over the input window"));
    GPUI.with(|g| {
        let g = g.borrow();
        let Some(cx) = g.as_ref() else { return };
        ui::from_outside(cx, move |cx| match which {
            Which::Strip => ui::open(cx, Rc::new(Host), move |made| match made {
                Ok(h) => {
                    h.set_rounded(ready(which, h.hwnd()));
                    STRIP.with(|s| *s.borrow_mut() = Some(h));
                    settle();
                }
                Err(e) => failed(e),
            }),
            Which::List => ui::open_list(cx, Rc::new(Host), move |made| match made {
                Ok(h) => {
                    h.set_rounded(ready(which, h.hwnd()));
                    LIST.with(|s| *s.borrow_mut() = Some(h));
                    settle();
                }
                Err(e) => failed(e),
            }),
        });
    });
}

/// The window exists, hidden: ours stands in front of GPUI's procedure, and it is above the one it belongs to. Whether the
/// system rounds its corners.
fn ready(which: Which, hwnd: isize) -> bool {
    let hwnd = HWND(hwnd as *mut _);
    let under = if which == Which::Strip { handles().input } else { native(Which::Strip).hwnd };
    // SAFETY: our own window on this thread; the procedure it had is kept and called for everything not taken here.
    unsafe {
        let ours: unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT = if which == Which::Strip { strip_proc } else { list_proc };
        let old = SetWindowLongPtrW(hwnd, GWLP_WNDPROC, ours as *const () as isize);
        set_native(which, |n| (n.hwnd, n.proc) = (hwnd, std::mem::transmute::<isize, WNDPROC>(old)));
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) | (WS_EX_NOACTIVATE.0 | WS_EX_TOOLWINDOW.0) as isize;
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex);
        SetWindowLongPtrW(hwnd, GWLP_HWNDPARENT, under.0 as isize);
        let _ = SetWindowPos(hwnd, None, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED);
        // Told apart from the input window, which has no title.
        let _ = SetWindowTextW(hwnd, w!("FinalTools"));
        let round = DWMWCP_ROUND;
        DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, std::ptr::from_ref(&round).cast(), std::mem::size_of_val(&round) as u32).is_ok()
    }
}

unsafe extern "system" fn strip_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    on_message(Which::Strip, hwnd, msg, wp, lp)
}

unsafe extern "system" fn list_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    on_message(Which::List, hwnd, msg, wp, lp)
}

fn on_message(which: Which, hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let n = native(which);
    // SAFETY: the procedure the window had, called with the message as it came.
    let gpui = |lp: LPARAM| unsafe { CallWindowProcW(n.proc, hwnd, msg, wp, lp) };
    match msg {
        // The box keeps the keyboard, and the input window the activation.
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        // All of it is its client area, as of the input window.
        WM_NCCALCSIZE if wp.0 != 0 => LRESULT(0),
        // It goes with the input window, whatever asks for it.
        WM_CLOSE => LRESULT(0),
        WM_DPICHANGED => match n.placing {
            Some(asked) => gpui(LPARAM(std::ptr::from_ref(&asked) as isize)),
            None => gpui(lp),
        },
        _ => gpui(lp),
    }
}

/// What is to stand over the input window: the plug-in's strip, unless something else has the window.
pub(super) fn wanted(a: &App) -> Option<Shown> {
    let free = a.surface.shown() != Some(Mode::History) && !a.plugins.is_open() && a.session.confirm().is_none();
    if free { a.plugins.strip() } else { None }
}

/// The room over the input window that the strip needs, in pixels.
pub(super) fn room(dpi: ft_launcher_core::placement::Dpi) -> i32 {
    dpi.px((ui::HEIGHT + ui::GAP) as u32)
}

/// Something of what is shown may have changed: the strip shows it, or goes. Nothing while the app's state is in use: the
/// change that is made then is drawn after it.
pub(super) fn settle() {
    let Some(wanted) = APP.with(|a| a.try_borrow().ok().map(|a| a.as_ref().and_then(wanted))) else { return };
    let changed = SHOWN.with(|s| {
        let mut s = s.borrow_mut();
        let changed = *s != wanted;
        *s = wanted;
        changed
    });
    follow();
    if changed {
        refresh();
    }
}

fn refresh() {
    if let Some(h) = STRIP.with(|s| s.borrow().clone()) {
        h.refresh();
    }
    if LIST_OPEN.with(|l| l.get()) {
        if let Some(h) = LIST.with(|s| s.borrow().clone()) {
            h.refresh();
        }
    }
}

/// Where the two windows go for the input window at `input` in the work area `work`, both in pixels: none for the strip when
/// it has no room there, and for the list, `list` high, as much of it as there is room for.
fn places(input: RECT, work: RECT, dpi: ft_launcher_core::placement::Dpi, list: Option<f32>) -> Option<(RECT, Option<RECT>)> {
    let top = input.top - room(dpi);
    if top < work.top {
        return None;
    }
    let strip = RECT { left: input.left, top, right: input.right, bottom: top + dpi.px(ui::HEIGHT as u32) };
    let list = list.map(|high| {
        let (top, right) = (strip.top + dpi.px(ui::LIST_TOP as u32), strip.right - dpi.px(ui::LIST_RIGHT as u32));
        RECT { left: (right - dpi.px(ui::LIST_WIDTH as u32)).max(strip.left), top, right, bottom: (top + dpi.px(high.ceil() as u32)).min(work.bottom) }
    });
    Some((strip, list))
}

/// The windows stand where the input window is now, or are hidden with it.
pub(super) fn follow() {
    let input = handles().input;
    let shown = SHOWN.with(|s| s.borrow().clone());
    // SAFETY: plain queries of our own window.
    let (visible, rect, work, dpi) = unsafe {
        let (mut rect, mut mi) = (RECT::default(), MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() });
        let _ = GetWindowRect(input, &mut rect);
        let _ = GetMonitorInfoW(MonitorFromWindow(input, MONITOR_DEFAULTTONEAREST), &mut mi);
        (IsWindowVisible(input).as_bool(), rect, mi.rcWork, GetDpiForWindow(input).max(96))
    };
    let Some(shown) = shown.filter(|_| visible) else { return hide() };
    if LIST_OPEN.with(|l| l.get()) && shown.strip.choice.is_none() {
        LIST_OPEN.with(|l| l.set(false));
    }
    let list = shown.strip.choice.as_ref().filter(|_| LIST_OPEN.with(|l| l.get())).map(ui::list_height);
    let Some((strip, list)) = places(rect, work, ft_launcher_core::placement::Dpi(dpi), list) else { return hide() };
    if put(Which::Strip, Some(strip)) | put(Which::List, list) {
        write_test_state();
    }
}

fn hide() {
    LIST_OPEN.with(|l| l.set(false));
    if put(Which::List, None) | put(Which::Strip, None) {
        write_test_state();
    }
}

/// Shows the window at `at`, or hides it; whether that made it come or go.
fn put(which: Which, at: Option<RECT>) -> bool {
    let n = native(which);
    // SAFETY: a plain query of our own window.
    let was = !n.hwnd.is_invalid() && unsafe { IsWindowVisible(n.hwnd).as_bool() };
    let Some(r) = at else {
        if was {
            // SAFETY: hiding our own window.
            unsafe {
                let _ = ShowWindow(n.hwnd, SW_HIDE);
            }
        }
        return was;
    };
    if n.hwnd.is_invalid() {
        make(which);
        return false;
    }
    set_native(which, |n| n.placing = Some(r));
    // SAFETY: placing and showing our own window, without activating it; no borrow is held.
    unsafe {
        let _ = SetWindowPos(n.hwnd, Some(HWND_TOPMOST), r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOACTIVATE);
        if !was {
            let _ = ShowWindow(n.hwnd, SW_SHOWNA);
            // It may have been drawn long ago.
            refresh();
            let _ = UpdateWindow(n.hwnd);
        }
    }
    set_native(which, |n| n.placing = None);
    !was
}

/// Takes the list away; whether it stood there.
pub(super) fn close_list() -> bool {
    let was = LIST_OPEN.with(|l| l.replace(false));
    if was {
        put(Which::List, None);
        refresh();
        write_test_state();
    }
    was
}

/// What the person did on the strip since the last time.
pub(super) fn drain() {
    while let Some(event) = EVENTS.with(|q| q.borrow_mut().pop_front()) {
        match event {
            StripEvent::Opened(id) => {
                close_list();
                if with(|a| !panel_or_step(a)).unwrap_or(false) {
                    gui::open_plugin(&id);
                }
            }
            StripEvent::ListToggled => {
                if !close_list() {
                    LIST_OPEN.with(|l| l.set(true));
                    settle();
                    refresh();
                }
            }
            StripEvent::Did { plugin, act } => {
                if let Act::Pressed { button } = &act {
                    trace(|| format!("strip: {button} of {plugin} pressed"));
                }
                with(|a| a.plugins.strip_did(&plugin, act));
            }
        }
    }
}

fn panel_or_step(a: &App) -> bool {
    a.plugins.is_open() || a.session.confirm().is_some()
}

/// For the tests' state file: the rectangle of the strip and that of the list, while they are to be seen, and the strip's
/// title and second line.
#[cfg(feature = "desktop-tests")]
pub(super) fn state() -> String {
    let rect = |which| {
        let hwnd = native(which).hwnd;
        // SAFETY: plain queries of our own window.
        unsafe {
            let mut r = RECT::default();
            (!hwnd.is_invalid() && IsWindowVisible(hwnd).as_bool() && GetWindowRect(hwnd, &mut r).is_ok()).then_some(r)
        }
    };
    let line = |name: &str, r: Option<RECT>| r.map_or(String::new(), |r| format!("{name}\t{}\t{}\t{}\t{}\n", r.left, r.top, r.right - r.left, r.bottom - r.top));
    let says = SHOWN.with(|s| s.borrow().as_ref().map_or(String::new(), |s| format!("strip_says\t{}\t{}\n", s.strip.title, s.strip.text)));
    line("strip", rect(Which::Strip)) + &line("strip_list", rect(Which::List)) + &says
}

#[cfg(test)]
mod tests {
    use super::*;
    use ft_launcher_core::placement::Dpi;

    #[test]
    fn the_strip_stands_over_the_input_window_and_only_where_it_has_room() {
        let work = RECT { left: 0, top: 0, right: 2560, bottom: 1400 };
        let input = |top| RECT { left: 800, top, right: 1760, bottom: top + 132 };
        let (strip, list) = places(input(280), work, Dpi(144), Some(200.0)).unwrap();
        assert_eq!((strip.left, strip.top, strip.right, strip.bottom), (800, 160, 1760, 268), "72 high, 8 over the window");
        let list = list.unwrap();
        assert_eq!((list.right, list.top, list.bottom - list.top), (1760 - 18, 160 + 72, 300));
        assert!(places(input(120), work, Dpi(144), None).is_some_and(|(s, l)| s.top == 0 && l.is_none()));
        assert!(places(input(119), work, Dpi(144), None).is_none());
        let (_, list) = places(input(1200), work, Dpi(144), Some(340.0)).unwrap();
        assert_eq!(list.unwrap().bottom, 1400, "no further than the work area");
    }
}
