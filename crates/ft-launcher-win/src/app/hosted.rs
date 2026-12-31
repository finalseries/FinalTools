//! A plug-in's own window as its panel (08-plugins: `docs/08-plugins/panel.md`, section 5): it stands over the place under the
//! input row, comes and goes with the input window, and is moved with it. It stays the plug-in's: neither window is made the
//! other's parent or owner, which would tie the two programs' input together, and one that hangs would hold the other. So
//! everything here is asked of it without waiting.
//!
//! The window in which a plug-in shows the selected file (14, section 2.6) stands beside the lines in the same way ([`preview`]). It
//! has no keys: those are the input box's.

use ft_launcher_core::placement::{Dpi, FOOTER_HEIGHT_DIP};
use ft_ui::plugin_panel::NOTICE_HEIGHT;
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DwmSetWindowAttribute, DWMWA_BORDER_COLOR, DWMWA_CLOAKED, DWMWA_COLOR_NONE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND};
use windows::Win32::UI::WindowsAndMessaging::{GetAncestor, GetWindowThreadProcessId, ShowWindowAsync, GA_ROOT, SWP_ASYNCWINDOWPOS};

use super::*;

/// The plug-in's window and the plug-in's process, which it was a window of when its tree came.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Window {
    handle: u64,
    process: u32,
}

impl Window {
    fn hwnd(self) -> HWND {
        HWND(self.handle as usize as *mut _)
    }

    /// `window` as one of process `pid`, if it is.
    pub(crate) fn of(window: u64, pid: u32) -> Option<Window> {
        Some(Window { handle: window, process: pid }).filter(|w| w.is_there())
    }

    /// Whether it still is a window of that process that is in no other: not one that got the same handle after it.
    pub(crate) fn is_there(self) -> bool {
        let hwnd = self.hwnd();
        // SAFETY: a plain query.
        self.process != 0 && process_of(hwnd) == self.process && unsafe { GetAncestor(hwnd, GA_ROOT) } == hwnd
    }
}

/// Where in the input window it stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Place {
    /// All of it under the input row, but for what is kept free at the bottom.
    Panel { under: u32 },
    /// Beside the lines, over the bar and the question over that where one is asked.
    Preview { asks: bool, info: bool },
}

/// What is to be seen now: the window, and its place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Wanted {
    window: Window,
    place: Place,
}

thread_local! {
    static WANTED: Cell<Option<Wanted>> = const { Cell::new(None) };
    /// The window that was told to stand, and where. What Windows did not take is not here, and is asked again the next time.
    static STANDS: Cell<Option<(Window, RECT)>> = const { Cell::new(None) };
}

pub(super) fn process_of(hwnd: HWND) -> u32 {
    let mut pid = 0;
    // SAFETY: a plain query; 0 for a handle that is no window.
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    pid
}

/// The process that window is of; 0 for none.
pub(super) fn owner(window: u64) -> u32 {
    process_of(HWND(window as usize as *mut _))
}

/// Whether it is never active, also when it is pressed: the keys are the input box's.
pub(super) fn takes_no_keys(window: u64) -> bool {
    // SAFETY: a plain query; 0 for a handle that is no window.
    let extra = unsafe { GetWindowLongPtrW(HWND(window as usize as *mut _), GWL_EXSTYLE) };
    extra as u32 & WS_EX_NOACTIVATE.0 != 0
}

fn wanted(a: &App) -> Option<Wanted> {
    if a.surface.shown() == Some(Mode::History) {
        return None;
    }
    if !panel_shows(a) {
        return preview::window(a).map(|window| Wanted { window, place: Place::Preview { asks: super::files::question_lines(a) > 0, info: a.session.settings().preview_info } });
    }
    let under = FOOTER_HEIGHT_DIP + if a.plugins.notice().is_some() { NOTICE_HEIGHT as u32 } else { 0 };
    Some(Wanted { window: a.plugins.window()?, place: Place::Panel { under } })
}

/// The window that stands now, if it still is one.
fn stood() -> Option<(Window, RECT)> {
    STANDS.with(|s| s.get()).filter(|(w, _)| w.is_there())
}

/// It, where it is wanted for: a panel's or a file's.
fn standing(preview: bool) -> Option<Window> {
    let (window, _) = stood()?;
    WANTED.with(|w| w.get()).filter(|w| w.window == window && matches!(w.place, Place::Preview { .. }) == preview).map(|w| w.window)
}

/// The panel may have changed: its window stands there, or goes. Nothing while the app's state is in use: what is changed
/// then is drawn after it.
pub(super) fn settle() {
    if let Some(wanted) = APP.with(|a| a.try_borrow().ok().map(|a| a.as_ref().and_then(wanted))) {
        WANTED.with(|w| w.set(wanted));
        follow();
    }
}

