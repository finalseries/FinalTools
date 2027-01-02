//! The input window drawn by GPUI (`ft-ui`), as the app sees it.
//!
//! GPUI owns the thread's message loop, and it takes key presses for its windows in that loop only, before they
//! are dispatched. This program's own windows (the hidden one that receives hotkeys, the tray and the mailboxes,
//! and the Win32 windows not yet redrawn) need their own loop's steps before a dispatch. So two loops share the
//! thread: GPUI's runs while a GPUI window has the keyboard focus, and this program's own loop runs inside one
//! message of it at every other time ([`WM_OWN_LOOP`]). No hook is installed and no second thread runs.
//!
//! GPUI's state is never touched from inside one of its own callbacks: what the window tells the app is queued and
//! handled in a message of the app's own window ([`WM_UI`]), and what the app tells the window is left for its next
//! frame.

use ft_common::tr;
use std::collections::VecDeque;
use std::rc::Rc;

use ft_ui::input_window::{self as ui, InputEvent, InputHandle, InputHost};
use ft_ui::picture::Picture;
use ft_ui::plugin_panel::PanelEvent;
use ft_ui::scenery::Decor;
use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetFocus, ReleaseCapture};

use super::plugins::answers::Enter;
use super::*;

/// The input window told the app something: the events wait in this thread's queue.
pub(super) const WM_UI: u32 = WM_APP + 27;
/// Run this program's own message loop until a GPUI window has the keyboard focus.
pub(super) const WM_OWN_LOOP: u32 = WM_APP + 28;
/// The class GPUI registers for its windows (`gpui_platform_windows` 0.3.0, `window.rs`).
const GPUI_CLASS: &str = "Zed::Window";

/// A summon kept for later: the message, and when and where it was made.
#[derive(Clone, Copy)]
struct Held {
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    time: u32,
    at: POINT,
}

thread_local! {
    static INPUT: RefCell<Option<InputHandle>> = const { RefCell::new(None) };
    /// What the window told, with the time of the message it was told in.
    static EVENTS: RefCell<VecDeque<(InputEvent, u32)>> = const { RefCell::new(VecDeque::new()) };
    /// The scene drawn last: drawn again when a frame is asked for while the app state is in use.
    static LAST_SCENE: RefCell<ui::Scene> = RefCell::new(ui::Scene::default());
    /// The palette for the window, kept until the window exists.
    static PALETTE: Cell<Option<ft_prefs_core::palette::Palette>> = const { Cell::new(None) };
    /// The same for the pictures of the windows.
    static DECOR: RefCell<Option<Decor>> = const { RefCell::new(None) };
    /// GPUI's own procedure of the input window, which ours stands in front of.
    static GPUI_PROC: Cell<WNDPROC> = const { Cell::new(None) };
    /// The own loop runs; one was asked for and its message is still queued.
    static OWN_LOOP: Cell<bool> = const { Cell::new(false) };
    static OWN_LOOP_ASKED: Cell<bool> = const { Cell::new(false) };
    /// Where the window being moved by its row was when that began: this one or the history's, one at a time.
    static GRABBED_AT: Cell<Option<(i32, i32)>> = const { Cell::new(None) };
    /// While the app itself places the window: the rectangle it asked for, which a DPI change then takes instead of
    /// the system's suggestion.
    static PLACING: Cell<Option<RECT>> = const { Cell::new(None) };
    static DRAGGING: Cell<bool> = const { Cell::new(false) };
    /// A summon being timed: its number, the time of its message (when the key was pressed, to the system's tick), and
    /// the moment its message was taken.
    static SUMMON: Cell<Option<(u64, u32, Instant)>> = const { Cell::new(None) };
    /// When the message being handled was taken, if it may summon.
    static TAKEN: Cell<Option<Instant>> = const { Cell::new(None) };
    static SUMMONS: Cell<u64> = const { Cell::new(0) };
    /// The result line the left button went down on, while it is down and no confirm step shows.
    static PRESSED: Cell<Option<At>> = const { Cell::new(None) };
    /// Summons that came before the window existed: the message, and when and where it was made.
    static HELD: RefCell<Vec<Held>> = const { RefCell::new(Vec::new()) };
    /// While a held summon is handled: its own time and pointer, in place of those of the message being handled.
    static REPLAYED: Cell<Option<(u32, POINT)>> = const { Cell::new(None) };
}

/// The person took hold of the window's row.
pub(super) fn grabbed(hwnd: HWND) {
    let mut r = RECT::default();
    // SAFETY: plain query into a local.
    let known = unsafe { GetWindowRect(hwnd, &mut r) }.is_ok();
    GRABBED_AT.with(|h| h.set(known.then_some((r.left, r.top))));
}

/// And let go of it: where the window is now, and whether that is another place. `None` when the system does not say
/// where it is, which is no drag.
pub(super) fn let_go(hwnd: HWND) -> Option<(RECT, bool)> {
    let from = GRABBED_AT.with(|h| h.take());
    let mut r = RECT::default();
    // SAFETY: plain query into a local.
    unsafe { GetWindowRect(hwnd, &mut r) }.ok()?;
    Some((r, from.is_some_and(|at| at != (r.left, r.top))))
}

/// The person dragged the result lines or the room below them far enough: the system moves the window from the
/// pointer where it is now, as it does from the row around the box, and the drop is remembered the same way.
fn move_window_from_pointer() {
    let hwnd = handles().input;
    let mut at = POINT::default();
    // SAFETY: plain query into a local.
    if unsafe { GetCursorPos(&mut at) }.is_err() {
        return;
    }
    let lp = LPARAM(((at.x as u16 as u32) | ((at.y as u16 as u32) << 16)) as isize);
    // SAFETY: moving our own window; the system takes hold of it and returns when the pointer is let go.
    unsafe {
        let _ = ReleaseCapture();
        SendMessageW(hwnd, WM_SYSCOMMAND, Some(WPARAM((SC_MOVE | 0x0002) as usize)), Some(lp));
    }
}

/// Puts an event in the queue, for the app's own message.
pub(super) fn tell(event: InputEvent) {
    // A frame's report is stamped now: no input made before this moment saw the frame. Anything else carries
    // the time of the input message being handled, which is when the key or button was made.
    // SAFETY: plain queries.
    let at = unsafe {
        match event {
            InputEvent::Presented(_) => GetTickCount(),
            _ => GetMessageTime() as u32,
        }
    };
    EVENTS.with(|q| q.borrow_mut().push_back((event, at)));
    // SAFETY: posting to our own window.
    if unsafe { PostMessageW(Some(handles().hwnd), WM_UI, WPARAM(0), LPARAM(0)) }.is_err() {
        log("input window: an event is queued; its message could not be posted");
    }
}

struct Host;

impl InputHost for Host {
    fn scene(&self, _width_px: i32, height_px: i32, _scale: f32) -> ui::Scene {
        let input = handles().input;
        // SAFETY: a plain query on our window.
        let dpi = unsafe { GetDpiForWindow(input) }.max(96);
        let timed = SUMMON.with(|s| s.get()).map(|(n, _, _)| n);
        let drawn = |a: &mut App| {
            let mut scene = input_scene(a, height_px, dpi);
            renew::draw(a, &mut scene);
            files::draw(a, &mut scene);
            // Last, as it gives way to what an update has in the bar.
            crashes::draw(a, &mut scene);
            scene
        };
        match with(drawn) {
            Some(mut scene) => {
                scene.shown.showing = timed;
                // Here for every scene, a plug-in's panel too: the person's own switch, 动画效果 in Windows' settings.
                scene.still = !crate::centre::animates();
                scene.travel = glide::travel();
                LAST_SCENE.with(|l| *l.borrow_mut() = scene.clone());
                scene
            }
            None => LAST_SCENE.with(|l| l.borrow().clone()),
        }
    }

    fn event(&self, event: InputEvent) {
        if matches!(event, InputEvent::Frame) && crate::centre::Step::takes(handles().input) {
            return;
        }
        tell(event);
    }

    fn window_stands(&self) -> bool {
        hosted::stands()
    }

    fn clipboard_offers_files(&self) -> bool {
        tap::offers_files()
    }

    fn clipboard_state(&self) -> (u32, bool) {
        let number = tap::clipboard_number();
        (number, tap::is_marked())
    }

    fn logo(&self, side_px: u32) -> Option<Picture> {
        // The pre-rendered size at or above the box, so the picture is never stretched up.
        let (pixels, side) = crate::logo::for_side(side_px);
        Picture::from_premultiplied_bgra(side, side, pixels)
    }
}

/// Runs GPUI and, inside it, this program's own loop, until the program ends. `false` when GPUI could not start.
pub(super) fn run() -> bool {
    ft_ui::run(|cx| {
        ui::open(cx, Rc::new(Host), |opened| match opened {
            Ok(handle) => ready(handle),
            Err(e) => {
                log(&format!("input window: not made ({e:#}); the program ends"));
                // SAFETY: ends this thread's message loop.
                unsafe { PostQuitMessage(0) };
            }
        });
        // The management centre, hidden until it is asked for.
        settings::make(cx, ask_own_loop);
        // The notes' window, too.
        notes::make(cx);
        hgui::open(cx);
        strip::begin(cx);
        // Until the window exists, the messages already waiting are handled by the own loop, as before.
        ask_own_loop();
    })
}

