//! The strip over the input window (08-plugins: `docs/08-plugins/panel.md`, section 5) as the app sees it: a window of its
//! own above the input window's top, and the list under its capsule; and what a gauge at the end of the input row says,
//! which hangs under the row, with the others of its kind over it. None ever has the keyboard or the activation, so the box goes on taking what is typed, and
//! the input window stays what it is.
//!
//! They are made when a plug-in first has something to show. They follow the input window: shown after its first frame,
//! moved with it, hidden with it, and not there while a plug-in's panel or a confirm step has the window.

use std::collections::VecDeque;
use std::rc::Rc;

use ft_plugin_core::protocol::GaugeOther;
use ft_plugin_core::strip::Act;
use ft_ui::gpui::AsyncApp;
use ft_ui::input_window::GaugeAt;
use ft_ui::strip::{self as ui, CardHandle, ListHandle, Says, Shown, StackHandle, StripEvent, StripHandle, StripHost};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST};

use super::*;

/// One of the windows: which is made, and what stands in front of GPUI's own procedure.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Which {
    Strip = 0,
    List = 1,
    Card = 2,
    Stack = 3,
}

/// The input row, how far under it a card hangs and from the window's right edge at least, and half a gauge, in logical
/// units.
const ROW: f32 = 48.0;
const CARD_OFF: f32 = 2.0;
const CARD_RIGHT: f32 = 8.0;
const HALF_GAUGE: f32 = 18.0;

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
    static CARD: RefCell<Option<CardHandle>> = const { RefCell::new(None) };
    static STACK: RefCell<Option<StackHandle>> = const { RefCell::new(None) };
    static NATIVE: [Cell<Native>; 4] = const { [const { Cell::new(Native { hwnd: HWND(std::ptr::null_mut()), proc: None, asked: false, placing: None }) }; 4] };
    /// What is on the strip, while it is to be seen.
    static SHOWN: RefCell<Option<Shown>> = const { RefCell::new(None) };
    /// The gauge the pointer is on, how far its middle is from the input window's left edge, and since when.
    static OVER: RefCell<Option<(GaugeAt, Instant)>> = const { RefCell::new(None) };
    /// What that gauge says, while it is to be seen.
    static SAYS: RefCell<Option<Says>> = const { RefCell::new(None) };
    static FOLD: Cell<Option<Fold>> = const { Cell::new(None) };
    /// What was on the strip last, which it still shows as it goes.
    static LAST: RefCell<Option<Shown>> = const { RefCell::new(None) };
    static LIST_OPEN: Cell<bool> = const { Cell::new(false) };
    static EVENTS: RefCell<VecDeque<StripEvent>> = const { RefCell::new(VecDeque::new()) };
}

/// How long the strip takes to come out of the input window's top as a panel goes, and to go into it.
const COMES: Duration = Duration::from_millis(190);
const GOES: Duration = Duration::from_millis(120);

/// The strip coming out of the input window's top, or going into it.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Fold {
    /// Its rectangle when all of it is there.
    full: RECT,
    comes: bool,
    /// How much of it was there at the start.
    from: f32,
    began: Option<Instant>,
}

impl Fold {
    fn gone(&self, now: Instant) -> f32 {
        let lasts = if self.comes { COMES } else { GOES };
        self.began.map_or(0.0, |b| (now.saturating_duration_since(b).as_secs_f32() / lasts.as_secs_f32()).min(1.0))
    }

    /// How much of it is there at `now`.
    fn there(&self, now: Instant) -> f32 {
        let end = if self.comes { 1.0 } else { 0.0 };
        self.from + (end - self.from) * (1.0 - (1.0 - self.gone(now)).powi(3))
    }

    fn at(&self, now: Instant) -> RECT {
        let high = ((self.full.bottom - self.full.top) as f32 * self.there(now)).round() as i32;
        RECT { top: self.full.bottom - high.max(1), ..self.full }
    }
}

struct Host;

impl StripHost for Host {
    fn visible(&self) -> bool {
        let hwnd = native(Which::Strip).hwnd;
        // SAFETY: plain query of our own window.
        !hwnd.is_invalid() && unsafe { IsWindowVisible(hwnd).as_bool() }
    }

