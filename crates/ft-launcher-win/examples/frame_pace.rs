//! How often the program's windows are drawn while something on them moves, on this screen and without the focus:
//! `cargo run --release -p ft-launcher-win --example frame_pace -- <lyrics|turning|glow|grows> [<seconds>] [<60|30>]`.
//!
//! `lyrics` is the strip with a line whose words are sung, `turning` the input window's bar while an update goes in, `glow` a
//! gauge that says something is over soon, and `grows` the input window on its way to a panel's size and back, again and
//! again. It takes no focus, ends by itself and prints the pictures a second, how long there was between them and the
//! processor time they took. A third word is 动画帧率, which is 极致 without it.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ft_plugin_core::blocks::Line;
use ft_plugin_core::protocol::{Glow, GlowLook, Ring};
use ft_plugin_core::strip::{Progress, Strip};
use ft_prefs_core::prefs::FrameRate;
use ft_ui::footer::{Footer, Renewal};
use ft_ui::gauge::Gauge;
use ft_ui::gpui::AsyncApp;
use ft_ui::input_window::{self as input, InputEvent, Travel};
use ft_ui::picture::Picture;
use ft_ui::strip::{self, Shown, StripEvent};
use windows::Win32::Foundation::{FILETIME, HWND};
use windows::Win32::Graphics::Gdi::{RedrawWindow, RDW_INVALIDATE, RDW_UPDATENOW};
use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
use windows::Win32::UI::HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
use windows::Win32::UI::WindowsAndMessaging::{SetWindowPos, HWND_TOPMOST, SWP_NOACTIVATE, SWP_SHOWWINDOW};

const AT: (i32, i32) = (80, 80);
const SMALL: (i32, i32) = (960, 200);
const LARGE: (i32, i32) = (1200, 800);
const WAY: f32 = 0.22;

thread_local! {
    static DRAWN: RefCell<Vec<Instant>> = const { RefCell::new(Vec::new()) };
    static ASYNC: RefCell<Option<AsyncApp>> = const { RefCell::new(None) };
    static HANDLE: RefCell<Option<input::InputHandle>> = const { RefCell::new(None) };
    static STEPS: RefCell<Vec<Duration>> = const { RefCell::new(Vec::new()) };
    static STEPPING: Cell<bool> = const { Cell::new(false) };
    /// A frame was told of within a step.
    static TOLD: Cell<bool> = const { Cell::new(false) };
    /// The refresh the last step was for.
    static LAST: Cell<Option<Instant>> = const { Cell::new(None) };
    static SINCE: Cell<Option<Instant>> = const { Cell::new(None) };
}

fn drawn() {
    DRAWN.with(|d| d.borrow_mut().push(Instant::now()));
}

struct Lyrics(Shown);

impl strip::StripHost for Lyrics {
    fn shown(&self) -> Option<Shown> {
        drawn();
        Some(self.0.clone())
    }
    fn list_open(&self) -> bool {
        false
    }
    fn still(&self) -> bool {
        false
    }
    fn event(&self, _: StripEvent) {}
}

struct Input(String);

impl input::InputHost for Input {
    fn scene(&self, _: i32, _: i32, _: f32) -> input::Scene {
        drawn();
        let mut scene = input::Scene { footer: Footer { enter: Some("打开".into()), more: true, ..Default::default() }, ..Default::default() };
        match self.0.as_str() {
            "turning" => scene.footer.renewal = Some(Renewal::Under { says: "正在重新启动".into(), part: None }),
            "glow" => {
                let glow = Some(Glow { look: GlowLook::Stripes, step: 3, left: 20, of: 100 });
                scene.gauges = vec![Gauge { plugin: "a".into(), rings: vec![Ring { value: 40, ..Default::default() }], glow, ..Default::default() }];
            }
            _ => scene.travel = Some(Travel { width_px: LARGE.0, height_px: LARGE.1, seen: 1.0 }),
        }
        scene
    }
    fn event(&self, event: InputEvent) {
        if self.0 == "grows" && event == InputEvent::Frame {
            match STEPPING.with(|s| s.get()) {
                true => TOLD.with(|t| t.set(true)),
                false => step_soon(),
            }
        }
    }
    fn clipboard_offers_files(&self) -> bool {
        false
    }
    fn logo(&self, side: u32) -> Option<Picture> {
        let (pixels, side) = ft_launcher_win::logo::for_side(side);
        Picture::from_premultiplied_bgra(side, side, pixels)
    }
}

/// As the program does: from the queue, outside GPUI's own state.
fn step_soon() {
    let cx = ASYNC.with(|a| a.borrow().clone()).expect("the app");
    cx.spawn(async move |_| step()).detach();
}

