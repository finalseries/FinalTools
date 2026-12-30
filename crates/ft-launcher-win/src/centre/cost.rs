//! What 动画帧率 costs on this computer: for two seconds the page has a ring that goes round, and the pictures the window drew
//! meanwhile, the processor time the program took and its share of the graphics card are read. Nothing is guessed from another computer's numbers.

use std::cell::{Cell, RefCell};
use std::time::{Duration, Instant};

use ft_common::{tr, trf};
use ft_prefs_core::prefs::FrameRate;
use windows::Win32::Foundation::FILETIME;
use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};

use super::graphics::{Graphics, Said};

/// The first of these goes by before it is counted: what the choice itself had to draw is not the animation's.
pub const EVERY_MS: u32 = 500;
const LASTS: Duration = Duration::from_millis(1_950);
/// With fewer pictures than this the window was not to be seen.
const FEWEST: u32 = 10;
/// How many ticks the graphics card is waited for, before the measuring and after it.
const SOON: u8 = 6;

#[derive(Clone, Copy, Debug, PartialEq)]
struct Cost {
    a_second: f64,
    /// Of all the processors of the computer, as Task Manager counts it.
    percent: f64,
    /// Of the graphics card; none where the system does not tell.
    graphics: Option<f64>,
}

#[derive(Clone, Copy, Debug)]
struct From {
    at: Instant,
    pictures: u32,
    used: Duration,
}

impl From {
    fn now() -> From {
        From { at: Instant::now(), pictures: PICTURES.with(|p| p.get()), used: used() }
    }
}

#[derive(Clone, Copy, Debug)]
enum Step {
    /// Until the graphics card's counters count: the first read of them takes processor time of its own.
    Soon(u8),
    Counts(From),
    /// Only the graphics card's share is still to come.
    Asked(Cost, u8),
}