/// Whether `window` is the panel now and can be seen: not one that went meanwhile, is under a confirm step or has no room.
pub(super) fn is_seen(window: Window) -> bool {
    let wanted = APP.with(|a| a.try_borrow().ok().and_then(|a| a.as_ref().and_then(wanted)));
    let stands = STANDS.with(|s| s.get());
    // SAFETY: a plain query.
    wanted.is_some_and(|w| w.window == window && !matches!(w.place, Place::Preview { .. })) && stands.is_some_and(|(w, _)| w == window) && window.is_there() && unsafe { IsWindowVisible(window.hwnd()) }.as_bool()
}

/// Whether the plug-in's window has its place under the input row now, and with it the keys that are its.
pub(super) fn stands() -> bool {
    standing(false).is_some()
}

/// The process whose window shows the selected file now.
pub(super) fn previewer() -> Option<u32> {
    standing(true).map(|w| w.process)
}

/// Whether that is the window which shows it.
pub(super) fn is_preview(window: HWND) -> bool {
    standing(true).is_some_and(|w| w.hwnd() == window)
}

/// Whether there is one.
pub(super) fn previews() -> bool {
    previewer().is_some()
}

/// The place of the window in the input window at `input`.
fn place(input: RECT, place: Place, dpi: Dpi) -> Option<RECT> {
    let r = match place {
        Place::Panel { under } => RECT { top: input.top + dpi.px(INPUT_HEIGHT_DIP), bottom: input.bottom - dpi.px(under), ..input },
        Place::Preview { asks, info } => {
            let dip = |px: i32| px as f32 * 96.0 / dpi.0 as f32;
            let b = ft_ui::input_window::preview::place(dip(input.right - input.left), dip(input.bottom - input.top), ft_ui::input_window::foot(asks), info);
            let (at, size) = (b.origin, b.size);
            inside(input, [at.x, at.y, at.x + size.width, at.y + size.height].map(f32::from), dpi)
        }
    };
    (r.bottom > r.top && r.right > r.left).then_some(r)
}

/// `[left, top, right, bottom]` of the window at `input`, given in logical units, on the screen.
fn inside(input: RECT, [left, top, right, bottom]: [f32; 4], dpi: Dpi) -> RECT {
    let px = |v: f32| (v * dpi.0 as f32 / 96.0).round() as i32;
    RECT { left: input.left + px(left), top: input.top + px(top), right: input.left + px(right), bottom: input.top + px(bottom) }
}

/// Its corners are round, as the place under it has them. Asked of Windows' own drawing: the plug-in is not asked, nor waited for.
fn round(window: HWND) {
    let (corners, edge) = (DWMWCP_ROUND, DWMWA_COLOR_NONE);
    // SAFETY: attributes of a window that is there, with values of the sizes their pages give; one that Windows does not know, as
    // before Windows 11, is refused, and the corners are square.
    unsafe {
        let _ = DwmSetWindowAttribute(window, DWMWA_WINDOW_CORNER_PREFERENCE, std::ptr::from_ref(&corners).cast(), 4);
        let _ = DwmSetWindowAttribute(window, DWMWA_BORDER_COLOR, std::ptr::from_ref(&edge).cast(), 4);
    }
}

/// The window stands where the input window is now, or is hidden with it.
pub(super) fn follow() {
    let input = handles().input;
    // SAFETY: plain queries of our own window.
    let (visible, rect, dpi) = unsafe {
        // On its way to another size it is as good as there: the window in it is moved once.
        (IsWindowVisible(input).as_bool(), glide::rests(), GetDpiForWindow(input).max(96))
    };
    let stood = stood();
    let wanted = WANTED.with(|w| w.get()).filter(|w| visible && w.window.is_there());
    let at = wanted.and_then(|w| Some((w.window, place(rect, w.place, Dpi(dpi))?)));
    // One that comes waits until the input window is nearly as large as it will be.
    let at = at.filter(|(new, _)| glide::is_nearly_there() || stood.is_some_and(|(old, _)| old == *new));
    if at == stood {
        STANDS.with(|s| s.set(at));
        return;
    }
    let mut stands = stood;
    if let Some((old, _)) = stood.filter(|(old, _)| at.is_none_or(|(new, _)| new != *old)) {
        // SAFETY: asked of another process's window, which is still the one it was, without waiting.
        if !unsafe { ShowWindowAsync(old.hwnd(), SW_HIDE) }.as_bool() {
            log("a plug-in's window could not be hidden; asked again");
            return;
        }
        stands = None;
    }
    if let Some((window, r)) = at {
        if stands.is_none() && wanted.is_some_and(|w| matches!(w.place, Place::Preview { .. })) {
            round(window.hwnd());
        }
        // SAFETY: as above.
        let put = |shown| unsafe { SetWindowPos(window.hwnd(), Some(HWND_TOPMOST), r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_ASYNCWINDOWPOS | SWP_NOACTIVATE | shown) };
        // Put there first and then shown: a window of a program in the background that becomes topmost and is seen for the first
        // time in one go comes under the one in front, which is ours.
        let put = if stands.is_some() { put(SET_WINDOW_POS_FLAGS(0)) } else { put(SET_WINDOW_POS_FLAGS(0)).and_then(|()| put(SWP_SHOWWINDOW)) };
        match put {
            Ok(()) => stands = at,
            Err(e) => log(&format!("a plug-in's window could not be placed; asked again: {e}")),
        }
    }
    STANDS.with(|s| s.set(stands));
    write_test_state();
}

