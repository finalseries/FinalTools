//! How often the windows are drawn while something on them moves, and what moves for a set time.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;
use std::time::{Duration, Instant};

use ft_prefs_core::prefs::FrameRate;
use gpui::{ease_out_quint, prelude::*, App, Context, ElementId, EntityId, Window, WindowId, WindowOptions};

/// How long a picture stays on a screen that does not say.
const SCREEN: Duration = Duration::from_micros(16_667);

thread_local! {
    static RATE: Cell<FrameRate> = const { Cell::new(FrameRate::Screen) };
    /// The windows and views whose next picture is on its way under a limit: what asks for one meanwhile gets the same.
    static WAITING: RefCell<HashSet<(WindowId, Option<EntityId>)>> = RefCell::new(HashSet::new());
}

/// 动画帧率, for every window from its next picture on. Main thread only, as the windows are.
pub fn set(rate: FrameRate) {
    RATE.with(|r| r.set(rate));
}

/// The time there is at least between two pictures of what moves, or none for as many as the screen has.
fn gap() -> Option<Duration> {
    match RATE.with(|r| r.get()) {
        FrameRate::Screen => None,
        FrameRate::Sixty => Some(SCREEN),
        FrameRate::Thirty => Some(SCREEN * 2),
    }
}

/// What every window of ours is opened with. GPUI draws a window without the focus 30 times a second at most. Ours are
/// often looked at without it: the strip and the cards never take it, and a plug-in's own window has it instead of the input
/// window. The limits for a saving or a hot computer stay.
pub(crate) fn options() -> WindowOptions {
    WindowOptions { inactive_frame_interval: None, ..WindowOptions::default() }
}

/// Draws the view that is being drawn once more, for the next picture of what moves on it.
pub(crate) fn frame(window: &Window) {
    let Some(gap) = gap() else { return window.request_animation_frame() };
    let view = window.current_view();
    once(window, Some(view), gap, move |cx| cx.notify(view));
}

/// Does `then` when the next picture of a window on its way is due: at the earliest once this one is on the screen.
pub(crate) fn next(window: &Window, then: impl FnOnce() + 'static) {
    match gap() {
        None => window.on_next_frame(move |_, _| then()),
        Some(gap) => once(window, None, gap, move |_| then()),
    }
}

fn once(window: &Window, view: Option<EntityId>, gap: Duration, then: impl FnOnce(&mut App) + 'static) {
    let key = (window.window_handle().window_id(), view);
    if WAITING.with(|w| w.borrow_mut().insert(key)) {
        let from = Instant::now();
        wait(window, from, move || from + gap, move |cx| {
            WAITING.with(|w| w.borrow_mut().remove(&key));
            then(cx);
        });
    }
}

/// Does `then` with the picture of the screen that is nearest to `due`, counted `from` the last one.
fn wait(window: &Window, from: Instant, due: impl Fn() -> Instant + 'static, then: impl FnOnce(&mut App) + 'static) {
    window.on_next_frame(move |window: &mut Window, cx: &mut App| {
        if is_due(due() - from, from.elapsed(), window.refresh_interval(cx).unwrap_or(SCREEN)) {
            then(cx);
        } else {
            wait(window, from, due, then);
        }
    });
}

/// Whether this picture of the screen, `gone` after the last one drawn, is the one for a gap of `after`.
fn is_due(after: Duration, gone: Duration, screen: Duration) -> bool {
    gone + screen / 2 >= even(after, screen)
}

/// The whole number of the screen's pictures nearest to a gap. Right between two, as 60 a second is at 90 Hz and 30 at
/// 165, it is always the fewer: else each picture would stay for one number or the other, by chance.
fn even(after: Duration, screen: Duration) -> Duration {
    let pictures = (after.as_secs_f64() / screen.as_secs_f64().max(f64::EPSILON) + 0.48).floor();
    screen * (pictures.max(1.0) as u32)
}

/// The next time a window is drawn, for what moves slower than the screen. It is counted in the screen's own pictures: the
/// system's timers come up to 16 ms late, which would make 20 pictures a second out of 30.
#[derive(Default)]
pub(crate) struct Again(Rc<Cell<Option<Instant>>>);

impl Again {
    #[cfg(test)]
    pub fn waits(&self) -> bool {
        self.0.get().is_some()
    }

    /// Draws the view once more in a moment, or sooner where that was asked for already. A hidden window is not drawn, so
    /// nothing goes on there until it is shown.
    pub fn after<V: 'static>(&self, after: Duration, window: &Window, cx: &Context<V>) {
        let from = Instant::now();
        let due = from + after.max(gap().unwrap_or_default());
        let before = self.0.get();
        self.0.set(Some(before.map_or(due, |before| before.min(due))));
        if before.is_none() {
            let (at, done, view) = (self.0.clone(), self.0.clone(), cx.entity_id());
            wait(window, from, move || at.get().unwrap_or(due), move |cx| {
                done.set(None);
                cx.notify(view);
            });
        }
    }
}

/// How something moves: once or again and again, and evenly or slowing to its end.
#[derive(Clone, Copy)]
pub(crate) struct Move {
    lasts: Duration,
    again: bool,
    eased: bool,
}

impl Move {
    pub fn once(lasts: Duration) -> Move {
        Move { lasts, again: false, eased: false }
    }