/// One frame of the way, as `app::glide::step`; the next follows at once where it is due, on a screen with 144 pictures a
/// second, as `centre::Step` has it.
fn step() {
    let from = Instant::now();
    let gone = SINCE.with(|s| s.get()).map_or(0.0, |s| from.duration_since(s).as_secs_f32()) / WAY;
    if SINCE.with(|s| s.get()).is_none() {
        SINCE.with(|s| s.set(Some(from)));
    }
    let part = if (gone as u32).is_multiple_of(2) { gone.fract() } else { 1.0 - gone.fract() };
    let at = |a: i32, b: i32| a + ((b - a) as f32 * part) as i32;
    let Some(handle) = HANDLE.with(|h| h.borrow().clone()) else { return };
    let hwnd = HWND(handle.hwnd() as *mut _);
    STEPPING.with(|s| s.set(true));
    // SAFETY: placing and painting this example's own window.
    unsafe {
        let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), AT.0, AT.1, at(SMALL.0, LARGE.0), at(SMALL.1, LARGE.1), SWP_NOACTIVATE);
        handle.refresh();
        let _ = RedrawWindow(Some(hwnd), None, None, RDW_INVALIDATE | RDW_UPDATENOW);
    }
    STEPPING.with(|s| s.set(false));
    let every = Duration::from_secs(1) / 144;
    let due = LAST.with(|l| l.get()).map_or(from, |last| (last + every).max(from));
    LAST.with(|l| l.set(Some(due)));
    if TOLD.with(|t| t.replace(false)) && Instant::now() >= due + every / 2 {
        step_soon();
    }
    STEPS.with(|s| s.borrow_mut().push(from.elapsed()));
}

fn show(hwnd: isize, (wide, high): (i32, i32)) {
    // SAFETY: placing this example's own window.
    unsafe {
        let _ = SetWindowPos(HWND(hwnd as *mut _), Some(HWND_TOPMOST), AT.0, AT.1, wide, high, SWP_NOACTIVATE | SWP_SHOWWINDOW);
    }
}

/// The processor time of this process, in milliseconds.
fn processor() -> f64 {
    let mut t = [FILETIME::default(); 4];
    let [a, b, kernel, user] = &mut t;
    // SAFETY: a query of this process into locals.
    unsafe { GetProcessTimes(GetCurrentProcess(), a, b, kernel, user) }.expect("the times");
    let of = |t: &FILETIME| ((u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime)) as f64 / 10_000.0;
    of(kernel) + of(user)
}

fn part(sorted: &[f64], of: f64) -> f64 {
    sorted[((sorted.len() - 1) as f64 * of) as usize]
}

fn sorted(mut all: Vec<f64>) -> Vec<f64> {
    all.sort_by(f64::total_cmp);
    all
}

fn main() {
    // SAFETY: the first call of the process, before any window.
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let args: Vec<String> = std::env::args().skip(1).collect();
    let what = args.first().cloned().unwrap_or_else(|| "lyrics".into());
    let seconds = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(5);
    let rate = match args.get(2).map(String::as_str) {
        Some("60") => FrameRate::Sixty,
        Some("30") => FrameRate::Thirty,
        _ => FrameRate::Screen,
    };
    let _ = ft_ui::run(move |cx| {
        ft_ui::pace::set(rate);
        ASYNC.with(|a| *a.borrow_mut() = Some(cx.to_async()));
        if what == "lyrics" {
            let text = "所有动画都应该跟得上屏幕的速度 every word goes along with the song";
            let letters = text.chars().count() as u16;
            let line = Line { at: 0, text: text.into(), sung: vec![(0, 0), (60_000, letters)], under: String::new() };
            let strip = Strip { title: "一首歌".into(), detail: "歌手".into(), lines: vec![line], progress: Some(Progress { at: 0, of: 60_000, moves: true, seeks: true }), ..Default::default() };
            let shown = Shown { plugin: "a".into(), picture: None, images: Arc::from([]), tint: None, strip: Arc::new(strip), came: Instant::now() };
            strip::open(cx, Rc::new(Lyrics(shown)), |h| {
                let h = h.expect("the strip");
                show(h.hwnd(), (960, 90));
                h.refresh();
                std::mem::forget(h);
            });
        } else {
            input::open(cx, Rc::new(Input(what.clone())), |h| {
                let h = h.expect("the window");
                show(h.hwnd(), SMALL);
                h.refresh();
                HANDLE.with(|c| *c.borrow_mut() = Some(h));
            });
        }
        cx.spawn(async move |cx| {
            cx.background_executor().timer(Duration::from_secs(1)).await;
            DRAWN.with(|d| d.borrow_mut().clear());
            STEPS.with(|d| d.borrow_mut().clear());
            let (before, began) = (processor(), Instant::now());
            cx.background_executor().timer(Duration::from_secs(seconds)).await;
            let (used, lasted) = (processor() - before, began.elapsed().as_secs_f64());
            let at = DRAWN.with(|d| d.borrow().clone());
            let between = sorted(at.windows(2).map(|w| (w[1] - w[0]).as_secs_f64() * 1_000.0).collect());
            if between.is_empty() {
                println!("{what}: not drawn");
            } else {
                println!("{what}: {:.1} a second; between them p50 {:.1} p95 {:.1} most {:.1} ms; {:.1} % of a core", at.len() as f64 / lasted, part(&between, 0.5), part(&between, 0.95), part(&between, 1.0), used / lasted / 10.0);
            }
            let steps = STEPS.with(|s| sorted(s.borrow().iter().map(|d| d.as_secs_f64() * 1_000.0).collect()));
            if !steps.is_empty() {
                println!("  {:.1} steps a second, each p50 {:.2} p95 {:.2} ms", steps.len() as f64 / lasted, part(&steps, 0.5), part(&steps, 0.95));
            }
            std::process::exit(0);
        })
        .detach();
    });
}