/// The input window is about to move among the windows: it goes right under the plug-in's, which would be covered for a moment
/// otherwise.
pub(super) fn under(pos: &mut WINDOWPOS) {
    if pos.flags.contains(SWP_NOZORDER) || !matches!(pos.hwndInsertAfter, HWND_TOP | HWND_TOPMOST) {
        return;
    }
    let Some((window, _)) = stood() else { return };
    // SAFETY: plain queries.
    let topmost = unsafe { IsWindowVisible(window.hwnd()).as_bool() && GetWindowLongPtrW(window.hwnd(), GWL_EXSTYLE) & WS_EX_TOPMOST.0 as isize != 0 };
    // What is over the plug-in's window and the input window would stay over this one: it comes up alone, and `raise` brings the
    // other.
    let mut now = RECT::default();
    // SAFETY: a plain query of our own window.
    let known = unsafe { GetWindowRect(handles().input, &mut now) }.is_ok();
    if topmost && known && !covered(window.hwnd(), after(pos, now)) {
        pos.hwndInsertAfter = window.hwnd();
    }
}

/// Where the window that is at `now` is once `pos` is done.
fn after(pos: &WINDOWPOS, now: RECT) -> RECT {
    let (left, top) = if pos.flags.contains(SWP_NOMOVE) { (now.left, now.top) } else { (pos.x, pos.y) };
    let (width, height) = if pos.flags.contains(SWP_NOSIZE) { (now.right - now.left, now.bottom - now.top) } else { (pos.cx, pos.cy) };
    RECT { left, top, right: left + width, bottom: top + height }
}

/// Whether a window that can be seen is above `hwnd` and has some of the place of `area`.
fn covered(hwnd: HWND, area: RECT) -> bool {
    /// The windows change while they are walked through: an end to it in any case.
    const MOST: usize = 1_000;
    // SAFETY: plain queries; a window that is gone meanwhile ends the walk.
    let above = |w: &HWND| unsafe { GetWindow(*w, GW_HWNDPREV) }.ok().filter(|w| !w.is_invalid());
    std::iter::successors(above(&hwnd), above).take(MOST).any(|w| {
        let (mut r, mut cloaked) = (RECT::default(), 0u32);
        // SAFETY: plain queries; a u32 for DWMWA_CLOAKED, as the attribute's page gives.
        unsafe {
            IsWindowVisible(w).as_bool()
                && GetWindowRect(w, &mut r).is_ok()
                && r.left.max(area.left) < r.right.min(area.right)
                && r.top.max(area.top) < r.bottom.min(area.bottom)
                && !(DwmGetWindowAttribute(w, DWMWA_CLOAKED, std::ptr::from_mut(&mut cloaked).cast(), 4).is_ok() && cloaked != 0)
        }
    })
}

/// The input window moved among the windows: the plug-in's is on top again.
pub(super) fn raise() {
    if let Some((window, _)) = stood() {
        // SAFETY: asked of another process's window without waiting.
        unsafe {
            let _ = SetWindowPos(window.hwnd(), Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_ASYNCWINDOWPOS | SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE);
        }
    }
}