#[derive(Clone, Copy, Default)]
struct State {
    /// The one that is measured, and how far that is.
    under: Option<(FrameRate, Step)>,
    found: [Option<Cost>; FrameRate::ALL.len()],
    missed: Option<Missed>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Missed {
    /// The window was not to be seen.
    Hidden,
    /// The person has the system's animations off, so nothing moves.
    Still,
}

thread_local! {
    static STATE: Cell<State> = Cell::new(State::default());
    static PICTURES: Cell<u32> = const { Cell::new(0) };
    static GRAPHICS: RefCell<Option<Graphics>> = const { RefCell::new(None) };
}

/// The window draws a picture.
pub fn drawn() {
    PICTURES.with(|p| p.set(p.get().wrapping_add(1)));
}

pub fn begin(rate: FrameRate) {
    if super::animates() {
        return start(rate);
    }
    stop();
    STATE.with(|s| s.set(State { missed: Some(Missed::Still), ..s.get() }));
}

fn start(rate: FrameRate) {
    GRAPHICS.with(|g| g.replace(Some(Graphics::begin())));
    STATE.with(|s| s.set(State { under: Some((rate, Step::Soon(0))), missed: None, ..s.get() }));
}

/// The page is left: what was under way is dropped, what was found stays.
pub fn stop() {
    GRAPHICS.with(|g| g.take());
    STATE.with(|s| s.set(State { under: None, missed: None, ..s.get() }));
}

pub fn is_under_way() -> bool {
    STATE.with(|s| s.get()).under.is_some()
}

/// A tick of the timer; true once it is done.
pub fn look() -> bool {
    let mut s = STATE.with(|s| s.get());
    let Some((rate, step)) = s.under else { return true };
    let said = GRAPHICS.with(|g| g.borrow().as_ref().map_or(Said::Share(None), |g| g.said(matches!(step, Step::Asked(..)))));
    let next = match step {
        Step::Soon(ticks) if said == Said::Wait && ticks < SOON => Some(Step::Soon(ticks + 1)),
        Step::Soon(_) => Some(Step::Counts(From::now())),
        Step::Counts(from) if from.at.elapsed() < LASTS => Some(step),
        Step::Counts(from) => {
            let cost = cost(from, From::now(), std::thread::available_parallelism().map_or(1, |n| n.get()));
            s.missed = cost.is_none().then_some(Missed::Hidden);
            cost.map(|cost| {
                GRAPHICS.with(|g| g.borrow().iter().for_each(Graphics::ask));
                Step::Asked(cost, 0)
            })
        }
        Step::Asked(cost, ticks) if said == Said::Wait && ticks < SOON => Some(Step::Asked(cost, ticks + 1)),
        Step::Asked(cost, _) => {
            let graphics = if let Said::Share(share) = said { share } else { None };
            if let Some(k) = FrameRate::ALL.iter().position(|r| *r == rate) {
                s.found[k] = Some(Cost { graphics, ..cost });
            }
            None
        }
    };
    s.under = next.map(|step| (rate, step));
    STATE.with(|c| c.set(s));
    if next.is_none() {
        GRAPHICS.with(|g| g.take());
    }
    next.is_none()
}

fn cost(from: From, to: From, processors: usize) -> Option<Cost> {
    let pictures = to.pictures.wrapping_sub(from.pictures);
    let lasted = to.at.duration_since(from.at).as_secs_f64();
    (pictures >= FEWEST && lasted > 0.0).then(|| Cost {
        a_second: f64::from(pictures) / lasted,
        percent: to.used.saturating_sub(from.used).as_secs_f64() / lasted / processors.max(1) as f64 * 100.0,
        graphics: None,
    })
}

/// The processor time this program has taken so far.
fn used() -> Duration {
    let [mut made, mut ended, mut kernel, mut user] = [FILETIME::default(); 4];
    // SAFETY: a query of this process into locals.
    let read = unsafe { GetProcessTimes(GetCurrentProcess(), &mut made, &mut ended, &mut kernel, &mut user) };
    let of = |t: FILETIME| (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime);
    read.map_or(Duration::ZERO, |()| Duration::from_nanos((of(kernel) + of(user)) * 100))
}

/// What the page says of it, a line for each that was measured.
pub fn says() -> String {
    let s = STATE.with(|s| s.get());
    let mut lines: Vec<String> = FrameRate::ALL.iter().zip(s.found).filter_map(|(rate, found)| Some(line(*rate, found?))).collect();
    if s.under.is_some() {
        lines.push(tr!("正在测量，需要几秒…", "Measuring. This takes a few seconds…").to_string());
    } else if s.missed == Some(Missed::Still) {
        lines.push(tr!("Windows 的动画效果已关闭，没有动画可以测量。", "Animation effects are off in Windows, so there’s nothing to measure.").to_string());
    } else if s.missed == Some(Missed::Hidden) {
        lines.push(tr!("没有测到。请让这个窗口显示在屏幕上，再测一次。", "Couldn’t measure. Keep this window visible, then try again.").to_string());
    } else if lines.is_empty() {
        lines.push(tr!("选择一项，或点「测量」，查看在这台电脑上的消耗。", "Select an option or choose Measure to see what it uses on this PC.").to_string());
    }
    lines.join("\n")
}

fn line(rate: FrameRate, cost: Cost) -> String {
    let name = match rate {
        FrameRate::Screen => tr!("极致", "Smoothest"),
        FrameRate::Sixty => tr!("平衡", "Balanced"),
        FrameRate::Thirty => tr!("省电", "Save power"),
    };
    let frames = cost.a_second.round();
    let cpu = share(cost.percent);
    match cost.graphics.map(share) {
        Some(gpu) => trf!("{name}：实测 {frames} 帧，CPU {cpu}，显卡 {gpu}", "{name}: {frames} fps measured, CPU {cpu}, GPU {gpu}"),
        None => trf!("{name}：实测 {frames} 帧，CPU {cpu}", "{name}: {frames} fps measured, CPU {cpu}"),
    }
}

fn share(percent: f64) -> String {
    if percent < 0.1 {
        return tr!("不到 0.1%", "under 0.1%").to_string();
    }
    format!("{percent:.1}%")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_a_part_of_all_the_processors() {
        let at = Instant::now();
        let from = From { at, pictures: u32::MAX - 9, used: Duration::from_secs(5) };
        let to = From { at: at + Duration::from_secs(2), pictures: 278, used: Duration::from_millis(5_400) };
        let cost = cost(from, to, 20).expect("a window that is seen");
        assert_eq!((cost.a_second, cost.percent.round()), (144.0, 1.0), "0.4 s in 2 s is a fifth of one of twenty");
        assert_eq!(super::cost(from, From { pictures: u32::MAX, ..to }, 20), None, "hardly drawn: not seen");
    }

    #[test]
    fn it_says_the_graphics_card_where_that_is_known() {
        let cost = Cost { a_second: 143.6, percent: 1.26, graphics: Some(0.04) };
        let said = line(FrameRate::Screen, cost);
        assert!(said.contains("144") && said.contains("1.3%") && said.contains("0.1%"), "{said}");
        assert_eq!(line(FrameRate::Screen, Cost { graphics: None, ..cost }).matches('%').count(), 1);
    }

    #[test]
    fn it_is_measured_after_a_moment_and_kept_when_the_page_is_left() {
        assert!(look(), "nothing is under way");
        start(FrameRate::Sixty);
        // Without the graphics card's counters, which are the computer's: it is waited for and then done without.
        GRAPHICS.with(|g| g.take());
        assert!(!look() && !look(), "it has only begun");
        let s = STATE.with(|s| s.get());
        let Some((rate, Step::Counts(from))) = s.under else { panic!("it counts by now: {:?}", s.under) };
        let from = From { at: from.at.checked_sub(LASTS).expect("later than the start of the computer"), ..from };
        STATE.with(|c| c.set(State { under: Some((rate, Step::Counts(from))), ..s }));
        (0..140).for_each(|_| drawn());
        assert!(!look() && is_under_way(), "the graphics card's share is still to come");
        assert!(look() && !is_under_way());
        assert!(STATE.with(|s| s.get()).found[1].is_some_and(|c| c.a_second > 60.0));
        assert!(!says().contains("显卡") && !says().contains("GPU"), "what is not known is not said: {}", says());
        start(FrameRate::Thirty);
        stop();
        let s = STATE.with(|s| s.get());
        assert!(s.under.is_none() && s.found[1].is_some() && s.found[0].is_none());
        assert_eq!(says().lines().count(), 1);
    }
}
