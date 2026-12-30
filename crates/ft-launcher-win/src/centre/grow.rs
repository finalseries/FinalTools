//! The way between the input window's place and the centre's own (04's design, section 14.1): the window starts on the
//! very rectangle the input window has, grows to its size, and on the way back shrinks to where the input window comes up. This
//! is the arithmetic of it and the system's say in whether to move at all; the window is moved by the module above.

use std::cell::Cell;
use std::time::{Duration, Instant};

use windows::core::BOOL;
use windows::Win32::Foundation::{HWND, RECT};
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
    static STEPS: Cell<Option<HWND>> = const { Cell::new(None) };
}

/// A window of ours is put on the next picture of its way and drawn there at once, as long as this is held. That drawing tells
/// of the frame before it, which is no refresh of the screen: a step for each of those made the next at once, and more pictures than
/// the screen shows. The frame that is drawn is told of with the screen's next refresh.
pub struct Step(Option<HWND>);

impl Step {
    pub fn of(hwnd: HWND) -> Step {
        Step(STEPS.with(|s| s.replace(Some(hwnd))))
    }

    /// Whether a frame that window tells of is not to be followed by a step.
    pub fn is_of(hwnd: HWND) -> bool {
        STEPS.with(|s| s.get()) == Some(hwnd)
    }
}

impl Drop for Step {
    fn drop(&mut self) {
        STEPS.with(|s| s.set(self.0));
    }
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
        assert!(Step::is_of(one) && !Step::is_of(other));
        drop(Step::of(other));
        assert!(Step::is_of(one) && !Step::is_of(other));
        drop(outer);
        assert!(!Step::is_of(one));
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