    fn shown(&self) -> Option<Shown> {
        SHOWN.with(|s| s.borrow().clone()).or_else(|| FOLD.with(|f| f.get()).and_then(|_| LAST.with(|l| l.borrow().clone())))
    }

    fn folds(&self) -> Option<f32> {
        FOLD.with(|f| f.get()).map(|f| f.there(Instant::now()))
    }

    fn list_open(&self) -> bool {
        LIST_OPEN.with(|l| l.get())
    }

    fn says(&self) -> Option<Says> {
        SAYS.with(|s| s.borrow().clone())
    }

    fn still(&self) -> bool {
        !crate::centre::animates()
    }

    fn event(&self, event: StripEvent) {
        if matches!(event, StripEvent::Frame) && crate::centre::Step::takes(native(Which::Strip).hwnd) {
            return;
        }
        tell(event);
    }
}

/// Puts an event in the queue, for the app's own message.
fn tell(event: StripEvent) {
    EVENTS.with(|q| q.borrow_mut().push_back(event));
    let _ = post_to(handles().hwnd.0 as isize, gui::WM_UI);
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
    let failed = |e| log(&format!("strip: a window was not made ({e:#}); it does not show"));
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
            Which::Card => ui::open_card(cx, Rc::new(Host), move |made| match made {
                Ok(h) => {
                    h.set_rounded(ready(which, h.hwnd()));
                    CARD.with(|s| *s.borrow_mut() = Some(h));
                    settle();
                }
                Err(e) => failed(e),
            }),
            Which::Stack => ui::open_stack(cx, Rc::new(Host), move |made| match made {
                Ok(h) => {
                    h.set_rounded(ready(which, h.hwnd()));
                    STACK.with(|s| *s.borrow_mut() = Some(h));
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
    let under = if which == Which::List { native(Which::Strip).hwnd } else { handles().input };
    // SAFETY: our own window on this thread; the procedure it had is kept and called for everything not taken here.
    unsafe {
        let ours: unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT = match which {
            Which::Strip => strip_proc,
            Which::List => list_proc,
            Which::Card => card_proc,
            Which::Stack => stack_proc,
        };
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

unsafe extern "system" fn card_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    on_message(Which::Card, hwnd, msg, wp, lp)
}

unsafe extern "system" fn stack_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    on_message(Which::Stack, hwnd, msg, wp, lp)
}

fn on_message(which: Which, hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let n = native(which);
    // SAFETY: the procedure the window had, called with the message as it came.
    let gpui = |lp: LPARAM| unsafe { CallWindowProcW(n.proc, hwnd, msg, wp, lp) };
    match msg {
        // The pointer goes through them, to what they lie on.
        WM_NCHITTEST if matches!(which, Which::Card | Which::Stack) => LRESULT(HTTRANSPARENT as isize),
        // The box keeps the keyboard, and the input window the activation.
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        // All of it is its client area, as of the input window.
        WM_NCCALCSIZE if wp.0 != 0 => LRESULT(0),
        // As low as it is put. The system would keep it as high as a caption, and it would come down over the input window
        // from half way on.
        WM_WINDOWPOSCHANGING if which == Which::Strip && FOLD.with(|f| f.get()).is_some() => LRESULT(0),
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
    if free(a) { a.plugins.strip() } else { None }
}

/// The input window is the launcher's own, with neither a panel nor a confirm step in it.
fn free(a: &App) -> bool {
    a.surface.shown() != Some(Mode::History) && !a.plugins.is_open() && a.session.confirm().is_none()
}

/// The room over the input window that the strip needs, in pixels.
pub(super) fn room(dpi: ft_launcher_core::placement::Dpi, height: u32) -> i32 {
    dpi.px(height) + dpi.px(ui::GAP as u32)
}

fn needs_room(p: &ft_launcher_core::placement::Placement, placed: Option<u32>, now: Option<u32>) -> bool {
    !p.centred && now.is_some() && placed != now
}

/// Something of what is shown may have changed: the strip shows it, or goes. Nothing while the app's state is in use: the
/// change that is made then is drawn after it.
pub(super) fn settle() {
    let Some((wanted, move_to)) = APP.with(|cell| {
        let state = cell.try_borrow_mut().ok()?;
        let a = state.as_ref()?;
        let shown = wanted(a);
        let height = shown.as_ref().map(|s| s.strip.height());
        let move_to = a
            .session
            .placement()
            .copied()
            .filter(|p| a.surface.shown() == Some(Mode::Launcher) && needs_room(p, a.strip_at_place, height) && !gui::moving());
        Some((shown, move_to))
    }) else {
        return;
    };
    let changed = SHOWN.with(|s| {
        let mut s = s.borrow_mut();
        let changed = *s != wanted;
        if s.is_some() && wanted.is_none() {
            LAST.with(|l| *l.borrow_mut() = s.clone());
        }
        *s = wanted;
        changed
    });
    // SetWindowPos can call follow synchronously. Publish the new strip and release both borrows first.
    if let Some(p) = move_to {
        place(p);
    }
    follow();
    if changed {
        refresh();
    }
    settle_card();
}

/// The pointer came to a gauge that has a card, or to none.
pub(super) fn over(gauge: Option<GaugeAt>) {
    let changed = OVER.with(|o| {
        let mut o = o.borrow_mut();
        if o.as_ref().map(|(at, _)| at) == gauge.as_ref() {
            return false;
        }
        *o = gauge.map(|at| (at, Instant::now()));
        true
    });
    if changed {
        settle_card();
    }
}

/// What the gauge under the pointer says shows as it is now, or goes. Nothing while the app's state is in use.
fn settle_card() {
    let over = OVER.with(|o| o.borrow().clone());
    if over.is_none() && SAYS.with(|s| s.borrow().is_none()) {
        return;
    }
    let of = |a: &App| {
        let (at, since) = over.as_ref()?;
        let gauge = a.plugins.gauges().into_iter().nth(at.which).filter(|g| g.plugin == at.plugin && g.card.is_some() && free(a) && a.session.text().is_empty())?;
        Some((Says { gauge, since: *since, others: 0 }, at.middle))
    };
    let Some(now) = APP.with(|a| a.try_borrow().ok().map(|a| a.as_ref().and_then(of))) else { return };
    let place = now.as_ref().and_then(|(says, x)| {
        let (rect, work, dpi) = input_place()?;
        let card = card_place(rect, work, dpi, *x, says.gauge.card.as_ref().map(ui::card_height)?);
        Some((card, stack_place(rect, card, work, dpi, *x, &says.gauge.others)))
    });
    let (place, stack) = place.map_or((None, None), |(card, stack)| (Some(card), stack));
    let says = now.filter(|_| place.is_some()).map(|(says, _)| Says { others: stack.map_or(0, |(seen, _)| seen), ..says });
    if says.is_none() {
        OVER.with(|o| *o.borrow_mut() = None);
    }
    let changed = SAYS.with(|s| s.replace(says.clone()) != says);
    // Before it comes, or it would come as what it was last.
    if changed {
        if let Some(h) = CARD.with(|s| s.borrow().clone()) {
            h.refresh();
        }
        if let Some(h) = STACK.with(|s| s.borrow().clone()) {
            h.refresh();
        }
    }
    if put(Which::Card, place) | put(Which::Stack, stack.map(|(_, at)| at)) {
        write_test_state();
    }
}

/// Where what a gauge says goes, `high` high, for the gauge whose middle is `x` from the left edge of the input window at
/// `input`: under the row, or over it where the work area ends.
fn card_place(input: RECT, work: RECT, dpi: ft_launcher_core::placement::Dpi, x: f32, high: f32) -> RECT {
    let px = |v: f32| (v * dpi.0 as f32 / 96.0).round() as i32;
    let (wide, high) = (px(ui::CARD_WIDTH), px(high));
    let left = (input.left + px(x) - wide / 2).min(input.right - px(CARD_RIGHT) - wide).max(input.left);
    let under = input.top + px(ROW + CARD_OFF);
    let top = if under + high <= work.bottom { under } else { input.top - px(CARD_OFF) - high };
    RECT { left, top, right: left + wide, bottom: top + high }
}

/// Where those that stand over the gauge whose middle is `x` from the left edge of the input window at `input` go, and how many
/// of them there is room for: over the row, and over the card at `card` where that is there. None where there is room for none.
fn stack_place(input: RECT, card: RECT, work: RECT, dpi: ft_launcher_core::placement::Dpi, x: f32, others: &[GaugeOther]) -> Option<(usize, RECT)> {
    let px = |v: f32| (v * dpi.0 as f32 / 96.0).round() as i32;
    let bottom = input.top.min(card.top) - px(CARD_OFF);
    let seen = ui::stack_fits(others.len(), (bottom - work.top) as f32 * 96.0 / dpi.0 as f32);
    let right = input.left + px(x + ui::STACK_RIGHT);
    let at = RECT { left: right - px(ui::stack_width(others)), top: bottom - px(ui::stack_height(seen, others.len())), right, bottom };
    (seen > 0).then_some((seen, at))
}

/// The pointer is still on the gauge that says something: the input window does not hear of one that left it.
fn look() {
    let on = OVER.with(|o| o.borrow().as_ref().map(|(at, _)| at.middle)).is_some_and(|x| {
        let (Some((r, _, dpi)), mut p) = (input_place(), POINT::default()) else { return false };
        // SAFETY: reads the pointer's place.
        let known = unsafe { GetCursorPos(&mut p) }.is_ok();
        let px = |v: f32| (v * dpi.0 as f32 / 96.0).round() as i32;
        known && (p.x - r.left - px(x)).abs() <= px(HALF_GAUGE) && (p.y - r.top - px(ROW / 2.0)).abs() <= px(HALF_GAUGE)
    });
    if !on {
        over(None);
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
fn places(input: RECT, work: RECT, dpi: ft_launcher_core::placement::Dpi, height: u32, list: Option<f32>) -> Option<(RECT, Option<RECT>)> {
    let top = input.top - room(dpi, height);
    if top < work.top {
        return None;
    }
    let strip = RECT { left: input.left, top, right: input.right, bottom: top + dpi.px(height) };
    let list = list.map(|high| {
        let (top, right) = (strip.top + dpi.px(ui::LIST_TOP as u32), strip.right - dpi.px(ui::LIST_RIGHT as u32));
        RECT { left: (right - dpi.px(ui::LIST_WIDTH as u32)).max(strip.left), top, right, bottom: (top + dpi.px(high.ceil() as u32)).min(work.bottom) }
    });
    Some((strip, list))
}

/// The input window's rectangle, its monitor's work area and its DPI; `None` while it is hidden.
fn input_place() -> Option<(RECT, RECT, ft_launcher_core::placement::Dpi)> {
    let input = handles().input;
    // SAFETY: plain queries of our own window.
    unsafe {
        let (rect, mut mi) = (glide::rests(), MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() });
        let _ = GetMonitorInfoW(MonitorFromWindow(input, MONITOR_DEFAULTTONEAREST), &mut mi);
        IsWindowVisible(input).as_bool().then(|| (rect, mi.rcWork, ft_launcher_core::placement::Dpi(GetDpiForWindow(input).max(96))))
    }
}

/// The windows stand where the input window is now, or are hidden with it.
pub(super) fn follow() {
    let shown = SHOWN.with(|s| s.borrow().clone());
    let place = input_place();
    if place.is_none() {
        over(None);
    }
    let Some((shown, (rect, work, dpi))) = shown.zip(place) else { return hide(place.is_some()) };
    if LIST_OPEN.with(|l| l.get()) && shown.strip.choice.is_none() {
        LIST_OPEN.with(|l| l.set(false));
    }
    let list = shown.strip.choice.as_ref().filter(|_| LIST_OPEN.with(|l| l.get())).map(ui::list_height);
    let Some((strip, list)) = places(rect, work, dpi, shown.strip.height(), list) else { return hide(false) };
    if put_strip(Some(strip), true) | put(Which::List, list) {
        write_test_state();
    }
}

/// `seen`: the input window stays, and the strip goes into it.
fn hide(seen: bool) {
    LIST_OPEN.with(|l| l.set(false));
    if put(Which::List, None) | put_strip(None, seen) {
        write_test_state();
    }
}

/// The strip stands at `at`, or goes; whether it came or went. While a panel comes or goes it does so with it, as far as
/// Windows is to animate that.
fn put_strip(at: Option<RECT>, seen: bool) -> bool {
    let hwnd = native(Which::Strip).hwnd;
    // SAFETY: plain queries of our own window.
    let is = unsafe {
        let mut r = RECT::default();
        (!hwnd.is_invalid() && IsWindowVisible(hwnd).as_bool() && GetWindowRect(hwnd, &mut r).is_ok()).then_some(r)
    };
    let (fold, now) = (FOLD.with(|f| f.get()), Instant::now());
    // One whose frames do not come is as good as over.
    let fold = fold.filter(|f| is.is_some() && f.began.is_none_or(|b| now.saturating_duration_since(b) < 4 * COMES));
    let moves = seen && !hwnd.is_invalid() && crate::centre::animates();
    let next = match (at, fold, is) {
        _ if !moves => None,
        (Some(full), Some(f), _) if f.comes => Some(Fold { full, ..f }),
        (Some(full), Some(f), _) => Some(Fold { full, comes: true, from: f.there(now), began: Some(now) }),
        (Some(full), None, None) if glide::is_on_its_way() => Some(Fold { full, comes: true, from: 0.0, began: None }),
        (None, Some(f), _) if !f.comes => Some(f),
        (None, Some(f), _) => Some(Fold { comes: false, from: f.there(now), began: Some(now), ..f }),
        (None, None, Some(full)) => Some(Fold { full, comes: false, from: 1.0, began: None }),
        _ => None,
    };
    FOLD.with(|f| f.set(next));
    match next {
        None => put(Which::Strip, at),
        Some(f) if fold.is_none() => {
            let came = put(Which::Strip, Some(f.at(now)));
            refresh();
            came || !f.comes
        }
        // Its frames move it.
        Some(_) => false,
    }
}

/// A frame of the strip's coming or going is on the screen.
fn fold_on() {
    let Some(mut fold) = FOLD.with(|f| f.get()) else { return };
    let now = Instant::now();
    fold.began.get_or_insert(now);
    if fold.gone(now) >= 1.0 {
        FOLD.with(|f| f.set(None));
        put(Which::Strip, fold.comes.then_some(fold.full));
        refresh();
        return write_test_state();
    }
    FOLD.with(|f| f.set(Some(fold)));
    let step = crate::centre::Step::of(native(Which::Strip).hwnd);
    put(Which::Strip, Some(fold.at(now)));
    // As in `glide::step`: the next frame is only told of one that is drawn.
    refresh();
    glide::draw_now(native(Which::Strip).hwnd);
    if step.again() {
        tell(StripEvent::Frame);
    }
}

/// Puts one of the windows at `r`, over the input window it belongs to. That stays where it is among the windows: brought up
/// along, it would cover a menu that is open over it, and it would place the strip and the list again: without an end where
/// another program's window comes between each time. One that stood there (`was`) is over it already.
fn stand(hwnd: HWND, r: RECT, was: bool) {
    let order = if was { SWP_NOZORDER } else { SWP_NOOWNERZORDER };
    // SAFETY: placing our own window, without activating it.
    unsafe {
        let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOACTIVATE | order);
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
            if which == Which::Strip {
                if let Some(handle) = STRIP.with(|s| s.borrow().clone()) {
                    handle.hidden();
                }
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
        stand(n.hwnd, r, was);
        if !was {
            let _ = ShowWindow(n.hwnd, SW_SHOWNA);
            // It may have been drawn long ago.
            if matches!(which, Which::Strip | Which::List) {
                refresh();
            }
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
                    gui::open_plugin(&id, "");
                }
            }
            StripEvent::ListToggled => {
                if !close_list() {
                    LIST_OPEN.with(|l| l.set(true));
                    settle();
                    refresh();
                }
            }
            StripEvent::Frame => fold_on(),
            StripEvent::Looked => look(),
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
    line("strip", rect(Which::Strip)) + &line("strip_list", rect(Which::List)) + &line("gauge_card", rect(Which::Card)) + &line("gauge_stack", rect(Which::Stack)) + &says
}

#[cfg(test)]
mod tests {
    use super::*;
    use ft_launcher_core::placement::Dpi;

    /// Every change of what the strip shows places it again, also while a menu is open over the input window.
    #[test]
    fn placing_a_window_of_the_input_window_leaves_a_menu_over_that() {
        use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, GetWindow, GW_HWNDPREV, WS_EX_TOPMOST, WS_POPUP};
        let make = |owner, shown| {
            // SAFETY: a class of Windows' own, and a window that is destroyed below, on this thread. Never active, and far off
            // every screen.
            unsafe {
                let ex = WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW;
                let made = CreateWindowExW(ex, w!("STATIC"), None, WS_POPUP, -30_000, 0, 10, 10, owner, None, None, None).unwrap();
                if shown {
                    let _ = SetWindowPos(made, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW);
                }
                made
            }
        };
        // SAFETY: plain queries; a window that is gone meanwhile ends the walk.
        let above = |w: &HWND| unsafe { GetWindow(*w, GW_HWNDPREV) }.ok().filter(|w| !w.is_invalid());
        let is_over = |upper: HWND, lower: HWND| std::iter::successors(above(&lower), above).take(1_000).any(|w| w == upper);
        let to = RECT { left: -30_000, top: 20, right: -29_980, bottom: 30 };
        for was in [true, false] {
            let input = make(None, true);
            let strip = make(Some(input), was);
            let menu = make(None, true);
            assert!(is_over(menu, input));
            stand(strip, to, was);
            let mut r = RECT::default();
            // SAFETY: a plain query of our own window.
            unsafe { GetWindowRect(strip, &mut r) }.unwrap();
            assert_eq!(r, to);
            assert!(is_over(menu, input), "it stood there: {was}");
            assert!(is_over(strip, input), "it stood there: {was}");
            for w in [menu, strip, input] {
                // SAFETY: made above.
                unsafe { DestroyWindow(w) }.unwrap();
            }
        }
    }

    #[test]
    fn a_dragged_row_follows_the_height_but_remembers_its_own_top() {
        use ft_launcher_core::placement::{dragged, MonitorInfo, RectPx};
        let bounds = RectPx { left: 0, top: 0, right: 1920, bottom: 1080 };
        let m = MonitorInfo { primary: true, bounds, work: bounds, dpi: Dpi(96) };
        let monitors = [m];
        let work = RECT { left: 0, top: 0, right: 1920, bottom: 1080 };
        let mut p = dragged(Default::default(), PointPx { x: 200, y: 60 }, 0, &monitors);
        let mut placed = Some(72);
        for (next, expected) in [(96, 104), (72, 80)] {
            assert!(needs_room(&p, placed, Some(next)));
            // The next update can arrive while the previous height is still on screen.
            let was = below_strip(p, &monitors[0], Some(72), placed);
            assert_eq!(released_top(p, &monitors[0], Some(72), placed, was.y), 60);
            let at = below_strip(p, &monitors[0], Some(72), Some(next));
            assert_eq!(at.y, expected);
            let input = RECT { left: at.x, top: at.y, right: at.x + at.width, bottom: at.y + 80 };
            assert_eq!(places(input, work, p.dpi, next, None).unwrap().0.top, 0);
            placed = Some(next);
            let y = released_top(p, &monitors[0], Some(72), placed, at.y);
            p = dragged(Default::default(), PointPx { x: at.x + 10, y }, 0, &monitors);
            assert_eq!(p.y, 60);
            assert_eq!(released_top(p, &monitors[0], Some(72), placed, 215), 215);
            assert!(!needs_room(&p, placed, placed));
        }
        p.centred = true;
        assert!(!needs_room(&p, Some(72), Some(96)));
        let top = |h| below_strip(p, &monitors[0], Some(72), Some(h)).y;
        assert_eq!(top(72), top(96));
    }

    #[test]
    fn the_strip_stands_over_the_input_window_and_only_where_it_has_room() {
        let work = RECT { left: 0, top: 0, right: 2560, bottom: 1400 };
        let input = |top| RECT { left: 800, top, right: 1760, bottom: top + 132 };
        for dpi in [Dpi(96), Dpi(120), Dpi(144)] {
            for h in [40, 71, 96, 127, 128] {
                let top = dpi.px(h) + dpi.px(8);
                let (r, _) = places(input(top), work, dpi, h, None).unwrap();
                assert_eq!((r.top, r.bottom), (0, dpi.px(h)));
                assert!(places(input(top - 1), work, dpi, h, None).is_none());
            }
        }
        let (strip, list) = places(input(280), work, Dpi(144), 72, Some(200.0)).unwrap();
        assert_eq!((strip.left, strip.top, strip.right, strip.bottom), (800, 160, 1760, 268), "72 high, 8 over the window");
        let list = list.unwrap();
        assert_eq!((list.right, list.top, list.bottom - list.top), (1760 - 18, 160 + 72, 300));
        assert!(places(input(120), work, Dpi(144), 72, None).is_some_and(|(s, l)| s.top == 0 && l.is_none()));
        assert!(places(input(119), work, Dpi(144), 72, None).is_none());
        let (_, list) = places(input(1200), work, Dpi(144), 72, Some(340.0)).unwrap();
        assert_eq!(list.unwrap().bottom, 1400, "no further than the work area");
    }

    #[test]
    fn the_strip_goes_into_the_input_window_s_top_and_comes_out_of_it() {
        let (full, t) = (RECT { left: 800, top: 160, right: 1760, bottom: 268 }, Instant::now());
        let goes = Fold { full, comes: false, from: 1.0, began: Some(t) };
        assert_eq!((goes.at(t), goes.there(t + GOES)), (full, 0.0));
        let half = goes.at(t + GOES / 2);
        assert!(half.top > full.top && half.bottom == full.bottom, "{half:?}");
        let back = Fold { comes: true, from: goes.there(t + GOES / 2), began: Some(t + GOES / 2), ..goes };
        assert_eq!((back.at(t + GOES / 2), back.at(t + GOES + COMES)), (half, full));
    }

    #[test]
    fn what_a_gauge_says_hangs_under_it() {
        let work = RECT { left: 0, top: 0, right: 2560, bottom: 1400 };
        let input = |top| RECT { left: 800, top, right: 1760, bottom: top + 72 };
        let at = |top, x| {
            let r = card_place(input(top), work, Dpi(144), x, 100.0);
            assert_eq!((r.right - r.left, r.bottom - r.top), ((ui::CARD_WIDTH * 1.5) as i32, 150));
            (r.left, r.top)
        };
        assert_eq!(at(280, 400.0), (800 + 600 - 198, 280 + 75), "its middle under the gauge's, the row and a gap down");
        assert_eq!(at(280, 612.0), (1760 - 12 - 396, 355), "not past the window's end");
        assert_eq!(at(280, 20.0).0, 800);
        assert_eq!(at(1250, 400.0).1, 1250 - 3 - 150, "over the row where there is no room under it");
    }

    #[test]
    fn the_others_of_a_gauge_stand_over_it() {
        let (work, dpi) = (RECT { left: 0, top: 0, right: 2560, bottom: 1400 }, Dpi(144));
        let others = vec![GaugeOther { title: "a".into(), ..GaugeOther::default() }; 4];
        let at = |top| {
            let input = RECT { left: 800, top, right: 1760, bottom: top + 72 };
            stack_place(input, card_place(input, work, dpi, 608.0, 100.0), work, dpi, 608.0, &others)
        };
        let (seen, r) = at(500).unwrap();
        assert_eq!((seen, r.right, r.bottom), (4, 800 + (635.0_f32 * 1.5).round() as i32, 497), "its rings over the gauge's");
        assert_eq!(r.bottom - r.top, (ui::stack_height(4, 4) * 1.5).round() as i32);
        let (seen, r) = at(200).unwrap();
        assert!(seen < 4 && r.top >= 0, "as many as there is room for: {seen} {r:?}");
        assert_eq!(at(60), None);
        assert_eq!(at(1250).unwrap().1.bottom, 1250 - 3 - 150 - 3, "over the card that is over the row");
    }
}