    pub fn again(lasts: Duration) -> Move {
        Move { lasts, again: true, eased: false }
    }

    pub fn eased(self) -> Move {
        Move { eased: true, ..self }
    }

    /// Where it is while nothing moves.
    fn still(self) -> (f32, bool) {
        (if self.again { 0.0 } else { 1.0 }, false)
    }

    /// How far it is after `gone`, from 0 to 1, and whether it goes on.
    fn at(self, gone: Duration) -> (f32, bool) {
        let part = gone.as_secs_f32() / self.lasts.as_secs_f32().max(f32::EPSILON);
        let part = if self.again { part.fract() } else { part.min(1.0) };
        (if self.eased { ease_out_quint()(part) } else { part }, self.again || part < 1.0)
    }
}

/// An element that moves from when it is first drawn, as often as [`set`] lets it. Where the person wants nothing to move it is
/// at its end at once, or stands at its start if it would go on and on.
#[derive(IntoElement)]
pub(crate) struct Moving<E: IntoElement + 'static> {
    id: ElementId,
    of: E,
    how: Move,
    draw: Box<dyn FnOnce(E, f32) -> E>,
}

pub(crate) trait Moves: IntoElement + Sized + 'static {
    /// Drawn by `draw` with how far it is, from 0 to 1. Another `id` begins anew.
    fn moves(self, id: impl Into<ElementId>, how: Move, draw: impl FnOnce(Self, f32) -> Self + 'static) -> Moving<Self> {
        Moving { id: id.into(), of: self, how, draw: Box::new(draw) }
    }
}

impl<E: IntoElement + 'static> Moves for E {}

impl<E: IntoElement + 'static> RenderOnce for Moving<E> {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let now = cx.background_executor().now();
        let began = *window.use_keyed_state(self.id, cx, |_, _| now).read(cx);
        let (part, goes_on) = match cx.reduce_motion() {
            true => self.how.still(),
            false => self.how.at(now.saturating_duration_since(began)),
        };
        if goes_on {
            frame(window);
        }
        (self.draw)(self.of, part)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How many pictures a second there are on a screen with so many, each asked for `after` the one before.
    fn drawn(hertz: u32, after: Duration) -> usize {
        stays(hertz, after).len()
    }

    /// For how many pictures of the screen each stays. Each is asked for a little late, by another time each.
    fn stays(hertz: u32, after: Duration) -> Vec<u32> {
        let screen = Duration::from_secs(1) / hertz;
        let (mut all, mut last, mut late) = (Vec::new(), 0, Duration::ZERO);
        for n in 1..=hertz {
            if is_due(after, screen * (n - last) - late, screen) {
                all.push(n - last);
                last = n;
                late = screen * (all.len() as u32 * 7 % 5) / 12;
            }
        }
        all
    }

    #[test]
    fn every_picture_stays_as_long_as_the_others() {
        for hertz in [50, 59, 60, 72, 75, 90, 100, 120, 143, 144, 165, 170, 180, 240, 280, 360] {
            for after in [SCREEN, SCREEN * 2] {
                let stays = stays(hertz, after);
                assert!(stays.iter().all(|s| *s == stays[0]), "{after:?} at {hertz} Hz: {stays:?}");
            }
        }
        assert_eq!((drawn(90, SCREEN), drawn(165, SCREEN * 2)), (90, 33), "right between two");
    }

    #[test]
    fn it_is_drawn_as_often_as_asked_for_on_any_screen() {
        let (sixty, thirty) = (Duration::from_millis(16), Duration::from_millis(33));
        assert_eq!((drawn(60, sixty), drawn(60, thirty)), (60, 30));
        assert_eq!((drawn(120, sixty), drawn(120, thirty)), (60, 30));
        assert_eq!((drawn(143, sixty), drawn(143, thirty)), (71, 28));
        assert_eq!((drawn(240, sixty), drawn(240, thirty)), (60, 30));
    }

    #[test]
    fn a_window_without_the_focus_is_drawn_as_often_as_one_with_it() {
        assert_eq!(options().inactive_frame_interval, None);
        assert!(options().low_power_frame_interval.is_some());
    }

    #[test]
    fn a_limit_is_the_nearest_even_pace_of_the_screen() {
        assert_eq!(gap(), None);
        let of = |rate, hertz| {
            set(rate);
            drawn(hertz, gap().expect("a limit"))
        };
        assert_eq!([60, 120, 143, 240].map(|hertz| of(FrameRate::Sixty, hertz)), [60, 60, 71, 60]);
        assert_eq!([60, 120, 143, 240].map(|hertz| of(FrameRate::Thirty, hertz)), [30, 30, 28, 30]);
    }

    #[test]
    fn what_moves_ends_or_begins_again() {
        let ms = Duration::from_millis;
        let once = Move::once(ms(200));
        assert_eq!([0, 100, 200, 900].map(|t| once.at(ms(t))), [(0.0, true), (0.5, true), (1.0, false), (1.0, false)]);
        assert_eq!(Move::again(ms(200)).at(ms(300)), (0.5, true));
        assert_eq!((once.still(), Move::again(ms(200)).still()), ((1.0, false), (0.0, false)));
        assert!(once.eased().at(ms(50)).0 > 0.5 && once.eased().at(ms(200)) == (1.0, false));
    }
}
