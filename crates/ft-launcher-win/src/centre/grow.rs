//! The way between the input window's place and the centre's own (04's design, section 14.1): the window starts on the
//! very rectangle the input window has, grows to its size, and on the way back shrinks to where the input window comes up. This
//! is the arithmetic of it and the system's say in whether to move at all; the window is moved by the module above.

use std::cell::{Cell, RefCell};
use std::time::{Duration, Instant};

use windows::core::{BOOL, PCWSTR};
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Gdi::{
    EnumDisplaySettingsW, GetMonitorInfoW, MonitorFromWindow, DEVMODEW, ENUM_CURRENT_SETTINGS, MONITORINFOEXW, MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::UI::WindowsAndMessaging::{SystemParametersInfoW, SPI_GETCLIENTAREAANIMATION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS};

/// How long the window takes to grow, and to shrink: leaving is the shorter, since the person is done with it.
const GROWS: Duration = Duration::from_millis(220);
const SHRINKS: Duration = Duration::from_millis(150);
/// How long after the window's edges what is drawn in it reaches the screen, and some more: two frames at 60 a second.
pub const AHEAD: Duration = Duration::from_millis(34);

/// One way under way, between two pictures of the window on the screen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Way {
    pub from: RECT,
    pub to: RECT,
    /// The picture that is the centre's own, whichever way this goes.
    own: RECT,
    /// How much of the pages is seen at the start; at the end it is all or nothing, by `back`.
    seen: f32,
    /// To the input window.
    pub back: bool,
    /// Set by the first frame, so that a slow one does not eat the way.
    began: Option<Instant>,
}

impl Way {
    pub fn out(from: RECT, to: RECT) -> Way {
        Way { from, to, own: to, seen: 0.0, back: false, began: None }
    }

    pub fn back(from: RECT, to: RECT) -> Way {
        Way { from, to, own: from, seen: 1.0, back: true, began: None }
    }

    /// The way back to `row` from where this one, still growing, is at `now`.
    pub fn left(&self, row: RECT, now: Instant) -> Way {
        Way { from: self.at(now), to: row, own: self.own, seen: self.seen(now), back: true, began: None }
    }

    /// From where this way back is at `now` to the centre's own place again: the person changed their mind.
    pub fn turned(&self, now: Instant) -> Way {
        Way { from: self.at(now), to: self.own, own: self.own, seen: self.seen(now), back: false, began: None }
    }

    pub fn full(&self) -> RECT {
        self.own
    }

    pub fn begin(&mut self, now: Instant) {
        self.began.get_or_insert(now);
    }

    /// How much of the time is gone, from 0 to 1.
    fn gone(&self, now: Instant) -> f32 {
        let lasts = if self.back { SHRINKS } else { GROWS };
        self.began.map_or(0.0, |b| (now.saturating_duration_since(b).as_secs_f32() / lasts.as_secs_f32()).min(1.0))
    }

    pub fn over(&self, now: Instant) -> bool {
        self.gone(now) >= 1.0
    }

    /// Fast at first and slowing to its end, so that the window answers the click at once.
    fn share(&self, now: Instant) -> f32 {
        1.0 - (1.0 - self.gone(now)).powi(3)
    }

    /// The picture at `now`.
    pub fn at(&self, now: Instant) -> RECT {
        let s = self.share(now);
        let between = |a: i32, b: i32| a + ((b - a) as f32 * s).round() as i32;
        RECT {
            left: between(self.from.left, self.to.left),
            top: between(self.from.top, self.to.top),
            right: between(self.from.right, self.to.right),
            bottom: between(self.from.bottom, self.to.bottom),
        }
    }

    /// How much of the pages is seen at `now`.
    pub fn seen(&self, now: Instant) -> f32 {
        let end = if self.back { 0.0 } else { 1.0 };
        self.seen + (end - self.seen) * self.share(now)
    }
}

thread_local! {
    /// The window a step is under way for, and whether that told of a frame meanwhile.
    static STEPS: Cell<Option<(HWND, bool)>> = const { Cell::new(None) };
    /// The refresh of the screen each window's last step was for: the input window and the strip above it are on their way together.
    static LAST: RefCell<Vec<(HWND, Instant)>> = const { RefCell::new(Vec::new()) };
}