/// The window exists, hidden: the app's procedure goes in front of GPUI's, and the window gets the palette.
fn ready(handle: InputHandle) {
    let hwnd = HWND(handle.hwnd() as *mut _);
    // SAFETY: our own window on this thread; the procedure it had is kept and called for everything not taken here.
    unsafe {
        let ours: unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT = input_proc;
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
    H.with(|c| c.set(Handles { input: hwnd, ..c.get() }));
    if let Some(p) = PALETTE.with(|p| p.take()) {
        handle.set_palette(p);
    }
    if let Some(d) = DECOR.with(|d| d.take()) {
        handle.set_decor(d);
    }
    INPUT.with(|i| *i.borrow_mut() = Some(handle));
    log("input window: made");
    if HELD.with(|h| !h.borrow().is_empty()) {
        // SAFETY: posting to our own window. The held summon is handled from that message, not from inside GPUI.
        if unsafe { PostMessageW(Some(handles().hwnd), WM_UI, WPARAM(0), LPARAM(0)) }.is_err() {
            log("input window: a summon is held; its message could not be posted");
        }
    }
}

/// A summon (the hotkey's message or a second start's) that came before the window existed: kept with the time
/// and the pointer of its own message, and handled once the window is there (WIN-09 and 03's REQ-325 go by them).
pub(super) fn hold_summon(msg: u32, wp: WPARAM, lp: LPARAM) {
    // SAFETY: plain queries about the message this thread is handling.
    let time = unsafe { GetMessageTime() } as u32;
    let at = Monitors::pointer_of_message();
    HELD.with(|h| h.borrow_mut().push(Held { msg, wp, lp, time, at }));
    log("input window: a summon came before the window was made; it waits");
}

/// The held summons: the first is handled as the message it was, the rest are dropped (a second press would only
/// hide what the first showed). They stay held until the history window exists too: a summon may be for it.
fn replay_held() {
    if !(is_ready() && hgui::is_ready()) {
        return;
    }
    let held = HELD.with(|h| std::mem::take(&mut *h.borrow_mut()));
    let Some(&Held { msg, wp, lp, time, at }) = held.first() else { return };
    if held.len() > 1 {
        log(&format!("input window: {} more held summons dropped", held.len() - 1));
    }
    REPLAYED.with(|r| r.set(Some((time, at))));
    // The launcher's own handler, by its path: `on_message` alone is this module's, the input window's.
    let _ = guarded("held summon", || super::on_message(handles().hwnd, msg, wp, lp));
    REPLAYED.with(|r| r.set(None));
}

/// When the summon being handled was made: its message's time, on the message clock.
pub(super) fn message_time() -> u32 {
    // SAFETY: a plain query about the message this thread is handling.
    REPLAYED.with(|r| r.get()).map_or_else(|| unsafe { GetMessageTime() } as u32, |(time, _)| time)
}

/// Where the pointer was when the summon being handled was made (WIN-09).
pub(super) fn message_pointer() -> POINT {
    REPLAYED.with(|r| r.get()).map_or_else(Monitors::pointer_of_message, |(_, at)| at)
}

fn input() -> Option<InputHandle> {
    INPUT.with(|i| i.borrow().clone())
}

/// A message that may summon was taken now: the summon's time is counted from here.
pub(super) fn message_taken() {
    TAKEN.with(|t| t.set(Some(Instant::now())));
}

/// The window exists and can be shown.
pub(super) fn is_ready() -> bool {
    !handles().input.is_invalid()
}

/// The text of the input box as committed (an input method's uncommitted text is not part of it).
pub(super) fn set_text(text: &str) {
    if let Some(i) = input() {
        if i.text() != text {
            i.set_text(text);
        }
    }
}

/// What the input box shows.
pub(super) fn box_text() -> String {
    input().map(|i| i.text()).unwrap_or_default()
}

/// The text of the input box at a showing: the caret goes to its end and nothing stays selected, also when the
/// text is the one the box already has (a kept input, REQ-06).
pub(super) fn set_text_at_show(text: &str) {
    if let Some(i) = input() {
        i.set_text(text);
    }
}

/// The session's picture changed: the next frame asks for it.
pub(super) fn refresh() {
    preview::settle();
    draw();
    strip::settle();
    hosted::settle();
}

fn draw() {
    if let Some(i) = input() {
        i.refresh();
    }
}

pub(super) fn set_palette(palette: ft_prefs_core::palette::Palette) {
    match input() {
        Some(i) => i.set_palette(palette),
        None => PALETTE.with(|p| p.set(Some(palette))),
    }
}

/// The pictures of every window GPUI draws ([`super::decor`]).
pub(super) fn set_decor(decor: Decor) {
    match input() {
        Some(i) => i.set_decor(decor),
        None => DECOR.with(|d| *d.borrow_mut() = Some(decor)),
    }
}

/// Moves and sizes the window, on top, without activating it. A DPI change this causes keeps the rectangle asked
/// for (WIN-03 is about a drag, where the system's suggestion is taken).
pub(super) fn place_at(x: i32, y: i32, width: i32, height: i32) {
    glide::let_go();
    glide::stop();
    let input = handles().input;
    PLACING.with(|p| p.set(Some(RECT { left: x, top: y, right: x + width, bottom: y + height })));
    // Under a menu or a dialog of ours that is open: a strip that comes meanwhile moves the window, and it would cover that.
    let order = if modal_open() { SWP_NOZORDER } else { SET_WINDOW_POS_FLAGS(0) };
    // SAFETY: moving our own window; no borrow is held.
    unsafe {
        let _ = SetWindowPos(input, Some(HWND_TOPMOST), x, y, width, height, SWP_NOACTIVATE | order);
    }
    PLACING.with(|p| p.set(None));
}

/// The person has hold of the window.
pub(super) fn dragged() -> bool {
    DRAGGING.with(Cell::get)
}

pub(super) fn moving() -> bool {
    DRAGGING.with(Cell::get) || PLACING.with(|p| p.get().is_some()) || glide::is_on_its_way()
}

/// The window takes the rectangle `to` where it is among the windows, shown or hidden as it is.
pub(super) fn put(to: RECT) {
    PLACING.with(|p| p.set(Some(to)));
    // SAFETY: moving and sizing our own window; no borrow is held.
    unsafe {
        let _ = SetWindowPos(handles().input, None, to.left, to.top, to.right - to.left, to.bottom - to.top, SWP_NOZORDER | SWP_NOACTIVATE);
    }
    PLACING.with(|p| p.set(None));
}

thread_local! {
    static QUIET: Cell<bool> = const { Cell::new(false) };
}

/// Does `summon` so that the window it shows leaves the foreground and the keyboard where they are: it comes up by itself,
/// and the person may be typing elsewhere.
pub(super) fn quietly(summon: impl FnOnce()) {
    QUIET.with(|q| q.set(true));
    summon();
    QUIET.with(|q| q.set(false));
}

pub(super) fn is_quiet() -> bool {
    QUIET.with(Cell::get)
}

/// Shows the window and gives it the foreground and the keyboard: the summon's own step (REQ-01), unless it comes up
/// [`quietly`]. The time from the summon's message to the first frame on screen is logged.
pub(super) fn show() {
    let h = handles();
    let n = SUMMONS.with(|c| {
        c.set(c.get() + 1);
        c.get()
    });
    let taken = TAKEN.with(|t| t.take()).unwrap_or_else(Instant::now);
    SUMMON.with(|s| s.set(Some((n, message_time(), taken))));
    if !is_quiet() {
        renew::called();
        crashes::called();
    }
    if let Some(i) = input() {
        i.comes_up();
    }
    health::windows(true);
    if !is_quiet() {
        health::called();
    }
    // SAFETY: showing and activating our own window; no borrow is held.
    unsafe {
        let _ = ShowWindow(h.input, if is_quiet() { SW_SHOWNOACTIVATE } else { SW_SHOW });
        let front = !is_quiet() && SetForegroundWindow(h.input).as_bool();
        // The history's window, when this is the other half of a switch (REQ-255).
        if IsWindowVisible(h.history).as_bool() {
            let _ = ShowWindow(h.history, SW_HIDE);
        }
        // The first frame is drawn now, not at the next refresh of the screen.
        let _ = UpdateWindow(h.input);
        trace(|| {
            format!(
                "show: visible {}, foreground taken {front}, foreground now {}, focus set {}",
                IsWindowVisible(h.input).as_bool(),
                describe(GetForegroundWindow()),
                GetFocus() == h.input
            )
        });
    }
    // After the first frame: what the plug-ins show there comes a moment later if it was old.
    with(|a| a.plugins.shown());
    strip::settle();
    hosted::settle();
}

/// Whether a GPUI window has the keyboard focus on this thread: then GPUI's loop must take the messages.
fn holds_focus() -> bool {
    let mut class = [0u16; 32];
    // SAFETY: plain queries; the buffer outlives the call.
    let n = unsafe {
        let focus = GetFocus();
        if focus.is_invalid() {
            return false;
        }
        GetClassNameW(focus, &mut class)
    };
    String::from_utf16_lossy(&class[..n.max(0) as usize]) == GPUI_CLASS
}

/// Asks for the own loop, once, unless it runs.
pub(super) fn ask_own_loop() {
    if OWN_LOOP.with(|c| c.get()) || OWN_LOOP_ASKED.with(|c| c.get()) {
        return;
    }
    // The launcher's window is not known yet while it is being made, and its first messages come then. A post to
    // no window goes to the thread, where nobody takes it: the ask would stand for good and no later one be posted.
    let hwnd = handles().hwnd;
    if hwnd.is_invalid() {
        return;
    }
    // SAFETY: posting to our own window.
    if unsafe { PostMessageW(Some(hwnd), WM_OWN_LOOP, WPARAM(0), LPARAM(0)) }.is_ok() {
        OWN_LOOP_ASKED.with(|c| c.set(true));
    }
}

/// A menu, a prompt or a dialog of the launcher's is up, or the system runs a menu or a move loop on this thread:
/// that loop takes the messages now, with its own steps before a dispatch (a prompt's Enter and Esc, a dialog's
/// keys). The own loop must not start inside it: it would take those messages away from it.
fn in_nested_loop() -> bool {
    nested_loop_running(handles().hwnd)
}

/// After a message of one of our own windows, handled while GPUI's loop runs: the own loop is due unless a GPUI
/// window has the focus. Also called when a menu, prompt or dialog of the launcher's has ended.
pub(super) fn settle_loop() {
    if !OWN_LOOP.with(|c| c.get()) && !in_nested_loop() && !holds_focus() {
        ask_own_loop();
    }
}

/// [`WM_OWN_LOOP`]: the own loop, inside this one message of GPUI's loop. It returns when a GPUI window has the
/// focus; when it took the quit message, the quit is posted again for GPUI's loop. Dispatched by another loop (a
/// prompt's, a dialog's, a menu's), it does nothing: [`settle_loop`] asks again when that one has ended.
pub(super) fn enter_own_loop() {
    OWN_LOOP_ASKED.with(|c| c.set(false));
    if in_nested_loop() {
        return;
    }
    if OWN_LOOP.with(|c| c.replace(true)) {
        return;
    }
    struct Left;
    impl Drop for Left {
        fn drop(&mut self) {
            OWN_LOOP.with(|c| c.set(false));
        }
    }
    let _left = Left;
    if !own_loop() {
        // SAFETY: ends this thread's message loop.
        unsafe { PostQuitMessage(0) };
    }
}

/// This program's own message loop, as it was before GPUI: `false` once the quit message was taken.
fn own_loop() -> bool {
    let mut msg = MSG::default();
    loop {
        // The keyboard hook is in while a hotkey field records, so that Win alone does not open Start over it.
        let _ = guarded("recording", || super::key_hook_recording(settings::swallowing()));
        // While a hotkey field of the management centre records, its keys are taken here, before GPUI sees them.
        if holds_focus() && !settings::swallowing() {
            return true;
        }
        // SAFETY: the standard message loop of this thread.
        unsafe {
            if GetMessageW(&mut msg, None, 0, 0).0 <= 0 {
                return false;
            }
        }
        // A key message for the hotkey field in hand, for a hand edit the mailboxes bring (V2).
        let _ = guarded("settings keys", || settings::key_retrieved(&msg));
        // Outcomes and settings whose announcement could not be posted arrive with the next message.
        guarded("mailboxes", drain_mailboxes);
        // 03's window info takes its own keys first; anything not for it goes on as before.
        if guarded("window info keys", || info::pre_translate(&msg)).unwrap_or(false) {
            continue;
        }
        if guarded("settings keys", || settings::pre_translate(&msg)).unwrap_or(false) {
            continue;
        }
        // SAFETY: as above.
        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

/// The choice a line of the confirm step is (03's REQ-311): the line itself as it was drawn, nothing else.
fn spot_of(line: Option<usize>) -> Spot {
    match line {
        Some(CANCEL_LINE) => Spot::Choice(Choice::Cancel),
        Some(PROCEED_LINE) => Spot::Choice(Choice::Proceed),
        _ => Spot::Elsewhere,
    }
}

/// A result line of the window and, on a line of pinned icons, the key of the icon.
type At = (usize, Option<String>);

/// Where a press and its release clicked: both on the same line, and the same icon of it. A press in the input box or
/// elsewhere on the lines that is let go over a line clicks nothing.
fn clicked(pressed: Option<At>, released: Option<At>) -> Option<At> {
    pressed.filter(|p| released.as_ref() == Some(p))
}

/// The pick drawn there: the session's lines come after the plug-in rows, but for a sum's ([`plugins::Rows::own_at`]). Beside the icons of a pinned line is none.
fn pick_on((line, pin): At) -> Option<usize> {
    with(|a| {
        let v = a.session.view();
        if let Some(key) = pin {
            // The icon or entry that was drawn there, wherever it stands by now.
            let key = EntryKey::new(key);
            return v.pinned_pick(&key).or_else(|| v.recent_pick(&key));
        }
        let line = plugin_rows(a).own_at(line, v.top).filter(|_| line < shown_lines(a))?;
        match v.lines.get(line)? {
            Line::Pins { .. } | Line::Recents { .. } => None,
            _ => v.pick_at_line(line),
        }
    })
    .flatten()
}

/// The wheel over the results. What a button still held was pressed on has moved away: letting it go clicks nothing.
/// A list of all the plug-ins goes first on the way down and last on the way up. Other plug-in rows stay where they are; a selected one keeps the selection until the session's own had to move to stay
/// in sight, which is then the one that shows (08-plugins: one line is selected in all).
fn scrolled(lines: i32) {
    if with(|a| a.session.confirm().is_some() || a.plugins.is_open()).unwrap_or(true) {
        return;
    }
    answers_pressed();
    let turned = with(|a| {
        let (rows, own) = (plugin_rows(a), a.session.view().top);
        a.plugins.scroll(rows, lines, own)
    });
    if turned == Some(true) {
        PRESSED.with(|p| p.set(None));
        gui::refresh();
        write_test_state();
        return;
    }
    let at = || with(|a| (a.session.view().top, a.session.view().selected)).unwrap_or_default();
    let was = at();
    dispatch(Event::Scrolled(lines));
    let now = at();
    if now == was {
        return;
    }
    PRESSED.with(|p| p.set(None));
    if now.1 != was.1 {
        with(|a| a.plugins.set_selected(None));
    }
    gui::refresh();
    write_test_state();
}

/// The plug-in row drawn on the `line`-th result line, if that line is one.
fn plugin_row_on(line: usize) -> Option<usize> {
    with(|a| {
        plugin_rows(a).row_at(line, a.session.view().top)
    })
    .flatten()
}

/// What Alt+F4, or a close asked of the window, does (D10: it acts as Esc).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CloseAs {
    /// A repeat held down while a confirm step shows: no fresh close (K-410), counted.
    Repeat,
    /// A repeat held down while a panel is open: nothing, as for a held Esc.
    Nothing,
    /// The panel closes, as Esc closes it (the plug-in is told); the window stays.
    Panel,
    /// Esc for the session.
    Escape,
}

/// A confirm step comes first (it takes every key, a panel open under it or not); then an open panel,
/// which Esc closes before anything of the session's.
fn close_as(held: bool, confirm: bool, panel_open: bool) -> CloseAs {
    match (confirm, panel_open, held) {
        (true, _, true) => CloseAs::Repeat,
        (true, _, false) => CloseAs::Escape,
        (false, true, true) => CloseAs::Nothing,
        (false, true, false) => CloseAs::Panel,
        (false, false, _) => CloseAs::Escape,
    }
}

/// Alt+F4 or a close asked of the input window (`SC_CLOSE`, `WM_CLOSE`): Esc's effect, the panel's first.
fn close_asked(held: bool, how: &str) {
    let (confirm, open) = with(|a| (a.session.confirm().is_some(), a.plugins.is_open())).unwrap_or((false, false));
    match close_as(held, confirm, open) {
        CloseAs::Repeat => {
            #[cfg(feature = "desktop-tests")]
            REPEATS_SWALLOWED.with(|c| c.set(c.get() + 1));
        }
        CloseAs::Nothing => {}
        CloseAs::Panel => {
            log(&format!("input window: {how}, taken as Esc; the plug-in's panel closes"));
            escape_panel();
            write_test_state();
        }
        CloseAs::Escape => {
            log(&format!("input window: {how}, taken as Esc"));
            dispatch(Event::Key { key: Key::Escape, composing: false });
        }
    }
}

/// [`WM_UI`] also announces the plug-ins' thread's results: each read is answered to the plug-in and each decoded
/// picture drawn; and [`super::plugins_changed`], which starts reading the plug-ins again. When the new list comes,
/// the rows for the text in the box are made again (their selection too) and take their lines from the session's.
fn plugin_results() {
    if super::take_plugins_changed() {
        with(|a| a.plugins.rescan());
    }
    if let Some(out) = with(|a| {
        let wide = panel_wide(a);
        a.plugins.set_wide(wide);
        a.plugins.poll()
    })
    .flatten() {
        plugin_outcome(out);
    }
    health::take_news();
    for key in with(|a| a.plugins.take_opened()).unwrap_or_default() {
        dispatch(Event::PluginOpened(key));
    }
    for asked in with(|a| a.plugins.take_asks()).unwrap_or_default() {
        plugins::stay(&asked);
    }
    for text in with(|a| a.plugins.take_said()).unwrap_or_default() {
        super::show_notice(&text);
    }
}

/// What the plug-ins are asked about the window's text, and say to it, as it stands now ([`plugins::answers`]): after what was told
/// here, and when [`ANSWERS_TIMER`] says so. A dispatch does it for itself.
pub(super) fn answers_settle() {
    if with(settle_answers) == Some(true) {
        answers_changed();
    }
    arm_answers();
}

/// Their rows are others, or say something else: the session's lines make room for them, and the window has their height.
pub(super) fn answers_changed() {
    let moved = with(|a| {
        reserve_lines(a);
        a.plugins.answers_unshown().is_some()
    });
    if moved == Some(true) {
        // What a button still held was pressed on stands elsewhere now.
        PRESSED.with(|p| p.set(None));
    }
    plugin_resize();
    write_test_state();
}

/// The person pressed something that is no text ([`plugins::Plugins::answers_pressed`]).
fn answers_pressed() {
    if with(|a| a.plugins.answers_pressed()) == Some(true) {
        answers_changed();
    }
}

/// The open plug-in's text for the window before goes onto the clipboard; [`given`] goes on from there.
fn give_back() {
    let taken = with(|a| Some((a.plugins.take_paste()?, a.gives.clone(), a.system.clone(), a.engine_slot.clone(), a.showings)));
    let Some((text, gives, system, engine, showing)) = taken.flatten() else { return };
    let hwnd = handles().hwnd.0 as isize;
    gives.start(text, showing, (hwnd, WM_GIVE), give::copying(system, engine, showing, seen_reporter(hwnd)));
}

/// 结束 on the 我的扩展 page ([`plugins::Plugins::end_plugin`]).
#[cfg_attr(test, allow(dead_code))]
pub(super) fn end_plugin(id: &str) {
    if let Some(out) = with(|a| a.plugins.end_plugin(id)) {
        plugin_outcome(out);
    }
}

/// What a change of the plug-ins did to the panel, drawn: the panel left when it closed, otherwise the rows for the
/// text in the box made again (their selection too) when they changed.
fn plugin_outcome(out: plugins::Outcome) {
    // Those that can be pinned first: a plug-in that is gone takes its open panel with it, and its pin too.
    if out.rows_changed {
        with(put_pins);
    }
    if out.closed {
        leave_panel();
    } else {
        if out.rows_changed {
            with(|a| {
                if !a.plugins.is_open() {
                    let text = a.session.text().to_string();
                    a.plugins.text_changed(&text);
                }
                reserve_lines(a);
            });
        }
        if out.answers {
            answers_changed();
        } else {
            plugin_resize();
        }
    }
    if out.paste {
        give_back();
    }
    if out.own_changed {
        settings::plugins_changed();
    }
    if out.connect {
        connect_app();
    }
    if let Some(window) = out.front {
        come_forward(window);
    }
    write_test_state();
}

/// The plug-in's window in the panel was pressed while another program was in front, and the keyboard with it.
fn come_forward(window: hosted::Window) {
    if !hosted::is_seen(window) {
        return;
    }
    let input = handles().input;
    // SAFETY: activating our own window, unless it was hidden meanwhile; no borrow is held. The plug-in let it; refused, it
    // stays where it is.
    unsafe {
        if IsWindowVisible(input).as_bool() {
            let _ = SetForegroundWindow(input);
        }
    }
}

/// The open plug-in asked for the person to be shown where its service is connected: 应用 opens on it, in the panel's place.
fn connect_app() {
    let Some(id) = with(|a| a.plugins.open_app()).flatten() else { return };
    if nested_loop_running(handles().hwnd) || crate::dialogs::system_dialog_open() {
        log("input window: a plug-in asked for 应用 while a dialog is open; nothing opened");
        return;
    }
    open_settings_at(|h| settings::Entry::Notice { launcher: h }, Some(settings::PageId::Apps));
    settings::show_app(&id);
}

/// #60's store is about to change plug-in `id` on disk: before it does, its open panel closes with the plug-in
/// stopped, and its rows go until the plug-ins are read again ([`plugins::Plugins::withdraw`]). Whether no process of it
/// is left. On the window's thread, from the store's step (the unit tests stand in for it).
#[cfg_attr(test, allow(dead_code))]
pub(super) fn withdraw_plugin(id: &str) -> bool {
    let Some((out, gone)) = with(|a| a.plugins.withdraw(id)) else { return true };
    plugin_outcome(out);
    gone
}

/// Opens the plug-in of row `row` for the typed text: the box then holds what followed the keyword, for the plug-in. One
/// without a panel has the foreground for a window of its own instead, as an entry that is started has.
fn open_plugin_row(row: usize) {
    open_typed(|p, text, pasted| p.open_pasted(row, text, pasted));
}

/// Opens a plug-in with the typed text as `open` does, which returns what the plug-in was given. The session has the text in
/// one line, as the box shows it, and the rows go by that; a plug-in may take what was pasted with the breaks it had, which
/// `open` gets after it.
fn open_typed(open: impl FnOnce(&mut plugins::Plugins, &str, &str) -> Option<String>) {
    glide::hold();
    let text = with(|a| a.session.text().to_string()).unwrap_or_default();
    let pasted = input().map_or(text.clone(), |i| i.as_pasted(&text));
    let rest = with(|a| open(&mut a.plugins, &text, &pasted)).flatten();
    plugin_opened(rest);
}

/// 打开 in the management centre, which has given its place to the input window.
#[cfg_attr(test, allow(dead_code))]
pub(super) fn open_plugin(id: &str, input: &str) {
    glide::hold();
    let rest = with(|a| a.plugins.open_named(id, input)).unwrap_or(false).then(|| input.to_string());
    plugin_opened(rest);
}

/// The box then holds `rest`, unless none was opened.
fn plugin_opened(rest: Option<String>) {
    call_off_gives();
    if !with(|a| a.plugins.is_open()).unwrap_or(false) {
        glide::let_go();
    }
    if let Some(rest) = rest {
        if !with(|a| a.plugins.is_open()).unwrap_or(true) {
            return dispatch(Event::ToolOpened { hand_back: false });
        }
        if let Some(i) = input() {
            i.set_text(&rest);
        }
    }
    // What came along with the summon is in the box now, and no more beside it. The session has no text then, and Backspace on its
    // empty box is how that goes.
    if with(|a| a.plugins.opened_from_attached()).unwrap_or(false) {
        dispatch(Event::Key { key: Key::Backspace, composing: false });
    }
    plugin_resize();
    answers_settle();
    write_test_state();
}

/// The person went on from the panel, or from where it was: a text it gave for the window before is not pasted any more.
fn call_off_gives() {
    with(|a| a.gives.call_off());
}

/// The person closes the panel.
fn close_panel() {
    call_off_gives();
    leave_panel();
}

/// The panel closes: the plug-in is told, the box is emptied, and the session searches for nothing again. Under a
/// confirm step (the plug-in closed itself, or the store took it away) the box and the keys are the step's: it stands,
/// and the session's query is what shows after it.
pub(super) fn leave_panel() {
    glide::let_go();
    let step = with(|a| {
        a.plugins.close();
        a.covered_input = None;
        a.session.confirm().is_some()
    });
    if step == Some(true) {
        gui::refresh();
        return;
    }
    glide::because(glide::Why::Closes);
    set_text("");
    dispatch(Event::TextChanged(String::new()));
    plugin_resize();
    glide::settled();
    // The window waited through a deactivation for the panel only ([`away`]): closed while another program's window has the
    // activation, it hides now as that deactivation would have hidden it.
    // SAFETY: plain queries.
    let (fg, active) = unsafe { (GetForegroundWindow(), GetActiveWindow()) };
    let ours = counts_as_ours(fg) || active == handles().input;
    let visible = with(|a| a.session.visible() && a.surface.shown() == Some(Mode::Launcher)).unwrap_or(false);
    if hides_after_panel(visible, ours) && !modal_open() {
        dispatch(Event::Deactivated);
    }
}

/// A step of the open plug-in's: its outcome drawn, or the panel left when it closed.
fn plugin_step(step: impl FnOnce(&mut App) -> plugins::Outcome) {
    let out = with(step).unwrap_or_default();
    if out.closed {
        leave_panel();
    } else {
        plugin_resize();
    }
    if out.paste {
        give_back();
    }
    if out.connect {
        connect_app();
    }
    if let Some(window) = out.front {
        come_forward(window);
    }
    write_test_state();
}

/// Esc on the open panel: it closes. One of a text that came along with the summon takes the window with it, back to where the
/// person was, as there is nothing under it that they asked for.
fn escape_panel() {
    let whole = with(|a| a.plugins.opened_from_attached()).unwrap_or(false);
    close_panel();
    if whole {
        dispatch(Event::Key { key: Key::Escape, composing: false });
    }
}

/// A key the plug-ins take before the session (08-plugins): while a panel is open, Esc (unless an action has it) and Backspace close it and
/// Enter is told to the plug-in and the arrows do nothing of the session's; while plug-in rows show, the arrows walk them with the picks as
/// one column and Enter on a selected row opens it. `true` when the session is not to see the key.
fn plugin_key(key: ui::Key, held: bool, composing: bool, at: u32) -> bool {
    if matches!(key, ui::Key::Up | ui::Key::Down | ui::Key::Left | ui::Key::Right) {
        // From what was selected when it was made.
        with(|a| a.plugins.answers_go_back(at, plugin_selected(a)));
        answers_pressed();
    }
    let Some((open, rows, selected, picks, session_selected, confirm)) = with(|a| {
        let v = a.session.view();
        (a.plugins.is_open(), plugin_rows(a), plugin_selected(a), v.pick_count(), v.selected, a.session.confirm().is_some())
    }) else {
        return false;
    };
    // A confirm step takes every key, a panel open under it or not.
    if confirm {
        return false;
    }
    // Ctrl+Enter is Enter where it asks no plug-in: in a panel, on a blank box, or when none has a question mark as keyword.
    if key == ui::Key::Ask && with(|a| a.ask_offered().is_some()).unwrap_or(false) {
        if !held {
            open_typed(|p, _, pasted| p.ask(pasted));
        }
        return true;
    }
    if open {
        match key {
            ui::Key::Escape => {
                let does = with(|a| a.plugins.on_esc()).flatten();
                match does {
                    _ if held => {}
                    Some(event) => plugin_step(|a| a.plugins.panel_event(event)),
                    None => escape_panel(),
                }
            }
            ui::Key::Backspace => {
                if !held {
                    close_panel();
                }
            }
            ui::Key::Enter | ui::Key::Ask => {
                if !held && with(|a| a.plugins.entered()) == Some(true) {
                    plugin_resize();
                    write_test_state();
                }
            }
            ui::Key::Up | ui::Key::Down | ui::Key::Left | ui::Key::Right => {}
        }
        return true;
    }
    if matches!(key, ui::Key::Enter | ui::Key::Ask) {
        // For what was selected in the frame the person pressed it on, whatever plug-in's row came since.
        return match with(|a| a.plugins.answers_enter(at, selected)) {
            Some(Enter::Row(row)) => {
                if !held {
                    open_plugin_row(row);
                }
                true
            }
            Some(Enter::Nothing) => true,
            Some(Enter::Session) | None => false,
        };
    }
    if rows.reach == 0 {
        return false;
    }
    match key {
        ui::Key::Up | ui::Key::Down => {
            let arrow = if key == ui::Key::Up { plugins::Arrow::Up } else { plugins::Arrow::Down };
            let move_selection = if rows.under > 0 { plugins::move_selection_under } else { plugins::move_selection };
            match move_selection(arrow, selected, rows.reach, picks, session_selected) {
                plugins::Move::Session => return false,
                plugins::Move::Select(s) => {
                    with(|a| a.plugins.move_to(s, rows.shown));
                }
                plugins::Move::SessionThen(s) => {
                    let k = if key == ui::Key::Up { Key::Up } else { Key::Down };
                    dispatch(Event::KeyMade { key: k, composing, held, made: at });
                    with(|a| a.plugins.move_to(s, rows.shown));
                }
            }
            gui::refresh();
            write_test_state();
            true
        }
        ui::Key::Enter | ui::Key::Ask | ui::Key::Escape | ui::Key::Backspace | ui::Key::Left | ui::Key::Right => false,
    }
}

/// [`WM_UI`]: a summon held until the window existed, then what the window told since the last one, in order.
pub(super) fn drain() {
    replay_held();
    while let Some((event, at)) = EVENTS.with(|q| q.borrow_mut().pop_front()) {
        if guarded("input window event", || on_event(event, at)).is_none() {
            break;
        }
    }
    let _ = guarded("strip events", strip::drain);
    let _ = guarded("plug-in results", plugin_results);
    let _ = guarded("plug-ins' answers", answers_settle);
    if guarded("the file beside the lines", preview::settle).unwrap_or(false) {
        draw();
    }
    let _ = guarded("strip", strip::settle);
    let _ = guarded("a plug-in's window", hosted::settle);
}

fn on_event(event: InputEvent, at: u32) {
    // 08-plugins: while a panel is open the menus and the paste of files are not offered. What the person does while a
    // confirm step shows over the panel is the step's.
    let (open, panel_open) = with(|a| (a.plugins.is_open(), panel_shows(a))).unwrap_or((false, false));
    if panel_open && matches!(event, InputEvent::RowMenuKey | InputEvent::RightUp { .. }) || open && matches!(event, InputEvent::PasteKey { files: true, .. }) {
        return;
    }
    // The list of the strip over the window goes with whatever is done here, and an Esc is for it alone.
    let elsewhere = matches!(event, InputEvent::TextChanged(_) | InputEvent::Key { .. } | InputEvent::LeftDown { .. } | InputEvent::RightUp { .. });
    if elsewhere && strip::close_list() && matches!(event, InputEvent::Key { key: ui::Key::Escape, .. }) {
        return;
    }
    // What was there before a panel is a picture: a press on it is on nothing.
    let event = match event {
        InputEvent::LeftDown { double, .. } if panel_open => InputEvent::LeftDown { line: None, pin: None, double },
        InputEvent::LeftUp { .. } if panel_open => InputEvent::LeftUp { line: None, pin: None },
        other => other,
    };
    // 08-plugins: made before the lines stood where they do, for a plug-in's answer came since or they are still held back for one.
    let early = with(|a| a.plugins.answers_early(at)).unwrap_or(false);
    if matches!(event, InputEvent::RowMenuKey | InputEvent::MoreMenu | InputEvent::PinToggled | InputEvent::LeftDown { .. } | InputEvent::RightUp { .. }) {
        answers_pressed();
    }
    // What the window tells belongs to the launcher's session; the history has its own window.
    match event {
        // 08-plugins: the box is the open plug-in's; otherwise the text may bring up plug-in rows.
        InputEvent::TextChanged(text) => {
            call_off_gives();
            if panel_open {
                plugin_step(|a| a.plugins.input(&text));
            } else {
                with(|a| a.plugins.text_changed(&text));
                dispatch(Event::TextChanged(text));
            }
        }
        InputEvent::Key { key, composing, held } => {
            if !composing && plugin_key(key, held, composing, at) {
                return;
            }
            let event = match key {
                ui::Key::Up => Event::KeyMade { key: Key::Up, composing, held, made: at },
                ui::Key::Down => Event::KeyMade { key: Key::Down, composing, held, made: at },
                ui::Key::Left => Event::KeyMade { key: Key::Left, composing, held, made: at },
                ui::Key::Right => Event::KeyMade { key: Key::Right, composing, held, made: at },
                // A repeat of a key held down is never a fresh press; `at` is when the key was made (03's REQ-311).
                ui::Key::Enter | ui::Key::Ask => Event::KeyMade { key: Key::Enter, composing, held, made: at },
                ui::Key::Escape => Event::KeyMade { key: Key::Escape, composing, held, made: at },
                // 03's REQ-330: the window sends it only as a fresh press on an empty box with something attached.
                ui::Key::Backspace => Event::KeyMade { key: Key::Backspace, composing: false, held: false, made: at },
            };
            dispatch(event);
        }
        // D10 and K-410: Alt+F4 acts as Esc; held down while a confirm step shows, its repeats are no fresh close.
        // 08-plugins: with a panel open it closes the panel, as Esc does.
        InputEvent::CloseKey { held } => close_asked(held, "Alt+F4"),
        InputEvent::RowMenuKey | InputEvent::MoreMenu | InputEvent::PinToggled | InputEvent::RightUp { line: Some(_), .. } if early => {}
        InputEvent::RowMenuKey => row_menu(MenuAt::Row, at),
        InputEvent::MoreMenu => {
            if !panel_open {
                row_menu(MenuAt::Footer, at);
            }
        }
        InputEvent::FooterMenu => footer_menu(),
        InputEvent::RenewClicked(crashes::ASKS) => crashes::pressed(),
        InputEvent::RenewClicked(asks) => renew::pressed(asks),
        InputEvent::Answered(which) => files::answered(which),
        // As Enter would, on what is selected now.
        InputEvent::FooterEnter => {
            if !panel_open {
                on_event(InputEvent::Key { key: ui::Key::Enter, composing: false, held: false }, at);
            }
        }
        InputEvent::WindowMenuKey => dispatch(Event::WindowMenu),
        // 03's REQ-328: a paste key with files on the clipboard attaches them; any paste key ends a read still out.
        InputEvent::PasteKey { files: true, .. } => start_paste(),
        InputEvent::PasteKey { files: false, private } => {
            with(|a| {
                a.paste.end();
                if private {
                    a.plugins.answers_keep_out();
                }
            });
        }
        // Every left press reaches the session, which voids a confirm step on any press but a fresh one on a choice.
        InputEvent::LeftDown { line, pin, double } => {
            let confirm = with(|a| a.session.confirm().is_some()).unwrap_or(false);
            PRESSED.with(|p| p.set(if confirm || early { None } else { line.map(|l| (l, pin)) }));
            let spot = if confirm { spot_of(line) } else { Spot::Elsewhere };
            // SAFETY: plain query.
            let double_click_ms = unsafe { GetDoubleClickTime() };
            dispatch(Event::Pressed { spot, double, double_click_ms, made: at });
        }
        InputEvent::WindowDrag => {
            if !panel_open && with(|a| a.session.confirm().is_none()).unwrap_or(false) {
                PRESSED.with(|p| p.set(None));
                dispatch(Event::Released { spot: Spot::Elsewhere });
                move_window_from_pointer();
            }
        }
        InputEvent::LeftUp { line, pin } => {
            let clicked = clicked(PRESSED.with(|p| p.take()), line.map(|l| (l, pin)));
            if with(|a| a.session.confirm().is_some()).unwrap_or(false) {
                dispatch(Event::Released { spot: spot_of(line) });
            } else if let Some(row) = clicked.as_ref().and_then(|(line, _)| plugin_row_on(*line)) {
                // 08-plugins: a click on a plug-in row opens its panel.
                dispatch(Event::Released { spot: Spot::Elsewhere });
                open_plugin_row(row);
            } else {
                match clicked.and_then(pick_on) {
                    Some(r) => dispatch(Event::RowClicked(r)),
                    // The press this release ends opens nothing later.
                    None => dispatch(Event::Released { spot: Spot::Elsewhere }),
                }
            }
        }
        // A right-click on a row opens its item menu; anywhere else in the window, the window menu.
        InputEvent::RightUp { line, pin } => {
            with(|a| a.menu_at = MenuAt::Pointer);
            // 08-plugins: a plug-in's row has a menu of its own, and is the selected one then.
            let plugin = line.and_then(plugin_row_on).and_then(|row| {
                with(|a| {
                    let key = a.plugins.key_of_row(row, a.session.text())?;
                    a.plugins.set_selected(Some(row));
                    Some(key)
                })?
            });
            match (plugin, line.map(|l| (l, pin)).and_then(pick_on)) {
                (Some(key), _) => dispatch(Event::PluginMenu(key)),
                (None, Some(r)) => {
                    with(|a| a.plugins.set_selected(None));
                    dispatch(Event::RowMenuMade { n: Some(r), made: at });
                }
                (None, None) => dispatch(Event::WindowMenu),
            }
        }
        // 08-plugins: the session's pick under a selected plug-in row is not the one that shows.
        InputEvent::PinToggled => {
            let event = with(|a| match plugin_selected(a) {
                _ if open => None,
                Some(row) => a.plugins.key_of_row(row, a.session.text()).map(Event::PluginPinToggled),
                None => Some(Event::PinToggled),
            });
            if let Some(event) = event.flatten() {
                dispatch(event);
            }
        }
        InputEvent::PinShifted { back } => {
            if !open {
                dispatch(Event::PinShifted { back });
            }
        }
        InputEvent::PinDragged { key, to, stamp } => {
            if !open {
                dispatch(Event::PinDragged { key: EntryKey::new(key), to: EntryKey::new(to), stamp });
            }
        }
        InputEvent::PinPointed(key) => {
            if !open && with(|a| plugin_selected(a).is_none()).unwrap_or(false) {
                dispatch(Event::PinPointed(EntryKey::new(key)));
            }
        }
        InputEvent::Scrolled(lines) => scrolled(lines),
        InputEvent::LogoClicked => logo_clicked(),
        // 08-plugins: what a plug-in shows in the row leads to its panel.
        InputEvent::GaugeOver(on) => strip::over(on),
        InputEvent::GaugeClicked(id) => {
            if !open {
                open_plugin(&id, "");
            }
        }
        // As 贴图管理 from its row.
        InputEvent::StickersClicked => dispatch(Event::ExtensionAsked(EntryKey::new(shot::launcher::MANAGE))),
        // 08-plugins: the × beside the plug-in's name. A click told after the panel went closes nothing else.
        InputEvent::ChipClosed => {
            if panel_open {
                log("input window: the plug-in's × clicked; its panel closes");
                close_panel();
                write_test_state();
            }
        }
        InputEvent::Presented(shown) => presented(shown, at),
        InputEvent::Frame => glide::step(),
        InputEvent::Preview(act) => preview::done(act),
        // 08-plugins: what the person did in the panel goes to the plug-in.
        InputEvent::Panel(e) => {
            if panel_takes(&e, panel_open) {
                if matches!(e, PanelEvent::Component(ft_plugin_core::ui::Event::Changed { .. })) {
                    call_off_gives();
                }
                plugin_step(|a| a.plugins.panel_event(e));
            }
        }
    }
}

/// Whether the plug-in gets what the person did in its panel. `shows` is false once a confirm step is over the panel: a
/// press told before the next frame drew the step does nothing, since what it asked for could no longer be seen. A
/// field's new text still goes, for the panel comes back with it, and so does a slider's number.
fn panel_takes(event: &PanelEvent, shows: bool) -> bool {
    shows || matches!(event, PanelEvent::Component(ft_plugin_core::ui::Event::Changed { .. } | ft_plugin_core::ui::Event::Slid { .. }))
}

/// What the menu at the bottom left of the window offers: with a plug-in's panel open, the few things asked for most, and the
/// others behind 更多.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FooterItem {
    /// `named`: with the program's name, where the plug-in's own settings are beside it.
    Settings { named: bool },
    Plugins,
    Window(WindowItem),
    Changelog,
    Feedback,
    Discord,
    About,
    Quit,
    PluginSettings,
    PluginApp,
    PluginPin { pinned: bool },
    /// 结束扩展, or 重新启动扩展 with `again`, of the plug-in that runs in this process.
    PluginEnd { again: bool, process: u64 },
    /// `esc`: that key does it too.
    PluginClose { esc: bool },
    /// The menu of [`plugin_more`] comes in the place of this one.
    PluginMore,
}

/// Where people talk about the program, as the README has it.
const DISCORD: &str = "https://discord.gg/HBupZNBK5g";

fn launcher_items() -> Vec<FooterItem> {
    let window = ft_launcher_core::session::WINDOW_ITEMS.map(FooterItem::Window);
    let project = [FooterItem::Changelog, FooterItem::Feedback, FooterItem::About];
    [FooterItem::Settings { named: false }, FooterItem::Plugins].into_iter().chain(window).chain(project).chain([FooterItem::Quit]).collect()
}

/// What shows first with a panel open.
fn plugin_items(pinned: bool) -> Vec<FooterItem> {
    vec![FooterItem::PluginSettings, FooterItem::Feedback, FooterItem::Discord, FooterItem::PluginPin { pinned }, FooterItem::PluginMore]
}

/// What is behind 更多. `app`: it works with a service of the person's. `process`: that it runs in, and whether it goes on once its panel closes: where
/// it does not, 关闭扩展 is its end already. `esc`: that key closes it.
fn plugin_more(app: bool, process: Option<(u64, bool)>, esc: bool) -> Vec<FooterItem> {
    let app = app.then_some(FooterItem::PluginApp);
    let end = |again, process| FooterItem::PluginEnd { again, process };
    let restart = process.map(|(process, _)| end(true, process));
    let quit = process.filter(|(_, goes_on)| *goes_on).map(|(process, _)| end(false, process));
    restart.into_iter().chain(quit).chain([FooterItem::PluginClose { esc }]).chain(app).chain([FooterItem::Settings { named: true }]).collect()
}

fn footer_look(item: &FooterItem) -> (u8, char, String) {
    let (group, glyph, label) = match item {
        FooterItem::PluginEnd { again, .. } => {
            let (glyph, label) = ending::face(*again);
            (0, glyph, label)
        }
        FooterItem::PluginClose { esc: true } => (0, '\u{E711}', tr!("关闭扩展\tEsc", "Close Extension\tEsc")),
        FooterItem::PluginClose { esc: false } => (0, '\u{E711}', tr!("关闭扩展", "Close Extension")),
        FooterItem::Settings { named: false } => (1, '\u{E713}', tr!("设置", "Settings")),
        FooterItem::Plugins => (1, '\u{EA86}', tr!("管理扩展", "Manage Extensions")),
        FooterItem::Window(item) => {
            let (group, glyph, label) = window_look(item);
            return (group + 2, glyph, label);
        }
        FooterItem::Settings { named: true } => (4, '\u{E713}', tr!("FinalTools 设置", "FinalTools Settings")),
        FooterItem::PluginApp => (4, '\u{E71B}', tr!("应用连接", "App Connection")),
        FooterItem::PluginSettings => (4, '\u{E713}', tr!("扩展设置", "Extension Settings")),
        FooterItem::Changelog => (4, '\u{E81C}', tr!("更新日志", "Release Notes")),
        FooterItem::Feedback => (4, '\u{ED15}', tr!("发送反馈", "Send Feedback")),
        FooterItem::Discord => (4, '\u{E8F2}', tr!("加入 Discord", "Join Discord")),
        FooterItem::PluginPin { pinned: false } => (4, '\u{E718}', tr!("固定到输入窗", "Pin to Launcher")),
        FooterItem::PluginPin { pinned: true } => (4, '\u{E77A}', tr!("取消固定", "Unpin")),
        FooterItem::About => (4, '\u{E946}', tr!("关于 FinalTools", "About FinalTools")),
        FooterItem::PluginMore => (5, '\u{E712}', tr!("更多…", "More…")),
        FooterItem::Quit => (5, '\u{E7E8}', tr!("退出 FinalTools", "Quit FinalTools")),
    };
    (group, glyph, label.into())
}

/// A click on the bottom left of the window.
fn footer_menu() {
    let h = handles();
    if nested_loop_running(h.hwnd) || crate::dialogs::system_dialog_open() {
        return;
    }
    let now = || with(|a| {
        let open = a.plugins.open_plugin().filter(|_| panel_shows(a));
        let process = |id: &str| a.plugins.ending(id).map(|(process, _)| (process, a.plugins.outlives_panel()));
        let plugin = open.map(|p| (p.id.clone(), p.app.is_some(), a.session.user().pinned.contains(&ft_launcher_core::session::plugin_key(&p.id)), process(&p.id)));
        (plugin, a.session.confirm().is_some(), esc_closes(a.plugins.panel_scene().as_ref()))
    });
    let Some((plugin, confirm, _)) = now() else { return };
    if confirm {
        // As the window's menu: it answers the step with no.
        return dispatch(Event::WindowMenu);
    }
    let items = plugin.as_ref().map_or_else(launcher_items, |(_, _, pinned, _)| plugin_items(*pinned));
    let mut chosen = show_menu(items, footer_look, footer_place(false));
    if chosen == Some(FooterItem::PluginMore) {
        // Of the plug-in as it is by now: it may have closed or started again under the first menu.
        chosen = match now() {
            Some((Some((id, app, _, process)), false, esc)) if plugin.as_ref().is_some_and(|p| p.0 == id) => show_menu(plugin_more(app, process, esc), footer_look, footer_place(false)),
            _ => None,
        };
    }
    after_modal();
    // The plug-in may have closed under the menu.
    let still = |id: &str| with(|a| panel_shows(a) && a.plugins.open_plugin().is_some_and(|p| p.id == id)).unwrap_or(false);
    let settings = |page| open_settings_at(|h| settings::Entry::Notice { launcher: h }, page);
    match (chosen, plugin) {
        (None, _) => {}
        (Some(FooterItem::Settings { .. }), _) => settings(None),
        (Some(FooterItem::Plugins), _) => settings(Some(settings::PageId::PluginsInstalled)),
        (Some(FooterItem::Window(item)), _) => dispatch(Event::WindowMenuChosen(item)),
        (Some(FooterItem::Changelog), _) => open_project_page(ft_update_core::manifest::RELEASES),
        (Some(FooterItem::Feedback), _) => open_project_page(ft_common::crash::NEW_ISSUE),
        (Some(FooterItem::Discord), _) => open_project_page(DISCORD),
        (Some(FooterItem::About), _) => settings(Some(settings::PageId::About)),
        (Some(FooterItem::Quit), _) => request_quit(),
        (Some(FooterItem::PluginSettings), Some((id, ..))) => {
            settings(Some(settings::PageId::PluginsInstalled));
            settings::show_installed(&id);
        }
        (Some(FooterItem::PluginApp), Some((id, ..))) => {
            settings(Some(settings::PageId::Apps));
            settings::show_app(&id);
        }
        (Some(FooterItem::PluginPin { .. }), Some((id, ..))) => dispatch(Event::PluginPinToggled(ft_launcher_core::session::plugin_key(&id))),
        (Some(FooterItem::PluginEnd { again, process }), Some((id, ..))) if still(&id) => ending::chosen(&id, again, process),
        (Some(FooterItem::PluginClose { .. }), Some((id, ..))) if still(&id) => close_panel(),
        (Some(_), _) => {}
    }
}

/// 更新日志, 发送反馈 and 加入 Discord: a page of the project opens in the person's browser. The program sends nothing itself, and
/// nothing of the person's is in the address. The input window goes once the page is open, so that the browser may come
/// to the front; when it does not open, the window stays and a notice says so.
fn open_project_page(address: &str) {
    let opened = with(|a| a.system.clone()).is_some_and(|s| s.open_address(address) == ActionOutcome::Done);
    log(&format!("input window: {address} {}", if opened { "opened" } else { "failed" }));
    if opened {
        hide_from_outside();
    } else {
        show_notice(tr!("无法打开网页：系统没有可用的默认浏览器，或拒绝了打开。", "The page couldn’t be opened. No default browser is available in Windows, or it couldn’t be opened."));
    }
}

/// A click on the brand logo: the input window hides and the management centre opens on 商店, as a click on a
/// notice's entry opens it on 快捷键. Nothing opens while a menu, prompt or dialog of ours is up.
fn logo_clicked() {
    if nested_loop_running(handles().hwnd) || crate::dialogs::system_dialog_open() {
        log("input window: the logo clicked while a dialog is open; nothing opened");
        return;
    }
    log("input window: the logo clicked");
    open_settings_at(|h| settings::Entry::Notice { launcher: h }, Some(settings::PageId::PluginStore));
}

/// A frame that drew these is on the screen. A confirm step and the front rows are reported to the session once
/// each, with this moment: input made before it was made against what showed before (03's REQ-311, K-19).
fn presented(shown: ui::Shown, at: u32) {
    if let Some((n, pressed, taken)) = SUMMON.with(|s| s.get()).filter(|(n, _, _)| shown.showing == Some(*n)) {
        SUMMON.with(|s| s.set(None));
        // The frame after the first one drawn has begun, so the first is on the screen: an upper bound.
        log(&format!(
            "summon {n}: on screen within {} ms of the key (the system's tick), {:.1} ms after its message was taken",
            at.wrapping_sub(pressed),
            taken.elapsed().as_secs_f64() * 1000.0
        ));
    }
    if shown.step.is_none() && shown.front.is_none() && shown.files.is_none() && shown.answers.is_none() {
        return;
    }
    // SAFETY: waiting for the compositor to put the frame on the screen.
    let composed = unsafe { DwmFlush() }.is_ok();
    if let Some(step) = step_to_report(shown.step, true, composed, with(|a| a.reported_step).flatten()) {
        with(|a| a.reported_step = Some(step));
        dispatch(Event::StepShown { step, at });
    }
    if let Some((generation, rows)) = front_to_report(shown.front, true, composed, with(|a| a.reported_front).flatten()) {
        with(|a| a.reported_front = Some((generation, rows)));
        dispatch(Event::FrontShown { front: generation, rows, at });
    }
    if let Some(change) = shown.answers.filter(|_| composed) {
        with(|a| a.plugins.answers_shown(change, at));
    }
    // The session counts the first frame alone.
    if let Some(generation) = shown.files.filter(|_| composed) {
        dispatch(Event::FilesShown { generation, at });
    }
}

unsafe extern "system" fn input_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let lp = if msg == WM_SIZE { glide::told_size(lp) } else { lp };
    let handled = guarded("input window message", || on_message(hwnd, msg, wp, lp)).flatten();
    match handled {
        Some(r) => r,
        None => gpui_proc(hwnd, msg, wp, lp),
    }
}

