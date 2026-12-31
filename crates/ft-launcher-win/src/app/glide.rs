//! The input window on its way from one size to another when a plug-in's panel comes, changes or goes
//! (`docs/08-plugins/panel.md`, section 5): the window's edges move, and what is in it is laid out at the size it ends
//! with and comes up out of the ground, so nothing on it moves or is laid out twice.
//!
//! What was there stays while a plug-in starts, for [`HOLDS`] at most: most have their panel ready sooner than a person
//! sees that they are waited for, and the window then grows once, to what is in it. Where Windows is told not to animate
//! what is inside windows, all of it is done at once.

use std::time::{Duration, Instant};

use ft_ui::input_window::{self as ui, Travel};
use windows::Win32::Graphics::Gdi::{RedrawWindow, RDW_INVALIDATE, RDW_UPDATENOW};

use super::*;

/// How long the window takes to a panel, back from one, and to what the panel changed into.
const OPENS: Duration = Duration::from_millis(220);
const CLOSES: Duration = Duration::from_millis(170);
const CHANGES: Duration = Duration::from_millis(160);
/// How long what was there stays for a plug-in that has nothing to show yet.
const HOLDS: Duration = Duration::from_millis(250);
/// The frames move the window. Where none comes (nothing of it can be seen), it is put where it goes after this long.
const LATEST: u32 = 600;
/// From this much of its way on, a plug-in's own window is put into it.
const NEARLY: f32 = 0.9;

/// Why the window takes another size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Why {
    /// A panel came, or its first tree.
    Opens,
    /// The panel went.
    Closes,
    /// The panel is another one now, or a file is shown beside the lines or no more.
    Changes,
}

/// One way under way.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Way {
    from: RECT,
    to: RECT,
    /// How much of what is in the window is seen at its start; all of it at its end.
    seen: f32,
    lasts: Duration,
    /// Set by the first frame, so that a slow one does not eat the way.
    began: Option<Instant>,
}

impl Way {
    fn new(from: RECT, to: RECT, why: Why) -> Way {
        let (seen, lasts) = match why {
            Why::Opens => (0.0, OPENS),
            Why::Closes => (0.0, CLOSES),
            Why::Changes => (1.0, CHANGES),
        };
        Way { from, to, seen, lasts, began: None }
    }

    /// To another end, from where this one is at `now`. What was coming up goes on, but for what is new.
    fn turned(&self, to: RECT, why: Option<Why>, now: Instant) -> Way {
        let next = Way::new(self.at(now), to, why.unwrap_or(Why::Changes));
        Way { seen: next.seen.min(self.seen(now)), ..next }
    }

    fn gone(&self, now: Instant) -> f32 {
        self.began.map_or(0.0, |b| (now.saturating_duration_since(b).as_secs_f32() / self.lasts.as_secs_f32()).min(1.0))
    }

    /// Fast at first and slowing to its end.
    fn share(&self, now: Instant) -> f32 {
        1.0 - (1.0 - self.gone(now)).powi(3)
    }

    fn at(&self, now: Instant) -> RECT {
        let s = self.share(now);
        let between = |a: i32, b: i32| a + ((b - a) as f32 * s).round() as i32;
        RECT { left: between(self.from.left, self.to.left), top: between(self.from.top, self.to.top), right: between(self.from.right, self.to.right), bottom: between(self.from.bottom, self.to.bottom) }
    }

    fn seen(&self, now: Instant) -> f32 {
        self.seen + (1.0 - self.seen) * self.share(now)
    }
}

/// What of a panel the window shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    /// That the plug-in is being opened.
    Starting,
    There,
}

/// What the window showed when a plug-in was opened.
struct Held {
    lines: Vec<SceneLine>,
    extent: ft_ui::listing::Extent,
    pins_stamp: u64,
    pin_look: ft_launcher_core::settings::PinLook,
    /// The lines keep their width beside it.
    preview: Option<ui::preview::Preview>,
    info: Option<ui::preview::Info>,
}

thread_local! {
    static WAY: Cell<Option<Way>> = const { Cell::new(None) };
    /// Why the next change of size comes, when it is one that is seen.
    static WHY: Cell<Option<Why>> = const { Cell::new(None) };
    static STAGE: Cell<Option<Stage>> = const { Cell::new(None) };
    static HELD: RefCell<Option<Held>> = const { RefCell::new(None) };
    /// While the window is put on a frame of its way: the client area told GPUI, when it is another than the window's.
    static AHEAD: Cell<Option<(i32, i32)>> = const { Cell::new(None) };
}

fn window_rect() -> RECT {
    let mut r = RECT::default();
    // SAFETY: a plain query of our own window.
    unsafe {
        let _ = GetWindowRect(handles().input, &mut r);
    }
    r
}