/// A window of ours is put on the next picture of its way and drawn there at once, as long as this is held. That drawing tells
/// of the frame before it, which is no refresh of the screen: a step for each of those made the next at once, and more pictures than
/// the screen shows. The frame that is drawn is told of with the screen's next refresh. A step that takes most of the time between
/// two may miss that and wait for the one after it, so [`Step::again`] says to go on at once where the next is due by then.
pub struct Step {
    /// The refresh this step is for, and the time between two.
    due: Instant,
    every: Duration,
    before: Option<(HWND, bool)>,
}

impl Step {
    pub fn of(hwnd: HWND) -> Step {
        let (now, every) = (Instant::now(), refresh(hwnd));
        let due = LAST.with_borrow_mut(|all| {
            let due = turn(all.iter().find(|(of, _)| *of == hwnd).map(|(_, at)| *at), now, every);
            // One from a second ago says nothing of the next.
            all.retain(|(of, at)| *of != hwnd && *at + Duration::from_secs(1) > now);
            all.push((hwnd, due));
            due
        });
        Step { due, every, before: STEPS.with(|s| s.replace(Some((hwnd, false)))) }
    }

    /// Whether a frame that window tells of is its step's own, and not to be followed by another here.
    pub fn takes(hwnd: HWND) -> bool {
        let is = STEPS.with(|s| s.get()).is_some_and(|(of, _)| of == hwnd);
        if is {
            STEPS.with(|s| s.set(Some((hwnd, true))));
        }
        is
    }

    /// The step is done: whether the next is to follow at once.
    pub fn again(self) -> bool {
        let told = STEPS.with(|s| s.get()).is_some_and(|(_, told)| told);
        told && follows(self.due, Instant::now(), self.every)
    }
}

impl Drop for Step {
    fn drop(&mut self) {
        STEPS.with(|s| s.set(self.before));
    }
}

/// The refresh a step that begins `now` is for: the one after the last step's, or this moment where that is past.
fn turn(last: Option<Instant>, now: Instant, every: Duration) -> Instant {
    last.map_or(now, |last| (last + every).max(now))
}

/// Whether the step after the one for `due` is to begin `now`: never more than half a refresh ahead of the screen, so that
/// there are no more steps than refreshes.
fn follows(due: Instant, now: Instant, every: Duration) -> bool {
    now >= due + every / 2
}

/// How long a picture stays on the screen the window is on. The window's own device context would tell of the main screen's rate
/// wherever the window is, so the screen itself is asked.
fn refresh(hwnd: HWND) -> Duration {
    let mut screen = MONITORINFOEXW::default();
    screen.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    let mut mode = DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, ..Default::default() };
    // SAFETY: documented queries into locals of the sizes they name; the name is read only where the first has filled it in.
    let read = unsafe {
        GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), std::ptr::from_mut(&mut screen).cast()).as_bool()
            && EnumDisplaySettingsW(PCWSTR(screen.szDevice.as_ptr()), ENUM_CURRENT_SETTINGS, &mut mode).as_bool()
    };
    stays(if read { mode.dmDisplayFrequency } else { 0 })
}

/// How long a picture stays at so many a second. 0 and 1 stand for the hardware's own, which is not said.
fn stays(hertz: u32) -> Duration {
    Duration::from_secs(1) / if hertz > 1 { hertz } else { 60 }
}