/// For the tests' state file: where the plug-in's window was told to stand.
#[cfg(feature = "desktop-tests")]
pub(super) fn state() -> String {
    STANDS.with(|s| s.get()).map_or(String::new(), |(_, r)| format!("hosted\t{}\t{}\t{}\t{}\n", r.left, r.top, r.right - r.left, r.bottom - r.top))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_stands_under_the_input_row_and_over_a_notice() {
        let input = RECT { left: 100, top: 200, right: 1570, bottom: 1160 };
        let panel = |under| Place::Panel { under };
        let r = place(input, panel(0), Dpi(144)).unwrap();
        assert_eq!((r.left, r.top, r.right, r.bottom), (100, 200 + 72, 1570, 1160));
        assert_eq!(place(input, panel(24), Dpi(144)).unwrap().bottom, 1160 - 36);
        assert_eq!(place(RECT { bottom: 272, ..input }, panel(0), Dpi(144)), None);
    }

    /// Its edges are rounded each for itself: they are where the input window draws those of the place.
    #[test]
    fn it_stands_beside_the_lines() {
        let input = RECT { left: 100, top: 200, right: 100 + 1680, bottom: 200 + 852 };
        assert_eq!(inside(input, [648.0, 56.0, 1112.0, 520.0], Dpi(144)), RECT { left: 100 + 972, top: 200 + 84, right: 100 + 1668, bottom: 200 + 780 });
        assert_eq!(inside(input, [648.5, 56.0, 1112.0, 520.0], Dpi(120)), RECT { left: 100 + 811, top: 200 + 70, right: 100 + 1390, bottom: 200 + 650 });
    }

    #[test]
    fn a_window_is_looked_at_where_it_goes() {
        let now = RECT { left: 10, top: 20, right: 110, bottom: 70 };
        let pos = |flags| WINDOWPOS { x: 300, y: 400, cx: 7, cy: 8, flags, ..Default::default() };
        assert_eq!(after(&pos(SWP_NOMOVE | SWP_NOSIZE), now), now);
        assert_eq!(after(&pos(SWP_NOSIZE), now), RECT { left: 300, top: 400, right: 400, bottom: 450 });
        assert_eq!(after(&pos(SWP_NOMOVE), now), RECT { left: 10, top: 20, right: 17, bottom: 28 });
        assert_eq!(after(&pos(SET_WINDOW_POS_FLAGS(0)), now), RECT { left: 300, top: 400, right: 307, bottom: 408 });
    }

    #[test]
    fn a_window_is_covered_by_one_over_it_that_can_be_seen() {
        use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, WS_POPUP};
        let make = |left, shown| {
            // SAFETY: a class of Windows' own, and a window that is destroyed below, on this thread. Never active.
            unsafe {
                let ex = WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW;
                let made = CreateWindowExW(ex, windows::core::w!("STATIC"), None, WS_POPUP, left, 0, 10, 10, None, None, None, None).unwrap();
                if shown {
                    let _ = SetWindowPos(made, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW);
                }
                made
            }
        };
        // Far off every screen, where nothing else is.
        let own = make(-30_000, true);
        let at = |left| RECT { left, top: 0, right: left + 10, bottom: 10 };
        let (place, row) = (at(-30_000), at(-30_020));
        assert!(!covered(own, place));
        let others = [make(-30_000, false), make(-30_010, true)];
        assert!(!covered(own, place), "one that is hidden and one beside it");
        let over = make(-30_005, true);
        assert!(covered(own, place) && !covered(over, place));
        // Over the row alone, which the plug-in's window leaves free.
        assert!(!covered(own, row));
        let on_row = make(-30_025, true);
        assert!(covered(own, row));
        for w in others.into_iter().chain([own, over, on_row]) {
            // SAFETY: made above.
            unsafe { DestroyWindow(w) }.unwrap();
        }
    }

    #[test]
    fn only_a_top_level_window_of_the_process_is_the_plug_in_s() {
        use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, WINDOW_EX_STYLE, WS_CHILD, WS_POPUP};
        let own = std::process::id();
        let make = |style, parent| {
            // SAFETY: a class of Windows' own, and a window that is destroyed below, on this thread.
            let made = unsafe { CreateWindowExW(WINDOW_EX_STYLE(0), windows::core::w!("STATIC"), None, style, 0, 0, 10, 10, parent, None, None, None) };
            made.unwrap()
        };
        let number = |hwnd: HWND| hwnd.0 as usize as u64;
        let window = make(WS_POPUP, None);
        let inside = make(WS_CHILD, Some(window));
        let kept = Window::of(number(window), own).unwrap();
        assert!(kept.is_there());
        assert_eq!((Window::of(number(window), own + 1), Window::of(number(window), 0), Window::of(number(inside), own)), (None, None, None));
        // The handle went to another process's window: what is kept is not that one.
        assert!(!Window { process: own + 1, ..kept }.is_there());
        // SAFETY: made above.
        unsafe { DestroyWindow(window) }.unwrap();
        assert!(!kept.is_there());
        assert_eq!((Window::of(number(window), own), Window::of(0, 0)), (None, None));
    }
}