fn is_visible() -> bool {
    // SAFETY: a plain query of our own window.
    unsafe { IsWindowVisible(handles().input) }.as_bool()
}

/// Where the window is, or will be when it is on its way.
pub(super) fn rests() -> RECT {
    WAY.with(|w| w.get()).map_or_else(window_rect, |w| w.to)
}

/// Whether a plug-in's own window may stand in the input window: not before that is nearly as large as it will be.
pub(super) fn is_nearly_there() -> bool {
    WAY.with(|w| w.get()).is_none_or(|w| w.share(Instant::now()) >= NEARLY)
}

pub(super) fn is_on_its_way() -> bool {
    WAY.with(|w| w.get()).is_some()
}

/// The next change of size is one that is seen, for this reason.
pub(super) fn because(why: Why) {
    WHY.with(|w| w.set(Some(why)));
}

/// The same, unless it is for another reason already.
pub(super) fn or_because(why: Why) {
    WHY.with(|w| w.set(w.get().or(Some(why))));
}

/// The panel there is now may be another than the one drawn last: its size, if it is, is one that is seen. Its first is that
/// of a panel that comes, and so is the first of what is in it.
pub(super) fn changed(a: &App) {
    if holds(a) {
        return;
    }
    let_go();
    let open = panel_shows(a);
    let now = open.then(|| if a.plugins.is_starting() { Stage::Starting } else { Stage::There });
    let was = STAGE.with(|s| s.replace(now));
    if open && WHY.with(|w| w.get()).is_none() {
        because(if was == now { Why::Changes } else { Why::Opens });
    }
}

/// The change of size that was to come came, or there was none.
pub(super) fn settled() {
    WHY.with(|w| w.set(None));
}

/// The window takes the rectangle `to`: on a way of its own when that is a panel's doing and can be seen, else at once.
pub(super) fn go(to: RECT) {
    let (why, way, now) = (WHY.with(|w| w.take()), WAY.with(|w| w.get()), Instant::now());
    if way.is_some_and(|w| w.to == to) && why != Some(Why::Closes) {
        return;
    }
    let is = window_rect();
    let seen = (why.is_some() || way.is_some()) && is_visible() && crate::centre::animates();
    if !seen || way.is_none() && is == to && why == Some(Why::Changes) {
        stop();
        if is != to {
            gui::put(to);
        }
        return;
    }
    let next = match way {
        Some(w) => w.turned(to, why, now),
        None => Way::new(is, to, why.unwrap_or(Why::Changes)),
    };
    WAY.with(|w| w.set(Some(next)));
    // SAFETY: our own timer.
    unsafe {
        SetTimer(Some(handles().hwnd), GLIDE_TIMER, LATEST, None);
    }
    gui::refresh();
}

/// It is on its way no more, wherever it is: something else puts it somewhere now.
pub(super) fn stop() {
    if WAY.with(|w| w.take()).is_some() {
        // SAFETY: our own timer.
        unsafe {
            let _ = KillTimer(Some(handles().hwnd), GLIDE_TIMER);
        }
    }
}

/// A frame of the way is on the screen: the window moves on, or is there.
pub(super) fn step() {
    let Some(mut way) = WAY.with(|w| w.get()) else { return };
    let now = Instant::now();
    way.began.get_or_insert(now);
    if way.gone(now) >= 1.0 {
        return arrive();
    }
    WAY.with(|w| w.set(Some(way)));
    // The window's edges move at once, what is drawn in it a frame later: growing, it is drawn as large as it will be by
    // then, or that frame would show nothing along the edges. What reaches past them is not seen.
    let (at, soon) = (way.at(now), way.at(now + crate::centre::FRAME_AHEAD));
    let size = |r: RECT| (r.right - r.left, r.bottom - r.top);
    let (is, next) = (size(at), size(soon));
    AHEAD.with(|a| a.set(Some((is.0.max(next.0), is.1.max(next.1)))));
    let step = crate::centre::Step::of(handles().input);
    gui::put(at);
    AHEAD.with(|a| a.set(None));
    // Also where it stands as it did, as on the first: the next frame is only told of one that is drawn.
    gui::refresh();
    draw_now(handles().input);
    if step.again() {
        gui::tell(ui::InputEvent::Frame);
    }
}

/// The window is where it goes, at once.
pub(super) fn arrive() {
    let Some(way) = WAY.with(|w| w.get()) else { return };
    stop();
    gui::put(way.to);
    gui::refresh();
    draw_now(handles().input);
    write_test_state();
}

/// Draws a window of ours at the size it has just been given, in the same refresh of the screen.
pub(super) fn draw_now(hwnd: HWND) {
    // SAFETY: painting our own window now.
    unsafe {
        let _ = RedrawWindow(Some(hwnd), None, None, RDW_INVALIDATE | RDW_UPDATENOW);
    }
}