/// Whether the system animates what is inside windows: the person's own switch, 动画效果 in Windows' settings.
pub fn wanted() -> bool {
    let mut on = BOOL::from(true);
    // SAFETY: a documented query into a local of the size it names.
    let read = unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some(std::ptr::from_mut(&mut on).cast()), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)) };
    read.is_err() || on.as_bool()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_step_is_of_its_own_window_and_ends_with_it() {
        let (one, other) = (HWND(16 as *mut _), HWND(32 as *mut _));
        let outer = Step::of(one);
        assert!(Step::takes(one) && !Step::takes(other));
        drop(Step::of(other));
        assert!(Step::takes(one) && !Step::takes(other));
        drop(outer);
        assert!(!Step::takes(one));
    }

    #[test]
    fn a_step_follows_at_once_only_where_a_refresh_was_missed() {
        let hwnd = HWND(16 as *mut _);
        assert!(!Step::of(hwnd).again(), "nothing was told");
        let hwnd = HWND(32 as *mut _);
        let step = Step::of(hwnd);
        assert!(Step::takes(hwnd));
        std::thread::sleep(refresh(hwnd));
        assert!(step.again());
    }

    #[test]
    fn a_screen_that_does_not_say_its_rate_is_taken_for_60() {
        assert_eq!([0, 1, 60].map(stays), [Duration::from_secs(1) / 60; 3]);
        assert_eq!(stays(144), Duration::from_secs(1) / 144);
    }

    #[test]
    fn two_windows_on_their_way_together_each_keep_to_the_screen() {
        let (one, other) = (HWND(16 as *mut _), HWND(32 as *mut _));
        let first = [Step::of(one).due, Step::of(other).due];
        let then = [Step::of(one), Step::of(other)];
        for (first, then) in first.into_iter().zip(&then) {
            assert!(then.due >= first + then.every, "the other's step made it forget its own");
        }
    }

    /// How many steps there are in a second at 144 Hz where each takes so long: the next at once, or with the next refresh.
    fn steps(took: Duration) -> u32 {
        let (began, every) = (Instant::now(), Duration::from_secs(1) / 144);
        let (mut now, mut last, mut count) = (began, None, 0);
        while now < began + Duration::from_secs(1) {
            let due = turn(last, now, every);
            (last, count) = (Some(due), count + 1);
            now += took;
            if !follows(due, now, every) {
                let gone = (now - began).as_nanos() / every.as_nanos() + 1;
                now = began + every * gone as u32;
            }
        }
        count
    }

    #[test]
    fn there_are_as_many_steps_as_refreshes_or_as_there_is_time_for() {
        let of = |tenths: u64| steps(Duration::from_micros(tenths * 100));
        for tenths in [5, 20, 34, 40, 49, 60, 69] {
            assert!((138..=148).contains(&of(tenths)), "{tenths}: {}", of(tenths));
        }
        assert!((123..=127).contains(&of(80)), "{}", of(80));
        assert!((82..=86).contains(&of(120)), "{}", of(120));
    }

    const SMALL: RECT = RECT { left: 140, top: 100, right: 780, bottom: 156 };
    const LARGE: RECT = RECT { left: 0, top: 100, right: 920, bottom: 760 };

    /// The window starts where the input window is, never leaves the way between the two and ends on its own place.
    #[test]
    fn it_grows_from_the_input_window_s_place_to_its_own() {
        let t = Instant::now();
        let mut way = Way::out(SMALL, LARGE);
        assert_eq!((way.at(t + GROWS), way.over(t + GROWS)), (SMALL, false), "no frame yet: it has not begun");
        way.begin(t);
        way.begin(t + GROWS);
        assert_eq!((way.at(t), way.seen(t)), (SMALL, 0.0));
        let mut last = SMALL;
        for ms in 1..220 {
            let at = way.at(t + Duration::from_millis(ms));
            assert!(at.left <= last.left && at.right >= last.right && at.bottom >= last.bottom && at.top == 100, "{ms}: {at:?}");
            last = at;
        }
        assert_eq!((way.at(t + GROWS), way.seen(t + GROWS), way.over(t + GROWS)), (LARGE, 1.0, true));
    }

    /// Turned half way, it goes on from where it is and from how much of the pages is seen there.
    #[test]
    fn a_way_turned_goes_on_from_where_it_is() {
        let t = Instant::now();
        let mut way = Way::back(LARGE, SMALL);
        way.begin(t);
        let half = t + SHRINKS / 2;
        let turned = way.turned(half);
        assert_eq!((turned.at(half), turned.seen(half)), (way.at(half), way.seen(half)));
        assert_eq!((turned.to, turned.back), (LARGE, false));
        assert_eq!((way.full(), turned.full()), (LARGE, LARGE));
    }

    /// Left while it still grows, it shrinks from where it is, and knows its own size all the while.
    #[test]
    fn a_way_left_half_grown_keeps_the_centre_s_own_size() {
        let t = Instant::now();
        let mut way = Way::out(SMALL, LARGE);
        way.begin(t);
        let half = t + GROWS / 2;
        let left = way.left(SMALL, half);
        assert_eq!((left.at(half), left.seen(half), left.to, left.back), (way.at(half), way.seen(half), SMALL, true));
        assert_eq!((left.full(), left.turned(half).to), (LARGE, LARGE));
    }
}