fn gpui_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // SAFETY: the procedure the window had, called with the message as it came.
    unsafe { CallWindowProcW(GPUI_PROC.with(|p| p.get()), hwnd, msg, wp, lp) }
}

/// What the app takes of the input window's messages before GPUI: `Some` when GPUI is not to see the message.
fn on_message(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
    match msg {
        WM_ACTIVATE => {
            let inactive = (wp.0 & 0xFFFF) as u32 == WA_INACTIVE;
            let other = HWND(lp.0 as *mut _);
            if inactive {
                trace(|| format!("deactivated: to {}", describe(other)));
            }
            if inactive && !modal_open() && !counts_as_ours(other) && !history_shown() {
                // Toward this program's settings window or its notes, once up, the hide waits until that activation has
                // finished (04's D9); every other deactivation is handled here.
                if crate::dialogs::works_like_another(other) {
                    defer_deactivation(Mode::Launcher);
                } else {
                    launcher_deactivated();
                }
            }
            if !inactive {
                // The input window is active again: a deactivation waiting to be settled has nothing left to do.
                SETTLING.with(|s| s.set(None));
                settings::input_used();
            }
            None
        }
        // The whole window is its client area: GPUI would keep a sizing frame's width free on the left, right and
        // bottom, and the window would be that much smaller than 01's placement says (REQ-10).
        WM_NCCALCSIZE if wp.0 != 0 => Some(LRESULT(0)),
        // The keyboard left GPUI's windows: the own loop takes over.
        WM_KILLFOCUS => {
            ask_own_loop();
            None
        }
        // D10: a close asked of the input window as a window acts as Esc; the program ends through 退出 alone.
        WM_SYSCOMMAND if (wp.0 & 0xFFF0) as u32 == SC_CLOSE => {
            close_asked(false, "SC_CLOSE");
            Some(LRESULT(0))
        }
        WM_CLOSE => {
            close_asked(false, "WM_CLOSE");
            Some(LRESULT(0))
        }
        // What moves the window answers as a caption, most of the empty box too: a right-click there is the window's own, and
        // brings up no menu of the system's; a double click does nothing.
        WM_NCLBUTTONDBLCLK | WM_NCRBUTTONDOWN => Some(LRESULT(0)),
        WM_NCRBUTTONUP => {
            tell(InputEvent::RightUp { line: None, pin: None });
            Some(LRESULT(0))
        }
        // Dragged from here on: it is where it goes.
        WM_ENTERSIZEMOVE => {
            DRAGGING.with(|d| d.set(true));
            glide::arrive();
            grabbed(hwnd);
            None
        }
        WM_EXITSIZEMOVE => {
            let r = gpui_proc(hwnd, msg, wp, lp);
            let let_go = let_go(hwnd);
            refresh_monitors();
            let ended = let_go.and_then(|(rc, moved)| {
                with(|a| {
                    let monitor = a.monitors.of_window(hwnd);
                    // The place that is remembered is the launcher's, also when a large panel, a file or a strip had moved it.
                    let top_left = dragged_corner(a, monitor, PointPx { x: rc.left, y: rc.top });
                    Event::DragEnded { top_left, monitor, moved }
                })
            });
            DRAGGING.with(|d| d.set(false));
            match ended {
                Some(e) => dispatch(e),
                // The room a strip asked for meanwhile is made now, as a dispatch does.
                None => refresh(),
            }
            Some(r)
        }
        WM_WINDOWPOSCHANGING => {
            // SAFETY: what the message carries, ours to change until it is done.
            hosted::under(unsafe { &mut *(lp.0 as *mut WINDOWPOS) });
            None
        }
        // The strip over the window and a plug-in's window in it go where this one does.
        WM_WINDOWPOSCHANGED => {
            // SAFETY: what the message carries.
            let raised = !unsafe { &*(lp.0 as *const WINDOWPOS) }.flags.contains(SWP_NOZORDER);
            let r = gpui_proc(hwnd, msg, wp, lp);
            strip::follow();
            hosted::follow();
            if raised {
                hosted::raise();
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

#[cfg(test)]
mod tests {
    use super::*;

    /// The menu at the bottom left: each group is in one piece, and a plug-in's begins with its settings and the
    /// page for a report and is short, with the others behind 更多 (the owner's wish of 2027-01-02).
    #[test]
    fn the_menu_at_the_bottom_left_has_the_settings() {
        let labels = |items: Vec<FooterItem>| items.iter().map(|i| footer_look(i).2).collect::<Vec<_>>();
        assert_eq!(labels(launcher_items()), ["设置", "管理扩展", "添加文件…", "添加文件夹…", "清空使用历史", "更新日志", "发送反馈", "关于 FinalTools", "退出 FinalTools"]);
        assert_eq!(labels(plugin_items(false)), ["扩展设置", "发送反馈", "加入 Discord", "固定到输入窗", "更多…"]);
        assert_eq!(labels(plugin_items(true)), ["扩展设置", "发送反馈", "加入 Discord", "取消固定", "更多…"]);
        assert_eq!(labels(plugin_more(true, None, true)), ["关闭扩展\tEsc", "应用连接", "FinalTools 设置"]);
        assert_eq!(labels(plugin_more(false, Some((1, false)), false)), ["重新启动扩展", "关闭扩展", "FinalTools 设置"]);
        assert_eq!(labels(plugin_more(false, Some((1, true)), false)), ["重新启动扩展", "结束扩展", "关闭扩展", "FinalTools 设置"]);
        for items in [launcher_items(), plugin_items(true), plugin_more(true, Some((1, true)), true)] {
            assert!(items.iter().map(|i| footer_look(i).0).is_sorted());
        }
    }

    /// 03's SAFE-301: a choice is the line it is drawn on, as the window tells it; every other place is elsewhere.
    #[test]
    fn a_choice_is_its_drawn_line() {
        assert_eq!(spot_of(Some(CANCEL_LINE)), Spot::Choice(Choice::Cancel));
        assert_eq!(spot_of(Some(PROCEED_LINE)), Spot::Choice(Choice::Proceed));
        assert_eq!(spot_of(Some(0)), Spot::Elsewhere, "the question");
        assert_eq!(spot_of(Some(3)), Spot::Elsewhere);
        assert_eq!(spot_of(None), Spot::Elsewhere, "the input row, or outside the window");
    }

    /// An ask for the own loop before the launcher's window is known posts nothing and does not stand: the ask made
    /// once the window is known is then posted (the keys of a hotkey field being recorded are taken by that loop).
    #[test]
    fn an_ask_before_the_window_is_known_does_not_stand() {
        std::thread::spawn(|| {
            assert!(handles().hwnd.is_invalid(), "a thread that made no window");
            ask_own_loop();
            assert!(!OWN_LOOP_ASKED.with(|c| c.get()));
        })
        .join()
        .unwrap();
    }

    /// A summon held before the windows exist stays held while either is missing: handled then, it would be held
    /// again, as a new message with another time and pointer.
    #[test]
    fn a_held_summon_waits_for_both_windows() {
        std::thread::spawn(|| {
            assert!(!is_ready() && !hgui::is_ready(), "a thread that made no window");
            hold_summon(WM_HOTKEY, WPARAM(1), LPARAM(0));
            replay_held();
            assert_eq!(HELD.with(|h| h.borrow().len()), 1);
        })
        .join()
        .unwrap();
    }

    /// Fix round 1, item 4: Alt+F4 (and a close asked of the window) with a panel open closes the panel, as Esc
    /// does, and a held repeat does nothing more; a confirm step comes first; with neither it is the session's Esc.
    #[test]
    fn a_close_with_a_panel_open_closes_the_panel() {
        assert_eq!(close_as(false, false, true), CloseAs::Panel);
        assert_eq!(close_as(true, false, true), CloseAs::Nothing);
        assert_eq!(close_as(false, false, false), CloseAs::Escape);
        assert_eq!(close_as(true, false, false), CloseAs::Escape);
        assert_eq!(close_as(true, true, false), CloseAs::Repeat, "K-410");
        assert_eq!(close_as(true, true, true), CloseAs::Repeat);
        assert_eq!(close_as(false, true, true), CloseAs::Escape, "the confirm step's");
    }

    /// A press in the panel told after a confirm step came over it reaches no plug-in; the text typed before it does.
    #[test]
    fn a_panel_under_a_confirm_step_is_not_pressed() {
        use ft_plugin_core::ui::Event;
        let changed = PanelEvent::Component(Event::Changed { id: "a".into(), value: "x".into() });
        let presses = [
            PanelEvent::Component(Event::Clicked { id: "a".into() }),
            PanelEvent::Component(Event::Submitted { id: "a".into(), value: "x".into() }),
            PanelEvent::Component(Event::RowClicked { list: "l".into(), row: "r".into() }),
            PanelEvent::Component(Event::RowButton { list: "l".into(), row: "r".into(), button: "b".into() }),
            PanelEvent::Dropped { id: "d".into(), paths: vec!["a.png".into()] },
        ];
        assert!(presses.iter().all(|e| panel_takes(e, true) && !panel_takes(e, false)));
        let slid = PanelEvent::Component(Event::Slid { id: "s".into(), value: 1, done: true });
        assert!([changed, slid].iter().all(|e| panel_takes(e, true) && panel_takes(e, false)));
    }


    /// A click is a press and a release on the same line: a drag out of the input box, or from one line to another,
    /// clicks nothing.
    #[test]
    fn a_click_needs_its_press_on_the_same_line() {
        assert_eq!(clicked(Some((2, None)), Some((2, None))), Some((2, None)));
        assert_eq!(clicked(None, Some((2, None))), None, "pressed in the input box");
        assert_eq!(clicked(Some((1, None)), Some((2, None))), None, "pressed on another line");
        assert_eq!(clicked(Some((1, None)), None), None, "let go outside the lines");
        let pin = |key: &str| Some((0, Some(key.to_string())));
        assert_eq!(clicked(pin("a"), pin("a")), pin("a"), "one pinned icon");
        assert_eq!(clicked(pin("a"), pin("b")), None, "pressed on another icon, or on what stood there before");
        assert_eq!(clicked(Some((0, None)), pin("b")), None, "pressed beside the icons");
        assert_eq!(clicked(None, None), None);
    }
}