/// The size GPUI is told in place of the one in a `WM_SIZE`.
pub(super) fn told_size(lp: LPARAM) -> LPARAM {
    AHEAD.with(|a| a.get()).map_or(lp, |(w, h)| LPARAM(((h as u16 as isize) << 16) | w as u16 as isize))
}

/// How what is in the window is drawn on this frame of its way.
pub(super) fn travel() -> Option<Travel> {
    let way = WAY.with(|w| w.get())?;
    Some(Travel { width_px: way.to.right - way.to.left, height_px: way.to.bottom - way.to.top, seen: way.seen(Instant::now()) })
}

/// What the window shows now stays until the plug-in that is about to be opened has something to show. Nothing where
/// nothing is animated, or can be seen.
pub(super) fn hold() {
    if !is_visible() || !crate::centre::animates() {
        return;
    }
    let r = window_rect();
    // SAFETY: a plain query of our own window.
    let dpi = unsafe { GetDpiForWindow(handles().input) }.max(96);
    let held = with(|a| (!panel_shows(a) && a.session.confirm().is_none()).then(|| input_scene(a, r.bottom - r.top, dpi))).flatten();
    if let Some(s) = held {
        HELD.with(|h| *h.borrow_mut() = Some(Held { lines: s.lines, extent: s.extent, pins_stamp: s.pins_stamp, pin_look: s.pin_look, preview: s.preview, info: s.info }));
        // SAFETY: our own timer.
        unsafe {
            SetTimer(Some(handles().hwnd), HOLD_TIMER, HOLDS.as_millis() as u32, None);
        }
    }
}

/// Whether what was there before the panel is still shown: the plug-in has nothing yet. `a` is the app's state.
pub(super) fn holds(a: &App) -> bool {
    HELD.with(|h| h.borrow().is_some()) && panel_shows(a) && a.plugins.is_starting()
}

/// What was there goes: whether it still was.
pub(super) fn let_go() -> bool {
    let was = HELD.with(|h| h.borrow_mut().take()).is_some();
    if was {
        // SAFETY: our own timer.
        unsafe {
            let _ = KillTimer(Some(handles().hwnd), HOLD_TIMER);
        }
    }
    was
}

/// The picture of what was there, under the name of the plug-in that is on its way and over that one's bar.
pub(super) fn held_scene(chip: Option<String>, footer: Footer) -> Option<Scene> {
    HELD.with(|h| {
        let h = h.borrow();
        let h = h.as_ref()?;
        Some(Scene { lines: h.lines.clone(), extent: h.extent, pins_stamp: h.pins_stamp, pin_look: h.pin_look, preview: h.preview.clone(), info: h.info.clone(), footer, chip, chip_close: true, shown: ui::Shown::default(), ..Scene::default() })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIST: RECT = RECT { left: 170, top: 100, right: 810, bottom: 340 };
    const PANEL: RECT = RECT { left: 0, top: 100, right: 980, bottom: 740 };

    #[test]
    fn a_panel_grows_out_of_the_list_and_the_list_comes_back() {
        let t = Instant::now();
        let mut way = Way::new(LIST, PANEL, Why::Opens);
        assert_eq!((way.at(t + OPENS), way.seen(t + OPENS)), (LIST, 0.0), "no frame yet: it has not begun");
        way.began = Some(t);
        let mut last = (LIST, 0.0);
        for ms in 1..=220 {
            let now = t + Duration::from_millis(ms);
            let (at, seen) = (way.at(now), way.seen(now));
            assert!(at.left <= last.0.left && at.right >= last.0.right && at.bottom >= last.0.bottom && at.top == 100 && seen >= last.1, "{ms}: {at:?} {seen}");
            last = (at, seen);
        }
        assert_eq!(last, (PANEL, 1.0));
        // Closed half way: from where it is, and the list comes up anew.
        let half = t + OPENS / 2;
        let back = way.turned(LIST, Some(Why::Closes), half);
        assert_eq!((back.at(half), back.seen(half), back.to), (way.at(half), 0.0, LIST));
    }

    #[test]
    fn a_panel_that_changes_on_its_way_goes_on_coming_up() {
        let t = Instant::now();
        let way = Way { began: Some(t), ..Way::new(LIST, PANEL, Why::Opens) };
        let (half, higher) = (t + OPENS / 4, RECT { bottom: 700, ..PANEL });
        let next = way.turned(higher, None, half);
        assert_eq!((next.at(half), next.seen(half), next.to), (way.at(half), way.seen(half), higher));
        let changed = Way::new(PANEL, higher, Why::Changes);
        assert_eq!(changed.seen(t), 1.0, "what is there already is not brought up again");
    }
}
