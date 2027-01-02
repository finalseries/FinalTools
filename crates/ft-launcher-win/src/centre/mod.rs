//! The centre (04-preferences' settings centre, REQ-401 to REQ-406, grown into one window for every function): a GPUI
//! window (`ft_ui::centre`), the input window grown larger, with a column of pages on two sides, 管理中心 and 设置
//! ([`page`]). This module is the window's host: it holds what each page shows, says it to the window as plain items, and turns what the person
//! does there into edits. No page holds a value of its own: every edit goes to the app through the hooks it
//! installed and is answered with the values as they stand after it.
//!
//! The window is made once, hidden, and kept; opening shows it, closing hides it. It is never touched from inside
//! one of GPUI's own callbacks: what the window tells is queued and handled in a message posted to the window
//! itself, which this module's procedure takes before GPUI's.
//!
//! A hotkey is recorded from the key messages of the thread's own loop, before they are dispatched; no keyboard hook
//! is installed. While a field records, the app's own loop runs instead of GPUI's ([`swallowing`]).

pub(crate) mod account;
pub mod appearance;
pub mod apps;
pub mod command_hotkeys;
pub mod commands;
mod cost;
pub mod files;
pub mod general;
mod graphics;
mod grow;
pub mod guide;
pub mod hotkeys;
mod kit;
mod launcher;
pub mod more;
mod own;
pub mod page;
pub mod plugins;
pub mod screenshot;
pub mod shots;
pub mod quiet;
pub mod running;
pub mod row_icons;

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;
use std::time::Instant;

use ft_launcher_core::settings::Settings;
use ft_prefs_core::fields::{self, LauncherField, LimitField, Pending};
use ft_prefs_core::table::{Binding, Slot};
use ft_common::matcher::Matcher;
use ft_common::text::Query;
use ft_ui::centre::{CentreHandle, CentreHost, NavGroup, NavPage, Scene, Sought, Travel, SEARCH};
use ft_ui::picture::Picture;
use windows::core::{BOOL, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DwmSetWindowAttribute, DWMWA_CLOAKED, DWMWA_TRANSITIONS_FORCEDISABLED, DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND};
use windows::Win32::Graphics::Gdi::{ClientToScreen, GetMonitorInfoW, MonitorFromRect, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST, RedrawWindow, RDW_INVALIDATE, RDW_UPDATENOW, UpdateWindow};
use windows::Win32::UI::Controls::{DRAWITEMSTRUCT, MEASUREITEMSTRUCT};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::Ime::{ImmAssociateContext, ImmAssociateContextEx, HIMC, IACE_DEFAULT};
use windows::Win32::UI::Input::KeyboardAndMouse::{IsWindowEnabled, SetFocus};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::theme::{Palette, Rgb};
use crate::tool::{after_hide, check, Lost, Started};
use crate::util::{guarded, log};

pub(crate) use grow::{wanted as animates, Step, AHEAD as FRAME_AHEAD};

pub use appearance::{AppearanceDone, AppearanceEdit, AppearanceHooks, AppearanceNow};
pub use commands::{CommandsDone, CommandsEdit, CommandsHooks, CommandsNow, UserItemsNow};
pub use fields::{Change, Done};
pub use files::{FilesEdit, FilesHooks, FilesNow};
pub use general::{GeneralDone, GeneralEdit, GeneralHooks, GeneralNow};
pub use hotkeys::{HotkeysDone, HotkeysEdit, HotkeysHooks, HotkeysNow, HotkeysSwitch};
pub use page::{Current, PageId, Section, Side};
pub use quiet::{QuietDone, QuietEdit, QuietHooks, QuietNow};
pub use shots::{ShotsEdit, ShotsHooks};
use crate::shots::ShotsNow;

use kit::{Event, Item};
use launcher::Reason;

/// The window's title.
pub const TITLE: &str = "FinalTools";
/// The window's class: GPUI's own, shared by every window GPUI makes.
pub const CLASS: &str = "Zed::Window";

/// The window told something: the events wait in this thread's queue.
const WM_CENTRE_EVENTS: u32 = WM_APP + 29;
/// The 应用与动作 page's check came back.
const WM_CENTRE_CHECKED: u32 = WM_APP + 30;
/// PR 9's pages show the app's values again, once the message in hand is done.
const WM_CENTRE_MORE: u32 = WM_APP + 31;
/// The window's timer while 快速设置 shows.
const GUIDE_TIMER: usize = 0x4654_4755;
/// The timer that has the 我的扩展 page of the plug-ins look again at what runs, on while it shows.
const RUNNING_TIMER: usize = 0x4654_5055;
/// A plug-in's own settings open, and it starts for them, once the person has stayed with it on 我的扩展 for this long: not for
/// each they go past with the arrows.
const OWN_TIMER: usize = 0x4654_5056;
/// What is looked for in the store stands still for so long before its pictures are fetched.
const FOUND_TIMER: usize = 0x4654_5057;
const FOUND_MS: u32 = 300;
const OWN_MS: u32 = 200;
/// The slot of the recorder that is a hotkey of a plug-in's own: no row of the hotkey table has it.
const OWN_KEYS: Slot = Slot::Plugin(u8::MAX);
const RUNNING_EVERY_MS: u32 = 2000;
/// The timer of what is measured on 外观 ([`cost`]), on until it is done.
const COST_TIMER: usize = 0x4654_434F;
/// Has everything 运行状态 shows read again.
const STATUS_TIMER: usize = 0x4654_5354;

/// The account's threads found something.
const WM_CENTRE_ACCOUNT: u32 = WM_APP + 32;
/// The threads of 应用 found something.
const WM_CENTRE_APPS: u32 = WM_APP + 37;
/// An icon of a list row was loaded.
const WM_CENTRE_ICON: u32 = WM_APP + 33;

/// How the window is reached.
pub enum Entry {
    /// The 设置 action, run from the input window, which holds the foreground.
    Action { launcher: HWND },
    /// The tray menu's 设置 (04's REQ-411): no foreground precondition, no focus check after; `Up` unless the window
    /// could not be shown.
    Tray { launcher: HWND },
    /// A click on a hotkey notice (REQ-401 ③) or on the input window's logo: input to our own process, so the window
    /// may take the foreground; otherwise as `Tray`.
    Notice { launcher: HWND },
}

/// What the window needs from the app.
#[derive(Clone, Copy)]
pub struct Hooks {
    /// The hub: runs the waiting changes in order ([`run_queue`]).
    pub run: fn(),
    /// The values the pages show now; `None` if the app state is in use.
    pub current: fn() -> Option<Current>,
    /// The window went by the way back: the input window comes up in its place.
    pub back: fn(),
    /// Where the input window would be were it summoned now, on the screen: what the window shrinks to on the way back. `None` when that is not known.
    pub row: fn() -> Option<RECT>,
}

/// Where the window opens and how it looks.
#[derive(Clone, Copy)]
pub struct Look {
    pub palette: Palette,
    pub work: RECT,
    pub dpi: u32,
    /// The middle of the launcher's place at its full height, which the window is around; `None` before it has a place.
    pub over: Option<POINT>,
    /// The input window's rectangle, when it shows now: the window opens on it and grows.
    pub from: Option<RECT>,
}

impl Look {
    /// The work area and DPI of the monitor `from` is on.
    pub fn at(input: HWND, palette: Palette, over: Option<POINT>) -> Option<Look> {
        let (work, dpi) = monitor_of(input)?;
        let mut rect = RECT::default();
        // SAFETY: plain queries of our own window into a local.
        let shows = unsafe { IsWindowVisible(input).as_bool() && GetWindowRect(input, &mut rect).is_ok() };
        Some(Look { palette, work, dpi, over, from: shows.then_some(rect) })
    }
}

/// What waits for the window's own message.
enum Told {
    Ui(Event),
    /// The close button, Alt+F4, the system menu.
    Close,
}

thread_local! {
    /// The window, once GPUI has made it.
    static CENTRE: RefCell<Option<CentreHandle>> = const { RefCell::new(None) };
    /// GPUI's own procedure of the window, which ours stands in front of.
    static GPUI_PROC: Cell<WNDPROC> = const { Cell::new(None) };
    /// Asks for the app's own message loop: the keyboard left GPUI's windows, or a field records.
    static OWN_LOOP: Cell<Option<fn()>> = const { Cell::new(None) };
    /// The window shows (it may be minimized).
    static OPEN: Cell<bool> = const { Cell::new(false) };
    /// The page shown, and a number that changes with every visit of a page: the window's text fields and scroll
    /// positions belong to one visit.
    static PAGE: Cell<PageId> = const { Cell::new(PageId::Launcher) };
    static VISIT: Cell<u32> = const { Cell::new(0) };
    /// The visits there were.
    static VISITS: Cell<u32> = const { Cell::new(0) };
    /// The pages gone from to a deeper one ([`PageId::depth`]), shallowest first: the way back goes up through them.
    /// Each with its visit, which it comes back to from a plug-in's page.
    static TRAIL: RefCell<Vec<(PageId, u32)>> = const { RefCell::new(Vec::new()) };
    /// The window was opened from the input window, which the way back then leads to.
    static FROM_INPUT: Cell<bool> = const { Cell::new(false) };
    static TOLD: RefCell<VecDeque<Told>> = const { RefCell::new(VecDeque::new()) };
    /// What the window draws, until something changes.
    static SCENE: RefCell<Option<Rc<Scene>>> = const { RefCell::new(None) };
    /// Whether the window has no input method now ([`sync_input_method`]).
    static IME_OFF: Cell<bool> = const { Cell::new(false) };
    /// Set while what the window told is acted on: a dialog a page opened dispatches this window's messages too.
    static HANDLING: Cell<bool> = const { Cell::new(false) };
    /// What the window is to give the keyboard to ([`focus_on`]), with the count of such asks.
    static FOCUS: Cell<Option<(kit::Id, u32)>> = const { Cell::new(None) };
    /// The setting the box's text found on the page gone to, and how many were gone to so.
    static SEEK: RefCell<Option<(Sought, u32)>> = const { RefCell::new(None) };
    static SEEKS: Cell<u32> = const { Cell::new(0) };
    static FOCUS_ASKS: Cell<u32> = const { Cell::new(0) };

    /// Set for the whole of an open: the window then counts as one of ours (D9).
    static OPENING: Cell<bool> = const { Cell::new(false) };
    static PENDING: RefCell<Pending> = RefCell::new(Pending::default());
    /// The values the pages last took from outside, to tell which fields a refresh changes.
    static SHOWN: RefCell<Option<Current>> = const { RefCell::new(None) };
    static HOOKS: Cell<Option<Hooks>> = const { Cell::new(None) };
    static RUNNING: Cell<bool> = const { Cell::new(false) };
    /// The fields a hub run refused, with the reason shown, since a close or a page switch was asked.
    static REFUSED: RefCell<Vec<LauncherField>> = const { RefCell::new(Vec::new()) };
    /// A close asked while a hub run was under way: the run closes the window when it ends.
    static CLOSE_WAITS: Cell<bool> = const { Cell::new(false) };
    static LOST: Cell<Lost> = const { Cell::new(Lost::Nothing) };
    /// The 常规 page's hooks, installed once by the app; without them the page is not listed.
    static GENERAL: Cell<Option<GeneralHooks>> = const { Cell::new(None) };
    /// The values the 常规 page last took from the app: what a click is applied against.
    static SHOWN_GENERAL: RefCell<Option<GeneralNow>> = const { RefCell::new(None) };
    /// The 外观 page's hooks, installed once by the app; without them the page is not listed.
    static APPEARANCE: Cell<Option<AppearanceHooks>> = const { Cell::new(None) };
    /// The values the 外观 page last took from the app: what an edit is applied against.
    static SHOWN_APPEARANCE: Cell<Option<AppearanceNow>> = const { Cell::new(None) };
    /// The typed edit of 自定义颜色 (S5, S6): its base pair while text is typed and not committed; ended by a commit,
    /// a refusal, Esc, a page switch or a close.
    static APPEARANCE_TYPED: Cell<appearance::TypedEdit> = const { Cell::new(appearance::TypedEdit::new()) };
    /// R11: the commit made by this close or page switch refused the typed colour. Cleared at the top of
    /// `close_asked` and `switch_to`, as `REFUSED` is; a reason line on show (a `Stale` line included) holds nothing.
    static APPEARANCE_REFUSED: Cell<bool> = const { Cell::new(false) };
    /// PR 9's pages: a commit of typed text refused, or its confirm cancelled, at the close or page switch asked.
    static MORE_REFUSED: Cell<bool> = const { Cell::new(false) };
    /// R12: the last custom colour of this opening of the window, which the 自定义 option commits; cleared when the
    /// window closes.
    static LAST_CUSTOM: Cell<Option<Rgb>> = const { Cell::new(None) };
    /// R1: high contrast as the app resolved it, and the palette, for the frame the system draws.
    static HIGH_CONTRAST: Cell<bool> = const { Cell::new(false) };
    static PALETTE: Cell<Option<Palette>> = const { Cell::new(None) };
    /// The committed text of the box in the top row.
    static SEARCHED: RefCell<String> = const { RefCell::new(String::new()) };
    /// Of this window and the input window, this one was in use last ([`come_back`]).
    static RETURNS: Cell<bool> = const { Cell::new(false) };
    /// The person closed the list under 我的扩展. It is open again on the next page, and for another text in the box.
    static FOLDED: Cell<bool> = const { Cell::new(false) };
    /// Counts the times this module put a text in the box: the store's box and the other pages' hold their own.
    static BOXED: Cell<u32> = const { Cell::new(0) };
    /// The plug-ins whose pictures are fetched when [`FOUND_TIMER`] is due.
    static FOUND_WAITS: RefCell<Option<Vec<String>>> = const { RefCell::new(None) };
    /// The plug-in whose own settings open when [`OWN_TIMER`] is due.
    static OWN_WAITS: RefCell<Option<String>> = const { RefCell::new(None) };
    /// The plug-in to bring up in the input window once that is there, and the text for it ([`leads_to`]).
    static OPENS: RefCell<Option<(String, String)>> = const { RefCell::new(None) };
    static MATCHER: RefCell<Option<Matcher>> = const { RefCell::new(None) };
    /// The close asked last is the way back to the input window, not the window's close button.
    static BACK: Cell<bool> = const { Cell::new(false) };
    /// The size the person left the window at, in logical units, for the next time it opens in this run.
    static SIZE: Cell<Option<(f32, f32)>> = const { Cell::new(None) };
    /// The window is growing out of the input window, or shrinking back to it ([`grow`]).
    static WAY: Cell<Option<grow::Way>> = const { Cell::new(None) };
    /// The size the window is drawn at while a step of the way gives it a smaller one ([`step`]).
    static AHEAD: Cell<Option<(i32, i32)>> = const { Cell::new(None) };
    /// The 快捷键 page's hooks, installed once by the app; without them the page is not listed.
    static HOTKEYS: Cell<Option<HotkeysHooks>> = const { Cell::new(None) };
    /// What 快速设置 asks for to have its values looked at again; without it the page is not listed.
    static GUIDE: Cell<Option<fn()>> = const { Cell::new(None) };
    /// The rows the 快捷键 page last took from the app: what a recording is applied against.
    static SHOWN_HOTKEYS: Cell<Option<HotkeysNow>> = const { Cell::new(None) };
    /// The field being recorded and its recorder; ended by a result, Esc, Tab, a click elsewhere, a deactivation, a
    /// page switch, a close.
    static RECORDING: Cell<hotkeys::Recording> = const { Cell::new(hotkeys::Recording { slot: None, recorder: ft_prefs_core::recorder::Recorder::OFF }) };
    /// A key message for the window was retrieved and [`pre_translate`] has not yet handed it to the recorder (V2):
    /// set by [`key_retrieved`], cleared when `pre_translate` takes the message.
    static IN_HAND: Cell<bool> = const { Cell::new(false) };
    /// The refusal said on a slot's line, until the next recording of that slot or a page switch.
    static HOTKEY_SAID: RefCell<Option<(Slot, String)>> = const { RefCell::new(None) };
    static QUIET: Cell<Option<QuietHooks>> = const { Cell::new(None) };
    static SHOWN_QUIET: RefCell<Option<QuietNow>> = const { RefCell::new(None) };
    static FILES: Cell<Option<FilesHooks>> = const { Cell::new(None) };
    static SHOWN_FILES: RefCell<Option<FilesNow>> = const { RefCell::new(None) };
    static SHOTS: Cell<Option<ShotsHooks>> = const { Cell::new(None) };
    static SHOWN_SHOTS: RefCell<Option<ShotsNow>> = const { RefCell::new(None) };
    /// Each add the 免打扰 page sent to the hub since start (8.3): session-wide, kept outside the page, so a test can
    /// read it across a page change and with the window closed.
    static QUIET_COMMITS: Cell<u64> = const { Cell::new(0) };
    /// `--no-ime` (see [`detach_input_method`]); false in a normal start.
    static DETACH_IME: Cell<bool> = const { Cell::new(false) };
}

// ---------------------------------------------------------------------------------------------------------------
// The window.

struct Host;

impl CentreHost for Host {
    fn scene(&self) -> Rc<Scene> {
        if let Some(scene) = SCENE.with(|s| s.borrow().clone()) {
            return scene;
        }
        let scene = Rc::new(guarded("centre scene", build_scene).unwrap_or_default());
        SCENE.with(|s| *s.borrow_mut() = Some(scene.clone()));
        scene
    }

    fn drawn(&self) {
        cost::drawn();
    }

    fn event(&self, event: Event) {
        if matches!(event, Event::Frame) && hwnd().is_some_and(Step::takes) {
            return;
        }
        tell(Told::Ui(event));
    }

    fn travel(&self) -> Option<Travel> {
        let way = WAY.with(|w| w.get())?;
        let full = way.full();
        Some(Travel { width_px: full.right - full.left, height_px: full.bottom - full.top, seen: way.seen(Instant::now()) })
    }

    fn logo(&self, side_px: u32) -> Option<Picture> {
        // The pre-rendered size at or above the box.
        let (pixels, side) = crate::logo::for_side(side_px);
        Picture::from_premultiplied_bgra(side, side, pixels)
    }

    fn icon(&self, name: &str, side_px: u32) -> Option<Picture> {
        row_icons::picture(name, side_px)
    }
}

/// Queues `told` for the window's own message.
fn tell(told: Told) {
    let Some(hwnd) = hwnd() else { return };
    TOLD.with(|q| q.borrow_mut().push_back(told));
    // SAFETY: posting to our own window.
    if unsafe { PostMessageW(Some(hwnd), WM_CENTRE_EVENTS, WPARAM(0), LPARAM(0)) }.is_err() {
        log("centre: an event is queued; its message could not be posted");
    }
}

/// Makes the window, hidden. Called once, as GPUI starts. `own_loop` asks for the app's own message loop.
pub fn make(cx: &mut ft_ui::gpui::App, own_loop: fn()) {
    OWN_LOOP.with(|o| o.set(Some(own_loop)));
    ft_ui::centre::open(cx, Rc::new(Host), TITLE, |opened| match opened {
        Ok(handle) => ready(handle),
        Err(e) => log(&format!("centre: its window was not made ({e:#}); 设置 cannot open")),
    });
}

/// The window exists, hidden: this module's procedure goes in front of GPUI's.
fn ready(handle: CentreHandle) {
    let hwnd = HWND(handle.hwnd() as *mut _);
    // SAFETY: our own window on this thread; the procedure it had is kept and called for everything not taken here.
    unsafe {
        let ours: unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT = centre_proc;
        let old = SetWindowLongPtrW(hwnd, GWLP_WNDPROC, ours as *const () as isize);
        GPUI_PROC.with(|p| p.set(std::mem::transmute::<isize, WNDPROC>(old)));
        // As the input window: rounded corners where the system draws them.
        let round = DWMWCP_ROUND;
        let rounded = DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, std::ptr::from_ref(&round).cast(), std::mem::size_of_val(&round) as u32);
        handle.set_rounded(rounded.is_ok());
    }
    CENTRE.with(|c| *c.borrow_mut() = Some(handle));
    sync_input_method();
    account::start();
    apps::start();
    log("centre: made");
}

/// The window, once made.
fn hwnd() -> Option<HWND> {
    CENTRE.with(|c| c.borrow().as_ref().map(|h| HWND(h.hwnd() as *mut _)))
}

fn is_open() -> bool {
    OPEN.with(|o| o.get())
}

/// The window while it shows: the owner of a dialog a page opens.
fn window() -> Option<HWND> {
    hwnd().filter(|_| is_open())
}

/// The page shown, while the window shows.
fn shown_page() -> Option<PageId> {
    is_open().then(|| PAGE.with(|p| p.get()))
}

fn shows(id: PageId) -> bool {
    shown_page() == Some(id)
}

/// Something the window draws changed: the next frame asks for the scene again. The window's input method follows
/// the recorder.
fn dirty() {
    own_watch();
    found_watch();
    SCENE.with(|s| *s.borrow_mut() = None);
    sync_input_method();
    redraw();
}

/// Draws the scene as it is again.
fn redraw() {
    if is_open() {
        if let Some(h) = CENTRE.with(|c| c.borrow().clone()) {
            h.refresh();
        }
    }
}

/// Ends a drag of a list row with nothing dropped, right after the message in hand: the window lost the keyboard,
/// the pointer's capture or its activation, so no release of the drag will reach it (a release it never sees would
/// otherwise leave the drag on, to land on the next click).
fn cancel_drag() {
    if let Some(h) = CENTRE.with(|c| c.borrow().clone()) {
        h.cancel_drag();
    }
}

/// Wakes the window from another thread.
#[derive(Clone, Copy)]
pub(crate) struct Waker(isize);

impl Waker {
    /// The 应用与动作 page's check has its answer. False when the message could not be posted.
    pub fn checked(&self) -> bool {
        self.post(WM_CENTRE_CHECKED)
    }

    /// The account's thread has news.
    fn account(&self) -> bool {
        self.post(WM_CENTRE_ACCOUNT)
    }

    /// The threads of 应用 have news.
    fn apps(&self) -> bool {
        self.post(WM_CENTRE_APPS)
    }

    fn post(&self, msg: u32) -> bool {
        // SAFETY: a post by value; it carries no pointer, so a window that is gone loses nothing.
        self.0 != 0 && unsafe { PostMessageW(Some(HWND(self.0 as *mut _)), msg, WPARAM(0), LPARAM(0)) }.is_ok()
    }
}

fn waker() -> Waker {
    Waker(hwnd().map_or(0, |h| h.0 as isize))
}

unsafe extern "system" fn centre_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let lp = match AHEAD.with(|a| a.get()) {
        Some((w, h)) if msg == WM_SIZE => LPARAM(((h as u16 as isize) << 16) | w as u16 as isize),
        _ => lp,
    };
    let r = match guarded("centre message", || on_message(msg, wp, lp)).flatten() {
        Some(r) => r,
        // SAFETY: the procedure the window had, called with the message as it came.
        None => unsafe { CallWindowProcW(GPUI_PROC.with(|p| p.get()), hwnd, msg, wp, lp) },
    };
    // GPUI turns the frame dark or light with the system's mode, whatever mode the person chose here (REQ-412): it is
    // put back to the palette's.
    if msg == WM_SETTINGCHANGE {
        guarded("centre frame", || set_frame(hwnd));
    }
    r
}

/// What this module takes of the window's messages before GPUI: `Some` when GPUI is not to see the message.
fn on_message(msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
    match msg {
        WM_CENTRE_EVENTS => {
            drain();
            Some(LRESULT(0))
        }
        WM_CENTRE_CHECKED => {
            commands::rechecked();
            dirty();
            Some(LRESULT(0))
        }
        WM_CENTRE_ICON => {
            if row_icons::arrived() {
                redraw();
            }
            Some(LRESULT(0))
        }
        WM_CENTRE_ACCOUNT => {
            if account::arrived() {
                dirty();
            }
            Some(LRESULT(0))
        }
        WM_CENTRE_APPS => {
            if apps::arrived() {
                dirty();
            }
            Some(LRESULT(0))
        }
        WM_CENTRE_MORE => {
            more::refresh();
            Some(LRESULT(0))
        }
        WM_TIMER if wp.0 == GUIDE_TIMER => {
            guide_look();
            Some(LRESULT(0))
        }
        WM_TIMER if wp.0 == OWN_TIMER => {
            own_forget();
            if shows(PageId::PluginsInstalled) {
                plugins::own_due();
                dirty();
            }
            Some(LRESULT(0))
        }
        WM_TIMER if wp.0 == FOUND_TIMER => {
            FOUND_WAITS.with(|f| f.borrow_mut().take());
            watch(FOUND_TIMER, FOUND_MS, false);
            plugins::found_due();
            dirty();
            Some(LRESULT(0))
        }
        WM_TIMER if wp.0 == RUNNING_TIMER => {
            if shows(PageId::PluginsInstalled) && plugins::look() {
                dirty();
            }
            Some(LRESULT(0))
        }
        WM_TIMER if wp.0 == STATUS_TIMER => {
            // Nothing is read for a window that is not to be seen (REQ-461 ⑥). SAFETY: a plain query.
            if shows(PageId::Running) && !hwnd().is_some_and(|w| unsafe { IsIconic(w) }.as_bool()) {
                running::tick();
                dirty();
            }
            Some(LRESULT(0))
        }
        WM_TIMER if wp.0 == COST_TIMER => {
            if cost::look() {
                watch(COST_TIMER, cost::EVERY_MS, false);
                dirty();
            }
            Some(LRESULT(0))
        }
        // The window is never destroyed by a close: the close is this module's to carry out, in its own message.
        WM_CLOSE => {
            tell(Told::Close);
            Some(LRESULT(0))
        }
        // The keyboard left GPUI's windows: the app's own loop takes over, and a drag of a list row ends.
        WM_KILLFOCUS => {
            cancel_drag();
            if let Some(ask) = OWN_LOOP.with(|o| o.get()) {
                ask();
            }
            None
        }
        // The pointer's capture left the window (a menu or a modal loop took it, or the window gave it up at a
        // release, which GPUI does before it handles that release): a drag of a list row ends, after this message.
        WM_CAPTURECHANGED => {
            cancel_drag();
            None
        }
        // On the way to or from the input window the window is smaller than its smallest.
        WM_GETMINMAXINFO if WAY.with(|w| w.get()).is_some() => {
            // SAFETY: the structure the system handed us for this message.
            unsafe { (*(lp.0 as *mut MINMAXINFO)).ptMinTrackSize = POINT { x: 1, y: 1 } };
            Some(LRESULT(0))
        }
        // S3: the window's own move, size or menu loop runs with this window still active, so no deactivation ends
        // a recording; it ends as the loop starts.
        WM_ENTERSIZEMOVE | WM_ENTERMENULOOP => {
            arrive();
            cancel_recording(if msg == WM_ENTERSIZEMOVE { "move or size loop" } else { "menu loop" });
            dirty();
            None
        }
        // Minimised or maximised on the way: from its own place, which is where it is restored to.
        WM_SYSCOMMAND => {
            arrive();
            None
        }
        WM_ACTIVATE => {
            if (wp.0 & 0xFFFF) as u32 == WA_INACTIVE {
                cancel_recording("deactivated");
                cancel_drag();
                if OPENING.with(|o| o.get()) {
                    Lost::record(&LOST, Lost::Inactive);
                }
                dirty();
            } else if is_open() && (wp.0 >> 16) & 0xFFFF == 0 {
                RETURNS.with(|r| r.set(true));
                // Back from elsewhere (Task Manager, say): the 常规 page is read again (REQ-410).
                if let Some(now) = general_now() {
                    general_changed(&now);
                }
                // And the 快捷键 page tries again what the system refused (section 5).
                if shown_page().is_some_and(on_hotkeys) {
                    hotkeys_retry();
                }
                if shows(PageId::Screenshot) {
                    screenshot::active_again();
                }
                if shows(PageId::Guide) {
                    guide_look();
                }
                dirty();
            }
            None
        }
        // An owner-drawn menu of ours (the 免打扰 page's pick menu, shown by `dialogs::track_menu` with this window
        // as its owner). `wParam` is 0 for a menu; the helpers answer false for anything else.
        WM_MEASUREITEM if wp.0 == 0 => {
            // SAFETY: the structure the system handed us for this message.
            let m = unsafe { &mut *(lp.0 as *mut MEASUREITEMSTRUCT) };
            crate::dialogs::measure_menu_item(m).then_some(LRESULT(1))
        }
        WM_DRAWITEM if wp.0 == 0 => {
            // SAFETY: the structure the system handed us for this message.
            let d = unsafe { &*(lp.0 as *const DRAWITEMSTRUCT) };
            crate::dialogs::draw_menu_item(d).then_some(LRESULT(1))
        }
        WM_ENDSESSION if wp.0 != 0 => {
            let left = names_left(&pending(|p| p.fields()), APPEARANCE_TYPED.with(|t| t.get().base().is_some()));
            if !left.is_empty() {
                log(&format!("settings: not committed at close: {left}"));
            }
            None
        }
        _ => None,
    }
}

/// [`WM_CENTRE_EVENTS`]: what the window told since the last one, in order.
fn drain() {
    // A drain inside a drain (a dialog a page opened dispatched the message) leaves the rest to the outer one.
    if HANDLING.with(|h| h.replace(true)) {
        return;
    }
    while let Some(told) = TOLD.with(|q| q.borrow_mut().pop_front()) {
        if guarded("centre event", || on_told(told)).is_none() {
            break;
        }
    }
    HANDLING.with(|h| h.set(false));
    dirty();
    // What was done may have left the keyboard outside GPUI's windows (the window hidden, a dialog closed onto
    // another program): the app's own loop is asked for, and returns at once when it is not due.
    if let Some(ask) = OWN_LOOP.with(|o| o.get()) {
        ask();
    }
}

fn on_told(told: Told) {
    // What a window that has closed since still had to tell is dropped.
    let Some(page) = shown_page() else { return };
    if WAY.with(|w| w.get()).is_some_and(|w| w.back) && !matches!(told, Told::Ui(Event::Frame)) {
        // It is going: a close asked of it is under way, and nothing else is for a window on its way out.
        return;
    }
    match told {
        Told::Ui(Event::Frame) => step(),
        Told::Close | Told::Ui(Event::Close) => {
            BACK.with(|b| b.set(false));
            close_asked();
        }
        Told::Ui(Event::Leave) => {
            if plugins::is_plugins(page) && plugins::step_back() {
                return;
            }
            if page == PageId::Running && running::step_back() {
                // What it stepped back to is drawn at once, not with the next reading.
                return dirty();
            }
            if let Some((up, _)) = TRAIL.with(|t| t.borrow().last().copied()) {
                return switch_to(up);
            }
            BACK.with(|b| b.set(FROM_INPUT.with(|f| f.get())));
            close_asked();
        }
        Told::Ui(Event::Home) => switch_to(last_of(Side::Manage)),
        Told::Ui(Event::Settings) => {
            if page.side() != Some(Side::Settings) {
                switch_to(last_of(Side::Settings));
            }
        }
        Told::Ui(Event::Account) => switch_to(PageId::Account),
        // 我的扩展 pressed while it shows closes the list under it, and opens it again.
        Told::Ui(Event::Page(key)) if page == PageId::PluginsInstalled && key == page.key() => FOLDED.with(|f| f.set(!f.get())),
        Told::Ui(Event::Page(key)) => {
            if let Some(id) = pages_shown().into_iter().find(|p| p.key() == key) {
                go_to(id);
            }
        }
        Told::Ui(Event::Select(plugins::ids::INSTALLED_LIST, row)) if !page.is_store() => {
            if let Some(id) = SEARCHED.with(|s| plugins::on_row(&s.borrow(), row)) {
                leads_to(plugins::Way::Manage(id));
            }
        }
        // The store's own box.
        Told::Ui(event @ (Event::Search(_) | Event::Enter(SEARCH) | Event::Step(_))) if page.is_store() => page_event(page, &event),
        Told::Ui(Event::Step(by)) => {
            // From a page the box's text does not find, the first (or last) that it does.
            let found: Vec<PageId> = found().into_iter().map(|(p, _)| p).collect();
            let to = match found.iter().position(|p| *p == page) {
                Some(at) => at.checked_add_signed(by as isize),
                None if by > 0 => Some(0),
                None => found.len().checked_sub(1),
            };
            if let Some(id) = to.and_then(|at| found.get(at)) {
                go_to(*id);
            }
        }
        Told::Ui(Event::Search(text)) => {
            SEARCHED.with(|s| *s.borrow_mut() = text);
            FOLDED.with(|f| f.set(false));
        }
        Told::Ui(Event::Enter(SEARCH)) => {
            if let Some((id, _)) = found().first().filter(|_| SEARCHED.with(|s| !s.borrow().trim().is_empty())) {
                go_to(*id);
            }
        }
        Told::Ui(Event::Menu { id, at, .. }) if choose_in_menu(page, id, at) => {}
        Told::Ui(event) => page_event(page, &event),
    }
}

/// The page the person went to in the column; 我的扩展 shows the first plug-in the box's text found, if it found any.
fn go_to(id: PageId) {
    let first = SEARCHED.with(|s| plugins::first_found(&s.borrow())).filter(|_| id == PageId::PluginsInstalled);
    match first {
        Some(plugin) => leads_to(plugins::Way::Manage(plugin)),
        None => {
            // What of the page the box's text found is brought into sight there.
            let what = found().into_iter().find(|(p, what)| *p == id && !what.is_empty()).map(|(_, what)| what.to_string());
            switch_to(id);
            if shows(id) {
                seek(what.map(Sought::Titled));
            }
        }
    }
}

/// The page shown brings the setting `what` into sight and lights it, or none.
fn seek(what: Option<Sought>) {
    let number = SEEKS.with(|n| n.replace(n.get().wrapping_add(1)));
    SEEK.with(|s| *s.borrow_mut() = what.map(|what| (what, number)));
    dirty();
}

/// The menu of a setting with a few options ([`ft_ui::centre::Set::Popup`]), which is told as a choice made on the page. False when no such
/// setting asked for it.
fn choose_in_menu(page: PageId, id: kit::Id, at: (i32, i32)) -> bool {
    let popup_of = || {
        let groups = build_scene().items.into_iter().filter_map(|i| if let Item::Group(g) = i { Some(g.rows) } else { None });
        groups.flatten().find_map(|r| match r.set {
            kit::Set::Popup(options, chosen) if r.id == id => Some((options, chosen)),
            _ => None,
        })
    };
    let Some((options, chosen)) = popup_of() else { return false };
    // CheckMark.
    let entry = |(i, o): (usize, &String)| if chosen == Some(i) { crate::dialogs::MenuEntry::with_glyph(o, '\u{E73E}') } else { crate::dialogs::MenuEntry::plain(o) };
    let picked = popup(&options.iter().enumerate().map(entry).collect::<Vec<_>>(), at);
    // While a menu is up the program goes on: what it was about may be gone, or offer something else.
    if let Some(i) = picked.filter(|_| shows(page) && popup_of().is_some_and(|(now, _)| now == options)) {
        page_event(page, &Event::Choose(id, i));
    }
    true
}

/// What the person did on page `page`.
fn page_event(page: PageId, event: &Event) {
    match page {
        PageId::General => {
            let Some(now) = SHOWN_GENERAL.with(|g| g.borrow().clone()) else { return };
            if let Some(edit) = general::clicked(event, &now) {
                general_click(edit);
            }
        }
        PageId::Launcher => launcher_event(event),
        PageId::Appearance => {
            let Some(now) = SHOWN_APPEARANCE.with(|s| s.get()) else { return };
            match appearance::said(event, &now) {
                appearance::AppearanceSaid::Nothing => {}
                appearance::AppearanceSaid::Edit(e) => appearance_choose(e, now),
                appearance::AppearanceSaid::Typed => APPEARANCE_TYPED.with(|t| {
                    let mut e = t.get();
                    e.typed(&now);
                    t.set(e);
                }),
                // S6: the refused insertion marks the edit, as `EN_MAXTEXT` did; the commit then refuses it.
                appearance::AppearanceSaid::Cut => APPEARANCE_TYPED.with(|t| {
                    let mut e = t.get();
                    e.cut();
                    t.set(e);
                }),
                appearance::AppearanceSaid::Left => {
                    // As PR 2's number fields: the text is marked, then committed.
                    let left = APPEARANCE_TYPED.with(|t| {
                        let mut e = t.get();
                        let left = e.leave();
                        t.set(e);
                        left
                    });
                    if left {
                        appearance_commit_left();
                    }
                }
                appearance::AppearanceSaid::Commit => {
                    let _ = appearance_commit_typed();
                }
                appearance::AppearanceSaid::Revert => appearance_revert(),
                appearance::AppearanceSaid::Pick => appearance_pick(),
                appearance::AppearanceSaid::PickPicture(of) => appearance_pick_picture(of),
                appearance::AppearanceSaid::Picture(ask) => appearance_picture(ask),
                appearance::AppearanceSaid::Measure => measure(now.frames),
            }
        }
        PageId::Account => account::event(event),
        PageId::Hotkeys => {
            let said = hotkeys::said(event);
            // A click anywhere but on a hotkey field, and the keyboard going to a text field, end a recording, as the
            // focus leaving the field did: what is typed next is that field's, not a combination (REQ-414).
            let elsewhere = matches!(event, Event::Click(_) | Event::Choose(..) | Event::Select(..) | Event::Press(..) | Event::Focus(_));
            if elsewhere && !matches!(said, hotkeys::HotkeysSaid::Arm(_)) {
                cancel_recording("focus lost");
            }
            if said != hotkeys::HotkeysSaid::Nothing {
                hotkeys::refuse(None);
            }
            match said {
                hotkeys::HotkeysSaid::Nothing => {}
                hotkeys::HotkeysSaid::Arm(slot) => hotkeys_arm(slot),
                hotkeys::HotkeysSaid::Default(slot) => hotkeys_apply(HotkeysEdit::Default(slot)),
                hotkeys::HotkeysSaid::TakeBack => hotkeys_switch(|now| HotkeysSwitch::TakeBack(!now.take_back)),
                hotkeys::HotkeysSaid::WinTap => hotkeys_switch(|now| HotkeysSwitch::WinTap(!now.win_tap)),
                hotkeys::HotkeysSaid::FullscreenWinTap(to) => hotkeys_switch(|_| HotkeysSwitch::FullscreenWinTap(to)),
                hotkeys::HotkeysSaid::ToCommands => {
                    switch_to(PageId::Commands);
                    show_command_hotkeys();
                }
            }
        }
        PageId::Quiet => {
            let Some(now) = shown_quiet() else { return };
            match quiet::said(event, &now) {
                quiet::QuietSaid::Nothing => {}
                quiet::QuietSaid::Fullscreen(on) => quiet_fullscreen(on),
                quiet::QuietSaid::Add => quiet_add_typed(),
                quiet::QuietSaid::Remove => quiet_remove(),
                quiet::QuietSaid::Pick => quiet_pick(),
            }
        }
        PageId::Commands => {
            command_recording_ends(event);
            if !commands::event(event) && matches!(event, Event::Escape(_)) {
                // An Esc the page has no use for is the window's, as anywhere else on it.
                on_told(Told::Ui(Event::Leave));
            }
        }
        PageId::Clipboard | PageId::Engines | PageId::ActionSettings | PageId::Data | PageId::About => {
            let _ = more::event(event);
        }
        PageId::Files => files_event(event),
        PageId::Shots => shots_event(event),
        PageId::Screenshot => screenshot::event(event),
        PageId::Guide => match guide::said(event) {
            guide::GuideSaid::Nothing => {}
            guide::GuideSaid::Page(id) => switch_to(id),
            guide::GuideSaid::TakeBack => hotkeys_switch(|now| HotkeysSwitch::TakeBack(!now.take_back)),
            guide::GuideSaid::Done => dirty(),
        },
        PageId::Running => match running::event(event) {
            (_, Some(way)) => leads_to(way),
            (false, None) if matches!(event, Event::Escape(_)) => on_told(Told::Ui(Event::Leave)),
            _ => dirty(),
        },
        PageId::Apps => match apps::event(event) {
            (_, Some(way)) => leads_to(way),
            // An Esc the page has no use for is the window's, as anywhere else on it.
            (false, None) if matches!(event, Event::Escape(_)) => on_told(Told::Ui(Event::Leave)),
            _ => {}
        },
        PageId::PluginStore | PageId::PluginPage | PageId::PluginsInstalled => {
            if matches!(event, Event::Click(_) | Event::Choose(..) | Event::Select(..) | Event::Press(..) | Event::Menu { .. } | Event::Focus(_)) {
                cancel_recording("focus lost");
                hotkeys_say(OWN_KEYS, None);
            }
            if let Some(way) = plugins::leads(event) {
                leads_to(way);
            } else if !plugins::event(event) && matches!(event, Event::Escape(_)) {
                // An Esc the page has no use for is the window's, as anywhere else on it.
                on_told(Told::Ui(Event::Leave));
            } else if let Some(way) = plugins::onward() {
                leads_to(way);
            }
        }
    }
}

/// Opens `address` in the person's browser, on a thread that may wait for it. `who` asks, for the log.
#[cfg(not(any(test, feature = "desktop-tests")))]
pub(crate) fn open_address(_who: &str, address: &str) -> ft_actions_win::Outcome {
    use ft_actions_win::System as _;
    let _com = crate::util::Apartment::enter();
    ft_actions_win::Shell.open_address(address)
}

/// A test build opens no browser: the address is in its log for the test to read.
#[cfg(feature = "desktop-tests")]
pub(crate) fn open_address(who: &str, address: &str) -> ft_actions_win::Outcome {
    use ft_actions_win::System as _;
    log(&format!("{who}: would open {address}"));
    ft_actions_win::Recorder::default().open_address(address)
}

/// Nor does a unit test.
#[cfg(all(test, not(feature = "desktop-tests")))]
pub(crate) fn open_address(_who: &str, _address: &str) -> ft_actions_win::Outcome {
    ft_actions_win::Outcome::Done
}

/// To another of the plug-ins' pages, or to the input window with one of them up.
fn leads_to(way: plugins::Way) {
    match way {
        plugins::Way::Store(text) => {
            switch_to(PageId::PluginStore);
            if shows(PageId::PluginStore) && !text.is_empty() {
                plugins::search(&text);
                boxed();
            }
        }
        plugins::Way::Page(place) => {
            if !(shows(PageId::PluginPage) && plugins::go_on(&place)) {
                plugins::turn_to(&place);
                switch_to(PageId::PluginPage);
            }
        }
        plugins::Way::Update => switch_to(PageId::About),
        plugins::Way::Manage(id) => {
            switch_to(PageId::PluginsInstalled);
            if shows(PageId::PluginsInstalled) {
                plugins::choose_installed(&id);
            }
        }
        // Whatever this one was opened from.
        plugins::Way::Open(id) => {
            OPENS.with(|o| *o.borrow_mut() = Some((id, String::new())));
            BACK.with(|b| b.set(true));
            close_asked();
        }
        plugins::Way::OpenWith(id, input) => {
            OPENS.with(|o| *o.borrow_mut() = Some((id, input)));
            BACK.with(|b| b.set(true));
            close_asked();
        }
    }
    dirty();
}

/// The box holds another text from now on.
pub(super) fn boxed() {
    BOXED.with(|b| b.set(b.get().wrapping_add(1)));
}

/// The 输入窗 page: a choice or a switch is one change, made at once; a number field's text waits until the field is
/// left or Enter is pressed in it, and Esc puts the value in effect back.
fn launcher_event(event: &Event) {
    match event {
        Event::Typed(id, text) => {
            if let Some(f) = launcher::number_field(*id) {
                launcher::typed(f, text.clone());
                pending(|p| p.user_text(f, text));
            }
        }
        Event::Blur(id) | Event::Enter(id) => {
            if launcher::number_field(*id).is_some() {
                pending(|p| p.left());
                run_hub();
            }
        }
        Event::Escape(id) => {
            if let Some(f) = launcher::number_field(*id) {
                revert(f);
            }
        }
        Event::Click(id) | Event::Choose(id, _) => {
            let option = match event {
                Event::Choose(_, i) => Some(*i),
                _ => None,
            };
            let Some(now) = SHOWN.with(|s| s.borrow().clone()) else { return };
            if let Some(change) = launcher::picked(*id, option, &now.launcher) {
                pending(|p| p.push(change));
                run_hub();
            }
        }
        _ => {}
    }
}

fn build_scene() -> Scene {
    let page = PAGE.with(|p| p.get());
    let searched = found();
    let side = side_shown();
    let app = plugins::current();
    let updates = app.as_ref().map_or(0, |n| n.updates());
    let up = TRAIL.with(|t| t.borrow().last().map(|(p, _)| *p));
    let group = |name: &str, holds: &dyn Fn(PageId) -> bool| {
        let pages: Vec<NavPage> = searched
            .iter()
            .filter(|(p, _)| holds(*p))
            .map(|(p, note)| NavPage {
                key: p.key(),
                glyph: p.glyph(),
                label: p.title().to_string(),
                note: (*note).to_string(),
                count: if *p == PageId::PluginsInstalled { updates } else { 0 },
                fold: if *p == PageId::PluginsInstalled { SEARCHED.with(|s| plugins::fold(app.as_ref(), &s.borrow(), FOLDED.with(|f| f.get()))) } else { None },
                // A plug-in's page is in no column: the one it was opened from stays marked.
                selected: *p == page || (page == PageId::PluginPage && up == Some(*p)),
            })
            .collect();
        (!pages.is_empty()).then(|| NavGroup { name: name.to_string(), pages })
    };
    let nav = side.sections().filter_map(|s| group(s.title(), &|p| s.pages().contains(&p))).chain(group(side.other().elsewhere(), &|p| p.side() == Some(side.other()))).collect();
    let mut items: Vec<Item> = Vec::new();
    let mut drawn = plugins::Drawn::default();
    let mut roster = None;
    // The hotkey being recorded, and what was said of the last one.
    let rec = RECORDING.with(|r| r.get());
    let recording = rec.slot.filter(|_| rec.recorder.recording());
    let said = HOTKEY_SAID.with(|s| s.borrow().clone());
    let said = said.as_ref().map(|(slot, text)| (*slot, text.as_str()));
    match page {
        PageId::General => {
            if let Some(now) = SHOWN_GENERAL.with(|g| g.borrow().clone()) {
                general::items(&now, &mut items);
            }
        }
        PageId::Launcher => {
            if let Some(now) = SHOWN.with(|s| s.borrow().clone()) {
                launcher::items(&now.launcher, &mut items);
            }
        }
        PageId::Appearance => {
            if let Some(now) = SHOWN_APPEARANCE.with(|s| s.get()) {
                appearance::items(&now, LAST_CUSTOM.with(|l| l.get()).map(Into::into), &mut items);
            }
        }
        PageId::Account => account::items(&mut items),
        PageId::Hotkeys => {
            if let Some(now) = SHOWN_HOTKEYS.with(|s| s.get()) {
                hotkeys::items(&now, recording, said, &mut items);
            }
        }
        PageId::Quiet => {
            if let Some(now) = SHOWN_QUIET.with(|q| q.borrow().clone()) {
                quiet::items(&now, &mut items);
            }
        }
        PageId::Files => {
            if let Some(now) = SHOWN_FILES.with(|f| f.borrow().clone()) {
                files::items(&now, &mut items);
            }
        }
        PageId::Shots => {
            if let Some(now) = SHOWN_SHOTS.with(|s| s.borrow().clone()) {
                shots::items(&now, &mut items);
            }
        }
        PageId::Commands => {
            let page = commands::drawn(recording, said.filter(|(slot, _)| matches!(slot, Slot::Command(_))).map(|(_, text)| text));
            (roster, items, drawn.sheet) = (Some(page.roster), page.items, page.sheet);
        }
        PageId::Clipboard | PageId::Engines | PageId::ActionSettings | PageId::Data | PageId::About => more::items(&mut items),
        PageId::Screenshot => screenshot::items(&mut items),
        PageId::Guide => {
            guide::items(SHOWN_HOTKEYS.with(|s| s.get()).as_ref(), screenshot::current().as_ref(), app.as_ref(), &mut items);
        }
        PageId::Apps => {
            drawn = apps::drawn(app.as_ref());
            items = std::mem::take(&mut drawn.items);
        }
        PageId::Running => {
            drawn = running::drawn();
            items = std::mem::take(&mut drawn.items);
        }
        PageId::PluginStore | PageId::PluginPage | PageId::PluginsInstalled => {
            let own = Some(OWN_KEYS);
            drawn = plugins::drawn(recording == own, said.filter(|(slot, _)| Some(*slot) == own).map(|(_, text)| text));
            items = std::mem::take(&mut drawn.items);
        }
    }
    let back = plugins::leads_back(up == Some(PageId::PluginStore));
    let (chip, search) = match page {
        PageId::PluginStore => (side.title(), ft_plugin_store::text::SEARCH.s()),
        // It leads back there.
        PageId::PluginPage => (back.as_deref().or(up.map(PageId::title)).unwrap_or(side.title()), ""),
        _ => (side.title(), side.search()),
    };
    let text = if page == PageId::PluginStore { plugins::query() } else { SEARCHED.with(|s| s.borrow().clone()) };
    // These say themselves what they are about.
    let named = !page.is_store() && page != PageId::Commands && drawn.bar.as_ref().is_none_or(|b| b.back.is_none());
    // 我的扩展 has a place for each plug-in, and for each page of its settings; the store one for each of its tabs.
    let place = match page {
        _ if plugins::is_plugins(page) => plugins::place() << 16,
        PageId::Running => running::place() << 16,
        _ => 0,
    };
    Scene {
        chip: chip.to_string(),
        back: page == PageId::PluginPage,
        search: search.to_string(),
        typed: (text, BOXED.with(|b| b.get())),
        roster,
        lead: drawn.lead,
        tabs: drawn.tabs,
        foot: drawn.foot,
        sheet: drawn.sheet,
        nav,
        home: (side == Side::Settings).then(|| Side::Manage.title().to_string()),
        in_settings: page.side() == Some(Side::Settings),
        person: account::person(page == PageId::Account),
        page: VISIT.with(|v| v.get()) ^ place,
        title: if named { page.title().to_string() } else { String::new() },
        items,
        focus: FOCUS.with(|f| f.get()),
        seek: SEEK.with(|s| s.borrow().clone()),
        bar: drawn.bar,
        comes: drawn.comes,
        drops: if plugins::is_plugins(page) { ft_plugin_store::text::DROP_HERE.to_string() } else { String::new() },
    }
}

/// The side the column shows: the page's, or under the account the one it was opened from.
fn side_shown() -> Side {
    let page = PAGE.with(|p| p.get());
    page.side().or_else(|| TRAIL.with(|t| t.borrow().last().and_then(|(p, _)| p.side()))).unwrap_or(Side::Manage)
}

/// The page `side` opens on: the first the window lists.
fn first_of(side: Side) -> PageId {
    side.sections().flat_map(section_pages).next().unwrap_or(PageId::Launcher)
}

/// The page of `side` the person came from, else its first.
fn last_of(side: Side) -> PageId {
    TRAIL.with(|t| t.borrow().iter().map(|(p, _)| *p).find(|p| p.side() == Some(side))).unwrap_or_else(|| first_of(side))
}

/// The pages with hotkeys to record, on one recorder.
fn on_hotkeys(id: PageId) -> bool {
    id == PageId::Hotkeys || shows_commands(id)
}

/// The page that shows the command hotkeys, each with its command.
fn shows_commands(id: PageId) -> bool {
    id == PageId::Commands
}

/// The window gives the keyboard to button or text field `id` of the page shown and brings it into view: a question's 取消,
/// as it is asked (SAFE-404), so that Enter cancels.
pub(super) fn focus_on(id: kit::Id) {
    let asks = FOCUS_ASKS.with(|a| a.replace(a.get().wrapping_add(1)).wrapping_add(1));
    FOCUS.with(|f| f.set(Some((id, asks))));
}

/// Whether the window lists page `id`: a page whose hooks the app did not install is left out (the window's own
/// tests install none).
fn listed(id: PageId) -> bool {
    match id {
        PageId::Launcher | PageId::Account => true,
        PageId::Screenshot => screenshot::installed(),
        PageId::Running => running::installed(),
        PageId::Guide => GUIDE.with(|g| g.get().is_some()),
        PageId::Apps => apps::installed() && plugins::installed(),
        PageId::PluginStore | PageId::PluginPage | PageId::PluginsInstalled => plugins::installed(),
        PageId::General => GENERAL.with(|g| g.get().is_some()),
        PageId::Appearance => APPEARANCE.with(|a| a.get().is_some()),
        PageId::Hotkeys => HOTKEYS.with(|h| h.get().is_some()),
        PageId::Commands => commands::installed(),
        PageId::Quiet => QUIET.with(|q| q.get().is_some()),
        PageId::Files => FILES.with(|f| f.get().is_some()),
        PageId::Shots => SHOTS.with(|s| s.get().is_some()),
        PageId::Clipboard | PageId::Engines | PageId::ActionSettings | PageId::Data | PageId::About => more::installed(),
    }
}

/// The pages a group lists, in order.
fn section_pages(section: Section) -> Vec<PageId> {
    section.pages().iter().copied().filter(|p| listed(*p)).collect()
}

/// Every page the window lists on either side, group by group.
pub fn pages_shown() -> Vec<PageId> {
    Section::ALL.into_iter().flat_map(section_pages).collect()
}

/// The pages the column shows now, in its order, each with what of it the box's text found: those of the side shown while
/// the box is empty; a search goes through both, this side first.
fn found() -> Vec<(PageId, &'static str)> {
    let side = side_shown();
    let of = |side: Side| side.sections().flat_map(section_pages);
    let text = SEARCHED.with(|s| s.borrow().trim().to_string());
    let Some(q) = Query::parse(&text) else { return of(side).map(|p| (p, "")).collect() };
    let pages = of(side).chain(of(side.other()));
    MATCHER.with(|m| {
        let mut m = m.borrow_mut();
        let m = m.get_or_insert_with(Matcher::new);
        // 我的扩展 is found by what is listed under it, too.
        let plugins = plugins::first_found(&text).is_some();
        pages.filter_map(|p| p.found(&q, m).or((plugins && p == PageId::PluginsInstalled).then_some("")).map(|note| (p, note))).collect()
    })
}

/// The page an entry lands on. `asked` is the page the entry names; with none, the entry means 设置: its first page, or
/// the page shown when the window already shows one of that side. `None`: the page shown
/// stays.
fn landing(open: Option<PageId>, asked: Option<PageId>) -> Option<PageId> {
    let first = || first_of(Side::Settings);
    let wanted = match (asked, open) {
        (Some(id), _) => Some(if listed(id) { id } else { first() }),
        (None, Some(shown)) if shown.side() == Some(Side::Settings) => None,
        (None, _) => Some(first()),
    };
    wanted.filter(|id| Some(*id) != open)
}

struct Opening;

impl Opening {
    fn enter() -> Opening {
        OPENING.with(|o| o.set(true));
        Opening
    }
}

impl Drop for Opening {
    fn drop(&mut self) {
        OPENING.with(|o| o.set(false));
    }
}

fn monitor_of(hwnd: HWND) -> Option<(RECT, u32)> {
    // SAFETY: plain queries; the structure is sized and outlives the call.
    unsafe {
        let m = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        if !GetMonitorInfoW(m, &mut mi).as_bool() {
            return None;
        }
        Some((mi.rcWork, GetDpiForWindow(hwnd).max(96)))
    }
}

/// Whether a background is dark: its luminance below the middle.
fn is_dark(c: Rgb) -> bool {
    299 * u32::from(c.0) + 587 * u32::from(c.1) + 114 * u32::from(c.2) < 128_000
}

/// The frame the system draws around the window follows the palette: dark when the background is dark and high contrast
/// is off. R1: the bit is the one the app resolved in `theme.rs` and handed over ([`palette_changed`]). This file reads
/// no system state.
pub(crate) fn set_frame(hwnd: HWND) {
    let Some(p) = PALETTE.with(|p| p.get()) else { return };
    let dark = BOOL::from(is_dark(p.background) && !HIGH_CONTRAST.with(|h| h.get()));
    // SAFETY: a documented attribute of our own window, from a local value.
    unsafe {
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, &dark as *const _ as *const _, std::mem::size_of::<BOOL>() as u32);
    }
}

/// Where the window's picture goes: around the middle of the launcher's place, as a large panel, at `size` (logical units),
/// kept whole inside the work area; with no such place, in the middle of that.
fn placed(look: &Look, size: (f32, f32)) -> RECT {
    let scale = |v: f32| (v * look.dpi as f32 / 96.0).round() as i32;
    let work = look.work;
    let (work_w, work_h) = (work.right - work.left, work.bottom - work.top);
    let (w, h) = (scale(size.0).min(work_w), scale(size.1).min(work_h));
    let over = look.over.unwrap_or(POINT { x: work.left + work_w / 2, y: work.top + work_h / 2 });
    let x = (over.x - w / 2).clamp(work.left, work.right - w);
    let y = (over.y - h / 2).clamp(work.top, work.bottom - h);
    RECT { left: x, top: y, right: x + w, bottom: y + h }
}

/// The part of the window that is drawn, on the screen, and the unseen frame around it by which it is sized: how far
/// the window's own rectangle reaches past the picture on each side.
pub(crate) fn picture_of(hwnd: HWND) -> Option<(RECT, RECT)> {
    let (mut whole, mut client, mut at) = (RECT::default(), RECT::default(), POINT::default());
    // SAFETY: plain queries of our own window into locals.
    unsafe {
        GetWindowRect(hwnd, &mut whole).ok()?;
        GetClientRect(hwnd, &mut client).ok()?;
        ClientToScreen(hwnd, &mut at).as_bool().then_some(())?;
    }
    let picture = RECT { left: at.x, top: at.y, right: at.x + client.right, bottom: at.y + client.bottom };
    let frame = RECT { left: picture.left - whole.left, top: picture.top - whole.top, right: whole.right - picture.right, bottom: whole.bottom - picture.bottom };
    Some((picture, frame))
}

/// Where the window's picture goes when it opens: where [`placed`] says, at the size the person last left it.
fn place_of(look: &Look) -> RECT {
    placed(look, SIZE.with(|s| s.get()).unwrap_or(ft_ui::centre::DEFAULT_SIZE))
}

/// Puts the window's picture on `to`.
pub(crate) fn put(hwnd: HWND, to: RECT) {
    // Twice at most: a move onto a monitor with another scale makes the system size the window itself, with another
    // frame, and the second call, now on that monitor, gives it the size asked for.
    for _ in 0..2 {
        let Some((_, f)) = picture_of(hwnd) else { return };
        // SAFETY: moving our own window, neither shown nor activated by it.
        let _ = unsafe {
            SetWindowPos(hwnd, None, to.left - f.left, to.top - f.top, to.right - to.left + f.left + f.right, to.bottom - to.top + f.top + f.bottom, SWP_NOZORDER | SWP_NOACTIVATE)
        };
        if picture_of(hwnd).is_some_and(|(picture, _)| picture == to) {
            break;
        }
    }
}

/// The system's own animation of the window coming up and going, off while the window takes the input window's place or
/// gives it back: it would fade what is to look like one window.
fn system_fades(hwnd: HWND, fades: bool) {
    let off = BOOL::from(!fades);
    // SAFETY: a documented attribute of our own window, from a local value.
    unsafe {
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_TRANSITIONS_FORCEDISABLED, std::ptr::from_ref(&off).cast(), std::mem::size_of::<BOOL>() as u32);
    }
}

/// A frame of the way is on the screen: the window moves on, or is there.
fn step() {
    let (Some(mut way), Some(hwnd)) = (WAY.with(|w| w.get()), hwnd()) else { return };
    let now = Instant::now();
    way.begin(now);
    if way.over(now) {
        arrive();
    } else {
        WAY.with(|w| w.set(Some(way)));
        // The window's edges move at once, what is drawn in it a frame later: growing, it is drawn as large as it will be
        // by then, or that frame would show nothing along the edges. What reaches past them is not seen.
        let soon = way.at(now + grow::AHEAD);
        AHEAD.with(|a| a.set((!way.back).then_some((soon.right - soon.left, soon.bottom - soon.top))));
        let step = Step::of(hwnd);
        put(hwnd, way.at(now));
        AHEAD.with(|a| a.set(None));
        draw_now(hwnd);
        if step.again() {
            tell(Told::Ui(Event::Frame));
        }
    }
}

/// Draws the window at the size it has just been given, in the same refresh of the screen: a frame late, its edges would
/// show nothing.
fn draw_now(hwnd: HWND) {
    // SAFETY: painting our own window now.
    unsafe {
        let _ = RedrawWindow(Some(hwnd), None, None, RDW_INVALIDATE | RDW_UPDATENOW);
    }
}

/// Ends the way at once: the window is at its own place, or gone with the input window in its place.
fn arrive() {
    let (Some(way), Some(hwnd)) = (WAY.with(|w| w.get()), hwnd()) else { return };
    if way.back {
        gone_back();
    } else {
        put(hwnd, way.to);
        WAY.with(|w| w.set(None));
        // From here on it is a window as any other: minimised and brought back as the system does.
        system_fades(hwnd, true);
        dirty();
        draw_now(hwnd);
    }
}

/// The way back to where the input window comes up, when the window may take it: it stands on the monitor the input window
/// comes up on, neither maximised nor minimised, and the system animates.
fn way_back() -> Option<grow::Way> {
    let hwnd = hwnd()?;
    let row = HOOKS.with(|h| h.get()).and_then(|h| (h.row)())?;
    let (picture, _) = picture_of(hwnd)?;
    // SAFETY: plain queries of our own window and of a rectangle.
    let plain = unsafe { !IsIconic(hwnd).as_bool() && !IsZoomed(hwnd).as_bool() && MonitorFromRect(&row, MONITOR_DEFAULTTONEAREST) == MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
    (plain && grow::wanted()).then(|| match WAY.with(|w| w.get()) {
        Some(way) => way.left(row, Instant::now()),
        None => grow::Way::back(picture, row),
    })
}

/// The window goes and the input window comes up in its place. The input window hands the foreground back later to the
/// window it takes it from now, which is to be the one that had it before, never this one: so this one gives it up
/// first. When it can, it stays in sight until the input window lies over it, or the screen would show neither between.
fn gone_back() {
    let stays = hwnd().filter(|h| {
        WAY.with(|w| w.get()).is_some() && gives_front(*h)
    });
    if stays.is_none() {
        hide_now();
    }
    let opens = OPENS.with(|o| o.borrow_mut().take());
    if let Some(hooks) = HOOKS.with(|h| h.get()) {
        (hooks.back)();
    }
    if let Some((id, input)) = opens {
        plugins::act(plugins::PluginsAct::Open(id, input));
    }
    if let Some(hwnd) = stays {
        hide_now();
        // SAFETY: our own window, hidden, out of the topmost ones again.
        let _ = unsafe { SetWindowPos(hwnd, Some(HWND_NOTOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) };
    }
}

/// Gives the foreground to the window the system would give it to were this one hidden, the next below, and keeps this
/// one in sight above it. False when there is none or it does not take it.
fn gives_front(hwnd: HWND) -> bool {
    let mut below = hwnd;
    let next = loop {
        // SAFETY: a plain query; a window gone meanwhile ends the walk.
        match unsafe { GetWindow(below, GW_HWNDNEXT) } {
            Ok(w) if !w.is_invalid() => below = w,
            _ => return false,
        }
        if takes_front(below) {
            break below;
        }
    };
    // SAFETY: our own window's order, and the foreground this thread holds.
    unsafe {
        let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        let given = SetForegroundWindow(next).as_bool() && GetForegroundWindow() == next;
        if !given {
            let _ = SetWindowPos(hwnd, Some(HWND_NOTOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        }
        given
    }
}

/// Whether the person can see `w` and work in it: shown, not minimised, not on another desktop, and one that takes the
/// foreground.
fn takes_front(w: HWND) -> bool {
    let mut cloaked = 0u32;
    // SAFETY: plain queries; the attribute is a u32, as its page gives.
    unsafe {
        IsWindowVisible(w).as_bool()
            && !IsIconic(w).as_bool()
            && IsWindowEnabled(w).as_bool()
            && GetWindowLongPtrW(w, GWL_EXSTYLE) as u32 & WS_EX_NOACTIVATE.0 == 0
            && DwmGetWindowAttribute(w, DWMWA_CLOAKED, std::ptr::from_mut(&mut cloaked).cast(), 4).is_ok()
            && cloaked == 0
    }
}

/// Remembers the size the person leaves the window at, unless it is maximised or minimised now.
fn keep_size(hwnd: HWND) {
    // SAFETY: plain queries of our own window.
    let (dpi, plain) = unsafe { (GetDpiForWindow(hwnd).max(96), !IsIconic(hwnd).as_bool() && !IsZoomed(hwnd).as_bool()) };
    if let (true, Some((r, _))) = (plain, picture_of(hwnd)) {
        let logical = |v: i32| v as f32 * 96.0 / dpi as f32;
        SIZE.with(|s| s.set(Some((logical(r.right - r.left), logical(r.bottom - r.top)))));
    }
}

/// Opens the window, or brings the open one forward, while `entry`'s window holds the foreground. `page` is the page
/// the entry names ([`landing`]). `opened` runs once the window holds the foreground and the focus. A first open that
/// does not come up hides its window again.
pub fn open(entry: Entry, page: Option<PageId>, look: Look, hooks: Hooks, opened: impl FnOnce()) -> Started {
    let refused = Started::Failed(ft_actions_core::action::Failure::Refused);
    let Some(hwnd) = hwnd() else {
        log("centre: asked for before its window was made");
        return refused;
    };
    let (launcher, checked) = match entry {
        Entry::Action { launcher } => (launcher, true),
        // The tray's 设置 (04's REQ-411) and a notice: the input window is hidden already, so there is no foreground
        // precondition and no check after.
        Entry::Tray { launcher } | Entry::Notice { launcher } => (launcher, false),
    };
    // SAFETY: a plain query.
    if checked && unsafe { GetForegroundWindow() } != launcher {
        return Started::WentElsewhere;
    }
    let _opening = Opening::enter();
    account::opened();
    LOST.with(|l| l.set(Lost::Nothing));
    HOOKS.with(|h| h.set(Some(hooks)));
    PALETTE.with(|p| p.set(Some(look.palette)));
    let was_open = is_open();
    // An input window that shows goes for this one, so the way back leads to it, though this one was open before.
    let from_input = checked || look.from.is_some();
    FROM_INPUT.with(|f| f.set(from_input || (was_open && f.get())));
    let mut grows = false;
    if was_open {
        // Asked for again on its way out: it turns round.
        if let Some(way) = WAY.with(|w| w.get()).filter(|w| w.back) {
            WAY.with(|w| w.set(Some(way.turned(Instant::now()))));
        }
        // A page whose typed field refuses the switch (REQ-404, REQ-405) keeps the window on it.
        if let Some(id) = landing(shown_page(), page) {
            switch_to(id);
        }
        if from_input {
            TRAIL.with(|t| t.borrow_mut().clear());
        }
    } else {
        let Some(now) = (hooks.current)() else { return refused };
        begin(now, landing(None, page).unwrap_or(PageId::Launcher));
        // Left maximised, it opens so again. SAFETY: a plain query.
        if !unsafe { IsZoomed(hwnd) }.as_bool() {
            let to = place_of(&look);
            let way = look.from.filter(|_| grow::wanted()).map(|from| grow::Way::out(from, to));
            grows = way.is_some();
            WAY.with(|w| w.set(way));
            put(hwnd, way.map_or(to, |w| w.from));
        }
        if let Some(h) = CENTRE.with(|c| c.borrow().clone()) {
            h.set_still(!grow::wanted());
            h.comes_up();
        }
    }
    set_frame(hwnd);
    if !was_open {
        running::windows(true);
    }
    OPEN.with(|o| o.set(true));
    crate::app::pictures_again();
    // SAFETY: showing, restoring and activating our own window.
    unsafe {
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        } else if !was_open {
            system_fades(hwnd, !grows);
            let _ = ShowWindow(hwnd, SW_SHOW);
        }
        let _ = SetForegroundWindow(hwnd);
        if !was_open {
            let _ = SetFocus(Some(hwnd));
        }
    }
    dirty();
    if grows {
        // Its first frame lies under the input window, which is on top of every window, before that one goes.
        // SAFETY: painting our own window now.
        unsafe {
            let _ = UpdateWindow(hwnd);
        }
    }
    if !checked {
        return Started::Up;
    }
    let lost = || LOST.with(|l| l.get());
    if let Err(s) = check(hwnd, hwnd, lost()) {
        if !was_open {
            hide_now();
        }
        return s;
    }
    opened();
    match check(hwnd, hwnd, lost()) {
        Ok(()) => Started::Up,
        Err(s) => {
            // What was lost is read before the window goes.
            let ended = after_hide(s, lost());
            if !was_open {
                hide_now();
            }
            ended
        }
    }
}

/// A new opening of the window: nothing of the last one is left, and page `id` shows `now`.
fn begin(now: Current, id: PageId) {
    CLOSE_WAITS.with(|c| c.set(false));
    BACK.with(|b| b.set(false));
    OPENS.with(|o| *o.borrow_mut() = None);
    TRAIL.with(|t| t.borrow_mut().clear());
    boxed();
    SEARCHED.with(|s| s.borrow_mut().clear());
    REFUSED.with(|r| r.borrow_mut().clear());
    pending(|p| *p = Pending::default());
    APPEARANCE_REFUSED.with(|r| r.set(false));
    MORE_REFUSED.with(|r| r.set(false));
    LAST_CUSTOM.with(|l| {
        l.set(match appearance_now().map(|a| a.accent) {
            Some(ft_prefs_core::prefs::Accent::Custom(c)) => Some(c.into()),
            _ => None,
        })
    });
    if !enter_page(id, now.clone(), None) {
        let _ = enter_page(PageId::Launcher, now, None);
    }
    // The showing itself draws: this page, not what was last drawn.
    SCENE.with(|s| *s.borrow_mut() = None);
}

/// Page `id` becomes the page shown, with the values as they stand: each page is read again on entering it
/// (REQ-410). `visit` is the one it comes back to, from the page of a plug-in on it. False, with the page shown before left as it is, when the app has nothing to show for `id` now.
fn enter_page(id: PageId, now: Current, visit: Option<u32>) -> bool {
    let general = general_now();
    let appearance = appearance_now();
    let hotkeys = hotkeys_now();
    let quiet = quiet_now();
    let files = files_now();
    let shots = shots_now();
    let ready = match id {
        PageId::General => general.is_some(),
        PageId::Appearance => appearance.is_some(),
        PageId::Hotkeys => hotkeys.is_some(),
        PageId::Quiet => quiet.is_some(),
        PageId::Files => files.is_some(),
        PageId::Shots => shots.is_some(),
        PageId::Commands => commands::installed(),
        PageId::Launcher | PageId::Account => true,
        PageId::Screenshot => screenshot::installed(),
        PageId::Running => running::installed(),
        PageId::Guide => hotkeys.is_some(),
        PageId::Apps => apps::installed() && plugins::installed(),
        PageId::PluginStore | PageId::PluginPage | PageId::PluginsInstalled => plugins::create(id, visit.is_some()),
        PageId::Clipboard | PageId::Engines | PageId::ActionSettings | PageId::Data | PageId::About => more::create(id),
    };
    if !ready {
        log("settings: a page could not be shown");
        return false;
    }
    // What the page left held goes with it: the 程序文件名 box's text (Q11 a), the 应用与动作 page's rows and check.
    if !more::is_more(id) {
        more::forget();
    }
    if !plugins::is_plugins(id) {
        plugins::leave();
    }
    commands::dispose();
    // The store and the pages with the column each have a box of their own.
    if PAGE.with(|p| p.replace(id)).is_store() != id.is_store() {
        SEARCHED.with(|s| s.borrow_mut().clear());
    }
    boxed();
    VISIT.with(|v| {
        v.set(visit.unwrap_or_else(|| VISITS.with(|n| {
            n.set(n.get().wrapping_add(1));
            n.get()
        })))
    });
    FOCUS.with(|f| f.set(None));
    FOLDED.with(|f| f.set(false));
    SHOWN.with(|s| *s.borrow_mut() = Some(now.clone()));
    SHOWN_GENERAL.with(|s| *s.borrow_mut() = general);
    SHOWN_APPEARANCE.with(|s| s.set(appearance));
    SHOWN_HOTKEYS.with(|s| s.set(hotkeys));
    SHOWN_QUIET.with(|s| *s.borrow_mut() = quiet);
    SHOWN_FILES.with(|s| *s.borrow_mut() = files);
    SHOWN_SHOTS.with(|s| *s.borrow_mut() = shots);
    let _ = APPEARANCE_TYPED.with(appearance::TypedEdit::take);
    HOTKEY_SAID.with(|s| *s.borrow_mut() = None);
    hotkeys::refuse(None);
    match id {
        PageId::General => general::enter(),
        PageId::Launcher => launcher::enter(&now.launcher),
        PageId::Appearance => {
            if let Some(a) = appearance {
                appearance::enter(&a);
            }
        }
        PageId::Screenshot | PageId::Guide => screenshot::enter(),
        PageId::Quiet => quiet::enter(),
        PageId::Files => {
            files::enter();
            if let Some(hooks) = FILES.with(|f| f.get()) {
                (hooks.look)();
            }
        }
        PageId::Shots => {
            shots::enter();
            if let Some(hooks) = SHOTS.with(|s| s.get()) {
                (hooks.look)();
            }
        }
        PageId::Commands => {
            command_hotkeys::enter();
            commands::enter();
        }
        PageId::Hotkeys
        | PageId::Clipboard
        | PageId::Engines
        | PageId::ActionSettings
        | PageId::Data
        | PageId::About
        | PageId::PluginStore
        | PageId::PluginPage
        | PageId::PluginsInstalled => {}
        PageId::Account => account::enter(),
        PageId::Apps => apps::enter(),
        PageId::Running => running::enter(),
    }
    if id != PageId::Running {
        running::leave();
    }
    watch(STATUS_TIMER, running::EVERY_MS, id == PageId::Running);
    if on_hotkeys(id) {
        hotkeys_retry();
    }
    watch(RUNNING_TIMER, RUNNING_EVERY_MS, id == PageId::PluginsInstalled);
    measure_no_more();
    guide_watch(id == PageId::Guide);
    if id == PageId::Guide {
        guide_look();
    }
    true
}

/// Whose own settings are to open, if the person stays with it.
fn own_watch() {
    let waits = plugins::own_wanted().filter(|_| shows(PageId::PluginsInstalled));
    if OWN_WAITS.with(|o| o.replace(waits.clone())) != waits {
        watch(OWN_TIMER, OWN_MS, waits.is_some());
    }
}

/// What was found in the store waits for its pictures, from the last change of it on.
fn found_watch() {
    let waits = plugins::found_wanted();
    if FOUND_WAITS.with(|f| f.replace(waits.clone())) != waits {
        watch(FOUND_TIMER, FOUND_MS, waits.is_some());
    }
}

/// Nothing opens any more for having been looked at.
fn own_forget() {
    OWN_WAITS.with(|o| o.borrow_mut().take());
    watch(OWN_TIMER, OWN_MS, false);
}

/// The keys pressed next are for the setting of a plug-in that asked ([`plugins::recorded`]).
pub(super) fn own_record() {
    hotkeys_arm(OWN_KEYS);
}

/// The timer that has 快速设置 looked at again, on while the page shows.
fn guide_watch(on: bool) {
    watch(GUIDE_TIMER, guide::EVERY_MS, on);
}

fn watch(timer: usize, every_ms: u32, on: bool) {
    let Some(hwnd) = hwnd() else { return };
    // SAFETY: a timer of our own window, answered in its procedure; ending one that is not on does nothing.
    unsafe {
        if on {
            SetTimer(Some(hwnd), timer, every_ms, None);
        } else {
            let _ = KillTimer(Some(hwnd), timer);
        }
    }
}

/// Finds out what 动画帧率 costs as it is now ([`cost`]).
fn measure(rate: ft_prefs_core::prefs::FrameRate) {
    cost::begin(rate);
    watch(COST_TIMER, cost::EVERY_MS, cost::is_under_way());
    dirty();
}

fn measure_no_more() {
    cost::stop();
    watch(COST_TIMER, cost::EVERY_MS, false);
}

fn guide_look() {
    if !shows(PageId::Guide) {
        return;
    }
    if let Some(look) = GUIDE.with(|g| g.get()) {
        look();
    }
    SHOWN_HOTKEYS.with(|s| s.set(hotkeys_now().or(s.get())));
    screenshot::pull();
    dirty();
}

/// Shows page `id`, once the waiting changes ran with no refusal and none waits. Otherwise the page shown stays.
fn switch_to(id: PageId) {
    if shown_page() == Some(id) || !listed(id) || (shows(PageId::Screenshot) && !screenshot::commit()) {
        return;
    }
    REFUSED.with(|r| r.borrow_mut().clear());
    APPEARANCE_REFUSED.with(|r| r.set(!appearance_commit_typed()));
    MORE_REFUSED.with(|r| r.set(!more::commit_typed()));
    pending(|p| p.left());
    run_hub();
    if !is_open() {
        return;
    }
    let (Some(now), false, true) = (current(), refusal_shown(), pending(|p| p.is_empty())) else { return };
    cancel_recording("page switch");
    SEEK.with(|s| *s.borrow_mut() = None);
    let from = (PAGE.with(|p| p.get()), VISIT.with(|v| v.get()));
    let came = TRAIL.with(|t| t.borrow().last().copied()).filter(|(up, _)| *up == id && from.0 == PageId::PluginPage);
    if enter_page(id, now, came.map(|(_, visit)| visit)) {
        TRAIL.with(|t| {
            let mut trail = t.borrow_mut();
            trail.retain(|(p, _)| p.depth() < id.depth());
            if from.0.depth() < id.depth() {
                trail.push(from);
            }
        });
    }
}

/// The window goes from the screen, and nothing of this opening is left: text typed and not committed is dropped,
/// with one log line; a recording ends.
fn hide_now() {
    if !OPEN.with(|o| o.replace(false)) {
        return;
    }
    let typed = APPEARANCE_TYPED.with(appearance::TypedEdit::take).base().is_some();
    let left = names_left(&pending(std::mem::take).fields(), typed);
    if !left.is_empty() {
        log(&format!("settings: not committed at close: {left}"));
    }
    LAST_CUSTOM.with(|c| c.set(None));
    SHOWN.with(|s| *s.borrow_mut() = None);
    // The 应用与动作 page lets go of its rows, names and pending work before any later refresh could reach it.
    commands::dispose();
    row_icons::forget();
    if let Some(h) = CENTRE.with(|c| c.borrow().clone()) {
        h.drop_icons();
    }
    more::forget();
    plugins::leave();
    apps::leave();
    running::leave();
    watch(STATUS_TIMER, running::EVERY_MS, false);
    guide_watch(false);
    measure_no_more();
    own_forget();
    watch(RUNNING_TIMER, RUNNING_EVERY_MS, false);
    // Sketch 3.2: the window's going ends a recording, on every path.
    if end_hotkeys_page() {
        log("settings: recording ended (window closed)");
    }
    TOLD.with(|q| q.borrow_mut().clear());
    SCENE.with(|s| *s.borrow_mut() = None);
    FOCUS.with(|f| f.set(None));
    sync_input_method();
    if let Some(hwnd) = hwnd() {
        // On its way, the window has a size that is not its own; the one that is was kept before it left.
        let way = WAY.with(|w| w.take());
        if way.is_none() {
            keep_size(hwnd);
        }
        system_fades(hwnd, way.is_none());
        // SAFETY: hiding our own window.
        unsafe {
            let _ = ShowWindow(hwnd, SW_HIDE);
        }
    }
    running::windows(false);
    crate::app::pictures_again();
}

/// The window while it shows (PR 9's confirms are owned by it).
pub fn open_window() -> Option<HWND> {
    window()
}

/// PR 9's pages refresh once the message in hand is done: the app's state is then whole.
pub fn post_more_refresh() {
    if let Some(hwnd) = window() {
        // SAFETY: posting to our own window.
        let _ = unsafe { PostMessageW(Some(hwnd), WM_CENTRE_MORE, WPARAM(0), LPARAM(0)) };
    }
}

/// The input window is in use: it is what the hotkey brings up from now on, though this window is still open.
pub fn input_used() {
    RETURNS.with(|r| r.set(false));
}

/// The hotkey was pressed with another program in front: the window is there again as it was left, if it was in use last
/// and is only covered. One that was closed or minimised was put away. Whether it is in front now.
pub fn come_back() -> bool {
    let Some(hwnd) = window().filter(|_| RETURNS.with(|r| r.get()) && WAY.with(|w| w.get()).is_none()) else { return false };
    // SAFETY: activating our own window, and a plain query.
    takes_front(hwnd) && unsafe { SetForegroundWindow(hwnd).as_bool() && GetForegroundWindow() == hwnd }
}

/// The window, while it shows.
pub fn holds(hwnd: HWND) -> bool {
    !hwnd.is_invalid() && window() == Some(hwnd)
}

/// [`holds`] once the window is up: false for the whole of an open (D9). Reads cells, never borrows.
pub fn is_other(hwnd: HWND) -> bool {
    !OPENING.with(|o| o.get()) && holds(hwnd)
}

/// The palette changed: the frame follows, and the window draws in the new colours. `high_contrast` is the app's
/// resolved bit (R1).
pub fn palette_changed(p: Palette, high_contrast: bool) {
    HIGH_CONTRAST.with(|h| h.set(high_contrast));
    PALETTE.with(|c| c.set(Some(p)));
    if let Some(hwnd) = hwnd() {
        set_frame(hwnd);
    }
    dirty();
}

/// The interface is in another language (04's REQ-442): the page shown is too. What is typed, chosen or recorded stays;
/// what was said of an earlier step is not said again.
pub fn language_changed() {
    HOTKEY_SAID.with(|s| *s.borrow_mut() = None);
    hotkeys::refuse(None);
    general::language_changed();
    launcher::language_changed();
    appearance::say("");
    appearance::say_picture("");
    quiet::language_changed();
    files::language_changed();
    shots::language_changed();
    command_hotkeys::language_changed();
    commands::language_changed();
    screenshot::language_changed();
    apps::language_changed();
    running::language_changed();
    plugins::language_changed();
    more::language_changed();
    dirty();
}

/// At exit: the window goes. Text typed and not committed is dropped, with one log line.
pub fn close_exit() {
    hide_now();
}

/// `--no-ime` (test builds of the launcher): the window gets no input method, so a test's typed letters reach a
/// field as typed.
pub fn detach_input_method() {
    DETACH_IME.with(|d| d.set(true));
    sync_input_method();
}

/// The window has no input method while a field records (an input method would take the keys before the recorder
/// sees them, as it would have in the field of the old window) and under `--no-ime`; at every other time it has the
/// system's.
fn sync_input_method() {
    let off = DETACH_IME.with(|d| d.get()) || swallowing();
    let Some(hwnd) = hwnd() else { return };
    if IME_OFF.with(|i| i.replace(off)) == off {
        return;
    }
    // SAFETY: our own window, on the thread that created it.
    unsafe {
        if off {
            ImmAssociateContext(hwnd, HIMC::default());
        } else {
            let _ = ImmAssociateContextEx(hwnd, HIMC::default(), IACE_DEFAULT);
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------
// The hooks, and what the app publishes.

/// Installs what 快速设置 asks for to look again; from then on the window lists the page.
pub fn install_guide(look: fn()) {
    GUIDE.with(|g| g.set(Some(look)));
}

/// Where the sign-in is kept, and how the program names itself to the site. Called once, before the window is made.
pub fn install_account(data_dir: &std::path::Path, user_agent: String) {
    account::install(data_dir, user_agent);
}

/// The account as plug-ins use it (04's REQ-451): how it stands for one, whose it is, the person's leave, the passes, and the
/// sign-in. On the window's thread.
pub use account::{allow as allow_account, forbid as forbid_account, lend as lend_account, name as account_name, on_change as on_account_change, sign_in_asked, stands as account_stands, Leave as AccountLeave};

/// Installs what 应用 signs in and connects with; from then on the window lists it. Called once, before the window is made.
pub fn install_apps(apps: crate::composio::Apps) {
    apps::install(apps);
}

/// 应用, if it is shown, says how the service of plug-in `id` is connected.
pub fn show_app(id: &str) {
    if shows(PageId::Apps) {
        apps::show(id);
        dirty();
    }
}

/// 我的扩展, if it is shown, has plug-in `id` chosen.
pub fn show_installed(id: &str) {
    if shows(PageId::PluginsInstalled) {
        plugins::choose_installed(id);
        dirty();
    }
}

/// 关于, if it is shown, has the record of this crash open and in sight (REQ-456).
pub fn show_crash(crash: &ft_common::crash::Crash) {
    if shows(PageId::About) {
        seek(Some(Sought::Row(more::open_crash(crash))));
    }
}

/// 应用与动作, if it is shown, lists what has a hotkey (REQ-417).
pub fn show_command_hotkeys() {
    if shows(PageId::Commands) {
        commands::show_hotkeys();
        dirty();
    }
}

/// Installs the 常规 page's hooks; from then on the window lists 常规. Called once, before the message loop.
pub fn install_general(hooks: GeneralHooks) {
    GENERAL.with(|g| g.set(Some(hooks)));
}

fn general_now() -> Option<GeneralNow> {
    GENERAL.with(|g| g.get()).and_then(|h| (h.current)())
}

/// Installs the 应用与动作 page's hooks; from then on the window lists 应用与动作. Called once, before the message loop.
pub fn install_commands(hooks: CommandsHooks) {
    commands::install(hooks);
}

/// Installs what the shell is asked for to get an entry's icon. Called once, before the message loop.
pub fn install_row_icons(source: row_icons::Source) {
    row_icons::install(source);
}

/// The app's command data changed (04's REQ-424): the 应用与动作 page shows it, if it is shown.
pub fn commands_changed() {
    row_icons::changed();
    commands::changed();
    if shows(PageId::Commands) {
        dirty();
    }
}

/// Installs the 插件 pages' hooks; from then on the window lists 商店 and 我的扩展. Called once, before the message loop.
pub fn install_plugins(hooks: plugins::PluginsHooks) {
    plugins::install(hooks);
}

/// The store's state changed (an index or a package came back, the switch moved): a 插件 page shows it, if one is
/// shown, and 常规's switch follows.
pub fn plugins_changed() {
    apps::plugins_changed();
    let Some(page) = shown_page() else { return };
    if plugins::is_plugins(page) {
        plugins::refresh();
        dirty();
    } else if page == PageId::Screenshot {
        screenshot::pull();
        dirty();
    } else if page == PageId::General {
        general::refresh();
        dirty();
    } else if matches!(page, PageId::Guide | PageId::Apps) {
        dirty();
    }
}

/// Installs the 搜索文件 page's hooks; from then on the window lists 搜索文件. Called once, before the message loop.
pub fn install_files(hooks: FilesHooks) {
    FILES.with(|f| f.set(Some(hooks)));
}

fn files_now() -> Option<FilesNow> {
    FILES.with(|f| f.get()).and_then(|h| (h.current)())
}

/// The file search is another way than the 搜索文件 page shows, if it is shown.
pub fn files_changed() {
    if shows(PageId::Files) {
        if let Some(now) = files_now() {
            SHOWN_FILES.with(|f| *f.borrow_mut() = Some(now));
        }
        dirty();
    }
}

fn files_event(event: &Event) {
    let Some((hooks, now)) = FILES.with(|f| f.get()).zip(SHOWN_FILES.with(|f| f.borrow().clone())) else { return };
    match files::said(event, &now) {
        files::FilesSaid::Nothing => dirty(),
        files::FilesSaid::Edit(edit) => files_edit(hooks, edit),
        files::FilesSaid::Rebuild => (hooks.rebuild)(),
        files::FilesSaid::Preview(on) => {
            (hooks.preview)(on);
            files_changed();
        }
        files::FilesSaid::Previewer => {
            (hooks.previewer)();
            files_changed();
        }
        files::FilesSaid::Pick(list) => {
            let Some(owner) = window() else { return };
            let Some(path) = crate::dialogs::pick_folder(owner, files::text::PICK.s()) else { return };
            // It may be another way than before the dialog.
            let Some(now) = files_now().filter(|_| shows(PageId::Files)) else { return };
            match files::picked(list, path, &now) {
                Ok(path) => files_edit(hooks, FilesEdit::Add(list, path)),
                Err(why) => {
                    files::say(Some(list), why);
                    dirty();
                }
            }
        }
    }
}

fn files_edit(hooks: FilesHooks, edit: FilesEdit) {
    let list = edit.list();
    let made = (hooks.apply)(edit.clone());
    if let (Ok(()), Some(now)) = (&made, files_now()) {
        files::done(&edit, &now);
    }
    files::say(list, made.err().unwrap_or_default());
    files_changed();
}

/// Installs the 搜索截图与录屏 page's hooks; from then on the window lists it. Called once, before the message loop.
pub fn install_shots(hooks: ShotsHooks) {
    SHOTS.with(|s| s.set(Some(hooks)));
}

/// How the screenshot search is now, for its page and the 数据 page.
pub(crate) fn shots_now() -> Option<ShotsNow> {
    SHOTS.with(|s| s.get()).and_then(|h| (h.current)())
}

/// The screenshot search is another way than its page shows, if it is shown.
pub fn shots_changed() {
    if shows(PageId::Shots) {
        if let Some(now) = shots_now() {
            SHOWN_SHOTS.with(|s| *s.borrow_mut() = Some(now));
        }
        dirty();
    }
}

fn shots_event(event: &Event) {
    let Some((hooks, now)) = SHOTS.with(|s| s.get()).zip(SHOWN_SHOTS.with(|s| s.borrow().clone())) else { return };
    match shots::said(event, &now) {
        shots::ShotsSaid::Nothing => dirty(),
        shots::ShotsSaid::Edit(edit) => shots_edit(hooks, edit),
        shots::ShotsSaid::ReadAgain => (hooks.read_again)(),
        shots::ShotsSaid::Pick => {
            let Some(owner) = window() else { return };
            let Some(path) = crate::dialogs::pick_folder(owner, files::text::PICK.s()) else { return };
            // It may be another way than before the dialog.
            let Some(now) = shots_now().filter(|_| shows(PageId::Shots)) else { return };
            match shots::picked(path, &now.choice) {
                Ok(path) => shots_edit(hooks, ShotsEdit::Add(path)),
                Err(why) => {
                    shots::say(true, why);
                    dirty();
                }
            }
        }
    }
}

fn shots_edit(hooks: ShotsHooks, edit: ShotsEdit) {
    let made = (hooks.apply)(edit.clone());
    if let (Ok(()), Some(now)) = (&made, shots_now()) {
        shots::done(&edit, &now.choice);
    }
    shots::say(edit.on_list(), made.err().unwrap_or_default());
    shots_changed();
}

/// Installs the 免打扰 page's hooks; from then on the window lists 免打扰. Called once, before the message loop.
pub fn install_quiet(hooks: QuietHooks) {
    QUIET.with(|q| q.set(Some(hooks)));
}

fn quiet_now() -> Option<QuietNow> {
    QUIET.with(|q| q.get()).and_then(|h| (h.current)())
}

/// The adds the 免打扰 page sent to the hub since start (`quiet_commits` in the test state).
pub fn quiet_commits() -> u64 {
    QUIET_COMMITS.with(|c| c.get())
}

/// Installs the 快捷键 page's hooks; from then on the window lists 快捷键. Called once, before the message loop.
pub fn install_hotkeys(hooks: HotkeysHooks) {
    HOTKEYS.with(|h| h.set(Some(hooks)));
}

/// Installs the 快捷键 page's command block hooks (PR 8). Called once, before the message loop.
pub fn install_command_hotkeys(hooks: command_hotkeys::CommandHooks) {
    command_hotkeys::install(hooks);
}

/// Installs the 外观 page's hooks; from then on the window lists 外观. Called once, before the message loop.
pub fn install_appearance(hooks: AppearanceHooks) {
    APPEARANCE.with(|a| a.set(Some(hooks)));
}

fn appearance_now() -> Option<AppearanceNow> {
    APPEARANCE.with(|a| a.get()).and_then(|h| (h.current)())
}

/// Whether a page with the command hotkeys shows now: the app publishes their rows to it after each event (REQ-419's
/// marks).
pub fn shows_hotkeys() -> bool {
    shown_page().is_some_and(shows_commands)
}

// ---------------------------------------------------------------------------------------------------------------
// 快捷键.

/// The app's publish of the command rows after any change of one (an edit, a hand edit, a retry, a target that went
/// or came back): the page shows them; one being recorded keeps its prompt.
pub fn command_hotkeys_changed(lines: Vec<command_hotkeys::CommandLine>) {
    if command_hotkeys::shown_rows_are(&lines) {
        return;
    }
    command_hotkeys::set_shown(lines);
    if shows_hotkeys() {
        dirty();
    }
}

/// The command rows taken from the app now and shown, if the app answers (it does not while its state is in use).
fn command_hotkeys_pull() {
    if let Some(lines) = command_hotkeys::hooks().and_then(|h| (h.current)()) {
        command_hotkeys_changed(lines);
    }
}

fn hotkeys_now() -> Option<HotkeysNow> {
    HOTKEYS.with(|h| h.get()).and_then(|h| (h.current)())
}

/// The app's publish after any change of a hotkey row (a recording, 恢复默认, a hand edit, a retry): the page shows
/// `now`; a field being recorded keeps its prompt.
pub fn hotkeys_changed(now: &HotkeysNow) {
    screenshot::pull();
    // G2-1: the command rows as they stand, with every change of the fixed rows (a recovery, a retry, a reconcile, a
    // change that freed or took a value); the recorder's view of what is held is the shown rows.
    command_hotkeys_pull();
    // PR 6 (B12): a row that has just become Lost shows its own line, never an older refusal said for that slot.
    let before = SHOWN_HOTKEYS.with(|s| s.get());
    for slot in Slot::ALL {
        let lost = |n: &HotkeysNow| n.row(slot).status == ft_prefs_core::table::Status::Unavailable(ft_prefs_core::table::Why::Lost);
        if lost(now) && !before.as_ref().is_some_and(lost) {
            hotkeys_say(slot, None);
        }
    }
    SHOWN_HOTKEYS.with(|s| s.set(Some(*now)));
    dirty();
}

/// The slot's line says `text`, or nothing, until the next recording of that slot or a page switch.
fn hotkeys_say(slot: Slot, text: Option<String>) {
    HOTKEY_SAID.with(|said| {
        let mut said = said.borrow_mut();
        match text {
            Some(t) => *said = Some((slot, t)),
            None => {
                if said.as_ref().is_some_and(|(s, _)| *s == slot) {
                    *said = None;
                }
            }
        }
    });
}

/// A hand edit changed a row (`adopt` saw `Adopted::Held`, V2): a recording ends first, with no key state read
/// (`Input::Edited` with `IN_HAND`: the key message in hand, if any, is consumed; what follows drains while a modifier
/// is held), with `settings: recording ended (hotkeys changed by the file)`; then the page shows `now` as
/// [`hotkeys_changed`] does.
pub fn hotkeys_edited(now: &HotkeysNow) {
    let in_hand = IN_HAND.with(|i| i.get());
    let mut rec = RECORDING.with(|r| r.get());
    if rec.slot.is_some() && rec.recorder.step(ft_prefs_core::recorder::Input::Edited { in_hand }) == ft_prefs_core::recorder::Step::Cancelled {
        log("settings: recording ended (hotkeys changed by the file)");
    }
    if !rec.recorder.swallowing() {
        rec.slot = None;
    }
    RECORDING.with(|r| r.set(rec));
    // G2-2: a 新增 waiting for its combination ends with the hand edit; a later chord adds nothing without a new 新增.
    if command_hotkeys::pending().is_some() {
        command_hotkeys::set_pending(None);
        hotkeys_say(Slot::Command(Binding::NEW), None);
        command_say(general::text::FILE_CHANGED.s());
    }
    hotkeys_changed(now);
}

/// The app loop's call after `GetMessageW`, before the mailboxes are drained: `IN_HAND` says whether `msg` is a key
/// message [`pre_translate`] would hand to the recorder, so a hand edit applied in that drain consumes it (V2).
pub fn key_retrieved(msg: &MSG) {
    let key = matches!(msg.message, WM_KEYDOWN | WM_SYSKEYDOWN | WM_KEYUP | WM_SYSKEYUP);
    IN_HAND.with(|i| i.set(key && holds(msg.hwnd) && swallowing()));
}

/// Whether a hotkey field is recording (it shows the prompt): the launcher's WM_HOTKEY, once checked against the
/// table, then goes to [`hotkey_pressed`]. Not the same as [`swallowing`]: after a result the key-ups still drain.
pub fn recording() -> bool {
    let rec = RECORDING.with(|r| r.get());
    rec.slot.is_some() && rec.recorder.recording()
}

/// Whether key messages still go to the recorder: recording, or draining the key-ups after a result. While this
/// holds, the app's own message loop runs, the window's key messages pass [`pre_translate`], and GPUI sees none.
pub fn swallowing() -> bool {
    let rec = RECORDING.with(|r| r.get());
    rec.slot.is_some() && rec.recorder.swallowing()
}

/// WM_HOTKEY while a field records, after `on_hotkey` checked its id and combination against the table: the
/// combination is that field's result (a combination this program holds). With a modifier, the key messages that
/// follow drain until its modifiers are let go (V1). `false` if nothing records.
pub fn hotkey_pressed(hk: ft_common::summon::Hotkey) -> bool {
    if !recording() {
        return false;
    }
    let _ = recorder_step(ft_prefs_core::recorder::Input::Hotkey(hk));
    dirty();
    true
}

thread_local! {
    /// REQ-414: the keys the field got last are a tap of the Win key ([`hotkeys::win_alone`]).
    static WIN_ALONE: Cell<bool> = const { Cell::new(false) };
}

/// One input to the recorder of the field being recorded, and what its step means for the page: `Some(true)`
/// swallowed, `Some(false)` the recording ended and the key is an ordinary one again (Tab), `None` passed on as if
/// the recorder were not there.
fn recorder_step(input: ft_prefs_core::recorder::Input) -> Option<bool> {
    use ft_prefs_core::recorder::Step;
    let mut rec = RECORDING.with(|r| r.get());
    let slot = rec.slot?;
    let step = rec.recorder.step(input);
    if !rec.recorder.swallowing() {
        rec.slot = None;
    }
    // Written back before anything below can reach the recorder again (the hub's drains, a hand edit).
    RECORDING.with(|r| r.set(rec));
    match step {
        Step::Pass => None,
        Step::Swallow => Some(true),
        Step::Armed => {
            hotkeys_say(slot, None);
            Some(true)
        }
        Step::Leave => {
            log("settings: recording ended (tab)");
            command_add_ended(slot);
            Some(false)
        }
        Step::Cancelled => {
            log("settings: recording ended (esc)");
            command_add_ended(slot);
            // Esc clears the line (K-408's third step).
            hotkeys_say(slot, None);
            Some(true)
        }
        Step::Refused(r) => {
            let text = hotkeys::refused_text(slot, r, WIN_ALONE.with(|w| w.get()));
            log(&format!("settings: recording refused: {text}"));
            hotkeys_say(slot, Some(text));
            Some(true)
        }
        Step::Recorded(hk) => {
            hotkeys_apply(HotkeysEdit::Record(slot, hk));
            Some(true)
        }
    }
}

/// A click, Space or Enter on `slot`'s field: it records, or starts the attempt over. The app's own loop takes the
/// thread's messages from here on, so the keys reach the recorder.
fn hotkeys_arm(slot: Slot) {
    // Another field was recording: that recording ends first, and with it a 新增 waiting for its combination, so
    // that what is recorded next is never added to the target chosen for it (REQ-417).
    if RECORDING.with(|r| r.get()).slot.is_some_and(|s| s != slot) {
        cancel_recording("another field");
    }
    if slot == Slot::Command(Binding::NEW) && command_hotkeys::pending().is_none() {
        // No command chosen: nothing to record for.
        return;
    }
    let mut recorder = ft_prefs_core::recorder::Recorder::OFF;
    let _ = recorder.step(ft_prefs_core::recorder::Input::Arm);
    RECORDING.with(|r| r.set(hotkeys::Recording { slot: Some(slot), recorder }));
    WIN_ALONE.with(|w| w.set(false));
    hotkeys_say(slot, None);
    if let Some(ask) = OWN_LOOP.with(|o| o.get()) {
        ask();
    }
}

/// The window's key messages while a field records, in the app's own loop before they are dispatched, through
/// `hotkeys::recorder_input` (the message's own modifier state, and `ours` from [`hotkeys_now`] read at this message,
/// T1; `IN_HAND` cleared). True when the message is not to be dispatched. A key the recorder gives back as its
/// recording ends (Tab, or a key a drain passes on) is posted again: GPUI's loop then takes it as any key.
pub fn pre_translate(msg: &MSG) -> bool {
    if !holds(msg.hwnd) || !matches!(msg.message, WM_KEYDOWN | WM_SYSKEYDOWN | WM_KEYUP | WM_SYSKEYUP) {
        return false;
    }
    IN_HAND.with(|i| i.set(false));
    if !swallowing() {
        return false;
    }
    let down = matches!(msg.message, WM_KEYDOWN | WM_SYSKEYDOWN);
    WIN_ALONE.with(|w| w.set(hotkeys::win_alone(w.get(), msg.wParam.0, down)));
    if msg.wParam.0 == usize::from(crate::wintap::MASK) {
        // Ours, to keep Start closed: no key of the person's.
        return true;
    }
    let holds_now = |hk| hotkeys_now().is_some_and(|n| n.holds(hk));
    let Some(input) = crate::hotkeys::recorder_input(msg, holds_now) else { return false };
    let answer = recorder_step(input);
    dirty();
    match answer {
        Some(true) => true,
        _ if !swallowing() && down => {
            // SAFETY: posting to our own window the message it was sent.
            let _ = unsafe { PostMessageW(Some(msg.hwnd), msg.message, msg.wParam, msg.lParam) };
            true
        }
        _ => false,
    }
}

/// The page with the command hotkeys says `text`.
fn command_say(text: &str) {
    if shows_hotkeys() {
        command_hotkeys::say(text);
    }
}

/// A recording of `slot` ended with no result: a 新增 waiting for its hotkey ends with it, and nothing is added.
fn command_add_ended(slot: Slot) {
    if slot == Slot::Command(Binding::NEW) && command_hotkeys::pending().is_some() {
        command_hotkeys::set_pending(None);
        hotkeys_say(slot, None);
        command_say("");
    }
}

/// Anything done on a page with the command hotkeys but what the recorder takes ends a recording, as the focus leaving a
/// field does (REQ-414), and with it what was said of the last one.
fn command_recording_ends(event: &Event) {
    if matches!(event, Event::Click(_) | Event::Choose(..) | Event::Select(..) | Event::Press(..) | Event::Menu { .. } | Event::Focus(_) | Event::Dropped(_)) {
        cancel_recording("focus lost");
        HOTKEY_SAID.with(|s| *s.borrow_mut() = None);
        command_say("");
    }
}

/// A menu at `at`, in physical pixels of the window; the entry chosen. The page is drawn as it stands first.
pub(super) fn popup(entries: &[crate::dialogs::MenuEntry], at: (i32, i32)) -> Option<usize> {
    let owner = window()?;
    let mut at = POINT { x: at.0, y: at.1 };
    // SAFETY: a plain conversion of a local by our own window.
    let _ = unsafe { ClientToScreen(owner, &mut at) };
    dirty();
    match crate::dialogs::track_menu_entries(owner, entries, at) {
        crate::dialogs::MenuResult::Chosen(i) => Some(i),
        crate::dialogs::MenuResult::Dismissed | crate::dialogs::MenuResult::ForegroundRefused => None,
    }
}

/// A new hotkey for `pick` is recorded from now on, unless there are as many as there can be.
pub(super) fn command_record(pick: command_hotkeys::Pick) {
    if command_hotkeys::shown_count() >= ft_prefs_core::prefs::COMMAND_HOTKEY_CAP {
        return command_say(&command_hotkeys::text::full());
    }
    command_hotkeys::set_pending(Some(pick));
    hotkeys_arm(Slot::Command(Binding::NEW));
}

/// The 应用与动作 page shows `chosen` now: a hotkey being recorded for another command, one that is gone, is so no longer.
pub(super) fn command_recording_stays_with(chosen: Option<&ft_launcher_core::catalog::EntryKey>) {
    let Some(Slot::Command(b)) = RECORDING.with(|r| r.get()).slot else { return };
    let of = if b == Binding::NEW { command_hotkeys::pending().map(|p| p.key) } else { command_hotkeys::shown_command(b).map(|c| c.target_key) };
    if of.as_ref() != chosen {
        cancel_recording("another command shows");
    }
}

/// Another hotkey is recorded in the place of `b`'s.
pub(super) fn command_record_over(b: Binding) {
    hotkeys_arm(Slot::Command(b));
}

/// One edit of the command hotkeys (REQ-417); whether it was made. What was done shows by itself; why it was not is said.
pub(super) fn command_edit(edit: command_hotkeys::CommandEdit) -> bool {
    let Some(hooks) = command_hotkeys::hooks() else { return false };
    match (hooks.apply)(edit) {
        command_hotkeys::CommandDone::Done { said, .. } => {
            log(&format!("settings: {said}"));
            true
        }
        command_hotkeys::CommandDone::Refused(reason) | command_hotkeys::CommandDone::Dropped(reason) => {
            log(&format!("settings: command hotkey change not made: {reason}"));
            command_say(&reason);
            false
        }
    }
}

/// 新增's recorded hotkey (REQ-417): the app registers it and saves the list with the new row.
/// A refusal keeps the field recording, as PR 5's refused recording does, with the reason on its line.
fn command_add(hk: ft_common::summon::Hotkey) {
    let slot = Slot::Command(Binding::NEW);
    let (Some(hooks), Some(pick)) = (command_hotkeys::hooks(), command_hotkeys::pending()) else { return };
    match (hooks.apply)(command_hotkeys::CommandEdit::Add(pick.key, hk)) {
        command_hotkeys::CommandDone::Done { said, .. } => {
            command_hotkeys::set_pending(None);
            hotkeys_say(slot, None);
            log(&format!("settings: {said}"));
        }
        // G2-2: a dropped add ends the 新增, with no rearm.
        command_hotkeys::CommandDone::Dropped(reason) => {
            command_hotkeys::set_pending(None);
            hotkeys_say(slot, None);
            log(&format!("settings: command hotkey not added: {reason}"));
            command_say(&reason);
        }
        command_hotkeys::CommandDone::Refused(reason) => {
            rearm(slot);
            log(&format!("settings: command hotkey change not made: {reason}"));
            hotkeys_say(slot, Some(reason));
        }
    }
}

/// Q1 (a): a refused recording keeps `slot`'s field recording.
fn rearm(slot: Slot) {
    RECORDING.with(|r| {
        let mut rec = r.get();
        if rec.slot.is_none() || rec.slot == Some(slot) {
            rec.slot = Some(slot);
            rec.recorder.rearm();
            r.set(rec);
        }
    });
}

/// Hands a recorded combination or 恢复默认 to the app and shows the answer. A refused recording keeps the field
/// recording (`Recorder::rearm`); a refused 恢复默认 shows its reason and arms nothing. `Dropped` shows
/// `general::text::FILE_CHANGED` on the slot's line and arms nothing (W3). The match names every case, with no
/// wildcard.
fn hotkeys_apply(edit: HotkeysEdit) {
    // PR 8: the 新增 row's recording adds a row.
    if let HotkeysEdit::Record(OWN_KEYS, hk) = edit {
        return plugins::recorded(hk, hotkeys_now().is_some_and(|n| n.holds(hk)));
    }
    if let HotkeysEdit::Record(Slot::Plugin(i), hk) = edit {
        return screenshot::record(i, hk);
    }
    if let HotkeysEdit::Record(Slot::Command(Binding::NEW), hk) = edit {
        return command_add(hk);
    }
    let Some(hooks) = HOTKEYS.with(|h| h.get()) else { return };
    let slot = match edit {
        HotkeysEdit::Record(slot, _) | HotkeysEdit::Default(slot) => slot,
    };
    let Some(shown) = SHOWN_HOTKEYS.with(|s| s.get()).or_else(hotkeys_now) else { return };
    let done = (hooks.apply)(edit, shown.row(slot).stored);
    let (now, said, again) = match &done {
        HotkeysDone::Applied(now) | HotkeysDone::Same(now) => (now, None, false),
        // Q1 (a): a refused recording keeps the field recording; a refused 恢复默认 arms nothing (R16).
        HotkeysDone::Refused { reason, now } => (now, Some(reason.clone()), matches!(edit, HotkeysEdit::Record(..))),
        // W3: a Record dropped under a hand edit is no refusal; nothing is armed.
        HotkeysDone::Dropped(now) => (now, Some(general::text::FILE_CHANGED.to_string()), false),
    };
    if again {
        rearm(slot);
    }
    if let Some(text) = &said {
        log(&format!("settings: 快捷键 change not made: {text}"));
    }
    hotkeys_say(slot, said);
    hotkeys_changed(now);
}

/// One of the page's switches: what it is to be, from what the page shows. A refusal goes on its row.
fn hotkeys_switch(to: impl FnOnce(&HotkeysNow) -> HotkeysSwitch) {
    let (Some(hooks), Some(shown)) = (HOTKEYS.with(|h| h.get()), SHOWN_HOTKEYS.with(|s| s.get())) else { return };
    let edit = to(&shown);
    match (hooks.switch)(edit) {
        Ok(now) => {
            hotkeys::refuse(None);
            hotkeys_say(Slot::Summon, None);
            hotkeys_changed(&now);
        }
        Err(reason) => {
            hotkeys::refuse(Some((edit.row(), reason)));
            dirty();
        }
    }
}

/// Page entry, or the window active again on the page: rows the system refused are tried again.
fn hotkeys_retry() {
    let Some(hooks) = HOTKEYS.with(|h| h.get()) else { return };
    if let Some(now) = (hooks.retry)() {
        hotkeys_changed(&now);
    }
}

/// Recording ends without a word (a click elsewhere, a deactivation, a page switch, a close).
fn cancel_recording(why: &str) {
    let mut rec = RECORDING.with(|r| r.get());
    if rec.slot.is_none() {
        return;
    }
    if rec.recorder.step(ft_prefs_core::recorder::Input::Cancel) == ft_prefs_core::recorder::Step::Cancelled {
        log(&format!("settings: recording ended ({why})"));
    }
    let ended = rec.slot;
    rec.slot = None;
    RECORDING.with(|r| r.set(rec));
    if let Some(slot) = ended {
        command_add_ended(slot);
    }
}

/// The window is going (fix 1, R7): the recording ends, and the 快捷键 page's state is cleared, so nothing of a page
/// that no longer shows routes a key or WM_HOTKEY or names a field. True if a recording ended.
fn end_hotkeys_page() -> bool {
    let mut rec = RECORDING.with(|r| r.replace(hotkeys::Recording { slot: None, recorder: ft_prefs_core::recorder::Recorder::OFF }));
    let ended = rec.slot.is_some() && rec.recorder.step(ft_prefs_core::recorder::Input::Cancel) == ft_prefs_core::recorder::Step::Cancelled;
    IN_HAND.with(|i| i.set(false));
    SHOWN_HOTKEYS.with(|s| s.set(None));
    HOTKEY_SAID.with(|s| *s.borrow_mut() = None);
    command_hotkeys::forget();
    ended
}

// ---------------------------------------------------------------------------------------------------------------
// 外观.

/// The app's publish after any accepted change of what 外观 shows (an edit, a hand edit of `preferences.json`, a
/// change of the system's mode or high contrast): the page shows `now`. A refresh never overwrites typed text: the
/// field changes only while nothing is typed (R18, as PR 2's `changed`).
pub fn appearance_changed(now: &AppearanceNow) {
    SHOWN_APPEARANCE.with(|s| s.set(Some(*now)));
    if !is_open() {
        return;
    }
    // R12: a stored custom colour is this opening's last custom colour too.
    if let ft_prefs_core::prefs::Accent::Custom(c) = now.accent {
        LAST_CUSTOM.with(|l| l.set(Some(c.into())));
    }
    if shows(PageId::Appearance) {
        appearance::refresh(now, APPEARANCE_TYPED.with(|t| t.get()).base().is_some());
    }
    dirty();
}

/// Hands one edit to the app, made on `base`, and shows the answer: the values as they stand after it, and on the
/// reason line why nothing was written. A custom colour applied becomes [`LAST_CUSTOM`]. The stored pair after it when
/// it was applied, `None` otherwise.
fn appearance_apply(edit: AppearanceEdit, base: appearance::Stored) -> Option<appearance::Stored> {
    let hooks = APPEARANCE.with(|a| a.get())?;
    let done = (hooks.apply)(edit, base);
    let (now, line) = match &done {
        AppearanceDone::Applied(now) => (now, None),
        AppearanceDone::Stale(now) => (now, Some(general::text::FILE_CHANGED.to_string())),
        AppearanceDone::Refused { reason, now } => (now, Some(reason.clone())),
    };
    let applied = match &done {
        AppearanceDone::Applied(now) => Some(now.stored()),
        _ => None,
    };
    if let (Some(_), AppearanceEdit::Accent(ft_prefs_core::prefs::Accent::Custom(c))) = (applied, edit) {
        LAST_CUSTOM.with(|l| l.set(Some(c.into())));
    }
    appearance_changed(now);
    if shows(PageId::Appearance) {
        match &line {
            Some(text) => {
                log(&format!("settings: 外观 edit not written: {text}"));
                appearance::say(text);
            }
            // The reason line speaks for the colour: a colour applied clears it, a theme leaves it.
            None if matches!(edit, AppearanceEdit::Accent(_)) => appearance::say(""),
            None if matches!(edit, AppearanceEdit::Look(_)) => appearance::say_picture(""),
            None => {}
        }
        if let (Some(_), AppearanceEdit::Frames(rate)) = (applied, edit) {
            measure(rate);
        }
    }
    applied
}

/// Ends the field's typed edit and decides its commit ([`appearance::commit`]), then shows a refusal or a kept colour;
/// the decision, or `None` when 外观 is not shown (the edit still ends). A refusal (REQ-405) saves nothing: the field
/// shows the value in effect and the reason line says why (R11, as PR 2's field); no user text is logged. A colour
/// equal to the shown one, on the values the text was typed on, leaves the preset (or the custom colour) and clears
/// the line. An `Apply` is left to the caller.
fn appearance_typed_decision() -> Option<appearance::Commit> {
    let on_page = shows(PageId::Appearance);
    let text = if on_page { appearance::typed() } else { String::new() };
    let shown = SHOWN_APPEARANCE.with(|s| s.get()).or_else(appearance_now);
    let decision = APPEARANCE_TYPED.with(|t| appearance::commit(t, &text, shown.as_ref()));
    if !on_page {
        return None;
    }
    match &decision {
        appearance::Commit::Refuse(reason) => {
            log("settings: 自定义颜色 refused: not a colour");
            if let Some(now) = shown {
                appearance::refresh(&now, false);
            }
            appearance::say(reason);
        }
        appearance::Commit::Keep => {
            if let Some(now) = shown {
                appearance::refresh(&now, false);
            }
            appearance::say("");
        }
        appearance::Commit::Nothing | appearance::Commit::Apply(..) => {}
    }
    Some(decision)
}

/// The field's typed text, at Enter, when it loses the focus, at a page switch, 选择颜色… and close; nothing when no
/// text was typed (R12). Another colour than the shown one becomes `Custom` and [`LAST_CUSTOM`]; at a close or a page
/// switch a refusal sets [`APPEARANCE_REFUSED`]. True when nothing was refused.
fn appearance_commit_typed() -> bool {
    let Some(decision) = appearance_typed_decision() else { return true };
    match decision {
        appearance::Commit::Refuse(_) => false,
        appearance::Commit::Nothing | appearance::Commit::Keep => true,
        appearance::Commit::Apply(c, base) => {
            let _ = appearance_apply(AppearanceEdit::Accent(ft_prefs_core::prefs::Accent::Custom(c)), base);
            true
        }
    }
}

/// The commit made when the field lost the focus: the typed text it was marked for, if it is still marked. A control
/// that acted first (an option chosen, a page switch) took the text already.
fn appearance_commit_left() {
    if APPEARANCE_TYPED.with(|t| t.get().is_left()) {
        let _ = appearance_commit_typed();
    }
}

/// An option chosen in 主题模式 or 主题色 (`edit`, worked out against `shown`, the values shown when it was chosen). The
/// field's typed text goes first; [`appearance::choose`] decides the rest: a refusal holds the choice (the options show
/// the values in effect again beside the reason, the next choice goes through), a typed colour not applied stops it
/// with its reason shown, and an edit equal to the value then stored is skipped. Each apply shows its own answer.
fn appearance_choose(edit: AppearanceEdit, shown: AppearanceNow) {
    let Some(decision) = appearance_typed_decision() else { return };
    let last = LAST_CUSTOM.with(|l| l.get()).map(Into::into);
    let _ = appearance::choose(decision, edit, shown.stored(), last, &mut appearance_apply);
}

/// Esc in the field: with typed text, the text goes and the field shows the colour in effect; the reason line stays
/// (R11, as PR 2's `revert`). Without typed text, nothing.
fn appearance_revert() {
    let typed = APPEARANCE_TYPED.with(appearance::TypedEdit::take);
    if typed.base().is_none() || !shows(PageId::Appearance) {
        return;
    }
    if let Some(now) = SHOWN_APPEARANCE.with(|s| s.get()).or_else(appearance_now) {
        appearance::refresh(&now, false);
    }
}

/// 选择颜色…: the colour dialog over this window, starting at the colour the field shows; OK commits the colour picked
/// against the values shown when the dialog opened. Only a change of the stored theme or accent meanwhile makes the
/// answer stale (R13); a change of the system's mode or of high contrast does not.
fn appearance_pick() {
    // Text typed and not yet committed goes first, as at a page switch.
    if !appearance_commit_typed() {
        return;
    }
    let Some(owner) = window() else { return };
    if !shows(PageId::Appearance) {
        return;
    }
    let Some(opened) = SHOWN_APPEARANCE.with(|s| s.get()).or_else(appearance_now) else { return };
    let start = ft_prefs_core::palette::parse_colour_text(&appearance::typed()).unwrap_or_else(|_| opened.accent_use().chosen);
    dirty();
    let Some(c) = crate::dialogs::pick_colour(owner, start.into()) else {
        log("settings: the colour dialog was closed with no colour");
        return;
    };
    if !is_open() {
        return;
    }
    let _ = appearance_apply(AppearanceEdit::Accent(ft_prefs_core::prefs::Accent::Custom(c.into())), opened.stored());
}

/// 选择背景图…, 选择人物…, and 我的图片 while there is none: the file dialog over this window. The picture chosen goes to the app,
/// which answers later: by a refresh of the page, or through [`picture_said`].
fn appearance_pick_picture(of: appearance::Picture) {
    if !appearance_commit_typed() {
        return;
    }
    let Some(owner) = window() else { return };
    // The choice made in the list shows what is in use again while the dialog is up.
    dirty();
    let shows = (ft_common::tr!("图片", "Images"), "*.png;*.jpg;*.jpeg;*.webp;*.gif;*.bmp");
    let Some(path) = crate::dialogs::pick_file(owner, of.title(), shows) else { return };
    appearance_picture(match of {
        appearance::Picture::Background => appearance::PictureAsk::Background(path.into()),
        appearance::Picture::Character => appearance::PictureAsk::Character(path.into()),
    });
}

fn appearance_picture(ask: appearance::PictureAsk) {
    if let Some(hooks) = APPEARANCE.with(|a| a.get()) {
        (hooks.picture)(ask);
    }
}

/// What came of a picture asked for, on the page's line for it; empty clears it. False when the page does not show.
pub fn picture_said(text: &str) -> bool {
    let shown = is_open() && shows(PageId::Appearance);
    if shown {
        appearance::say_picture(text);
        dirty();
    }
    shown
}

// ---------------------------------------------------------------------------------------------------------------
// 免打扰.

/// The 免打扰 page's values after a save or an outside edit (REQ-406): the page keeps the last values it was told, as
/// the 常规 page does, and shows them with the selected name kept if it is still listed. The box's text is left alone.
pub fn quiet_changed(now: &QuietNow) {
    SHOWN_QUIET.with(|q| *q.borrow_mut() = Some(now.clone()));
    if shows(PageId::Quiet) {
        quiet::refresh(now);
        dirty();
    }
}

fn shown_quiet() -> Option<QuietNow> {
    SHOWN_QUIET.with(|q| q.borrow().clone()).or_else(quiet_now)
}

/// One edit of the 免打扰 page through the app's hub, against the values the page showed; the page shows the answer.
/// Returns the answer, or `None` when the hooks or the values are not to be had.
fn quiet_apply(edit: QuietEdit) -> Option<QuietDone> {
    let hooks = QUIET.with(|q| q.get())?;
    let shown = shown_quiet()?;
    let done = (hooks.apply)(edit, &shown);
    let now = match &done {
        QuietDone::Applied(n) | QuietDone::Already(n) | QuietDone::Stale(n) | QuietDone::Refused { now: n, .. } => n.clone(),
    };
    quiet_changed(&now);
    Some(done)
}

/// The page's result line, if the page is shown.
fn quiet_say(text: &str) {
    if shows(PageId::Quiet) {
        if !text.is_empty() {
            log(&format!("settings: 免打扰: {text}"));
        }
        quiet::say(text);
    }
}

/// The same for what an edit did.
fn quiet_did(text: &str) {
    quiet_say(text);
    quiet::did(text);
}

/// What a refused or overtaken edit says; `None` for an applied or already-listed one, whose line the caller writes.
fn quiet_refusal(done: &QuietDone) -> Option<String> {
    match done {
        QuietDone::Applied(_) | QuietDone::Already(_) => None,
        QuietDone::Stale(_) => Some(quiet::text::FILE_CHANGED.to_string()),
        QuietDone::Refused { reason, .. } => Some(reason.clone()),
    }
}

/// 加入 with the box's text (Enter in the box, or 加入 by a click, Space or Enter): `typed`'s check first, whose
/// refusal writes nothing and keeps the text; then one add. The box empties on `Applied` and `Already`.
fn quiet_add_typed() {
    if !shows(PageId::Quiet) {
        return;
    }
    match quiet::typed(&quiet::typed_name()) {
        Err(why) => quiet_say(why),
        Ok(name) => {
            if quiet_add(name) {
                quiet::set_typed("");
            }
        }
    }
}

/// One add sent to the hub, from the box or the menu, and its result line. `true` if the name is listed after it.
fn quiet_add(name: ft_prefs_core::prefs::ProgramName) -> bool {
    QUIET_COMMITS.with(|c| c.set(c.get() + 1));
    let short = name.short();
    let Some(done) = quiet_apply(QuietEdit::Add(name)) else { return false };
    match quiet_refusal(&done) {
        Some(why) => {
            quiet_say(&why);
            false
        }
        None => {
            quiet_did(&if matches!(done, QuietDone::Already(_)) { quiet::text::already(&short) } else { quiet::text::added(&short) });
            true
        }
    }
}

/// 移除 on the selected row.
fn quiet_remove() {
    if !shows(PageId::Quiet) {
        return;
    }
    let Some(name) = quiet::selected() else { return };
    let short = name.short();
    let Some(done) = quiet_apply(QuietEdit::Remove(name)) else { return };
    match quiet_refusal(&done) {
        Some(why) => quiet_say(&why),
        None => quiet_did(&quiet::text::removed(&short)),
    }
}

/// The 全屏免打扰 switch: the other state asked for; the switch moves only with the answer.
fn quiet_fullscreen(on: bool) {
    let Some(done) = quiet_apply(QuietEdit::Fullscreen(on)) else { return };
    quiet_say(&quiet_refusal(&done).unwrap_or_default());
}

/// The pick menu's entries now: the programs with a window, each once, listed ones and FinalTools left out.
fn quiet_menu() -> Vec<ft_prefs_core::prefs::ProgramName> {
    let (Some(hooks), Some(shown)) = (QUIET.with(|q| q.get()), shown_quiet()) else { return Vec::new() };
    quiet::menu((hooks.candidates)(), &shown.list)
}

/// 从当前有窗口的程序中选择…: the menu at the pointer; choosing an entry adds it. An empty menu shows its one line and
/// adds nothing.
fn quiet_pick() {
    let Some(owner) = window() else { return };
    if !shows(PageId::Quiet) {
        return;
    }
    let entries = quiet_menu();
    let mut at = POINT::default();
    // SAFETY: a plain query.
    let _ = unsafe { GetCursorPos(&mut at) };
    dirty();
    if entries.is_empty() {
        empty_pick_menu(owner, at);
        return;
    }
    let labels: Vec<_> = quiet::labels(&entries).into_iter().map(crate::dialogs::MenuEntry::plain).collect();
    let chosen = crate::dialogs::track_menu(owner, &labels, at);
    if !shows(PageId::Quiet) {
        return;
    }
    if let Some(name) = chosen.and_then(|i| entries.get(i).cloned()) {
        let _ = quiet_add(name);
    }
}

/// The pick menu with nothing to offer (8.1): its one row 没有可加入的程序。, disabled, so it cannot be chosen. A plain
/// system menu: the owner-drawn menus of `dialogs` have no disabled item. While it is open the thread is in popup-menu
/// mode, which the tray's and 退出's nested-loop check reads (`app.rs` `gui_thread_in_loop`). It runs under the
/// launcher's modal mark, as every menu and dialog of `dialogs` does: the app's own loop does not start inside it.
fn empty_pick_menu(owner: HWND, at: POINT) {
    let text: Vec<u16> = quiet::text::PICK_NONE.encode_utf16().chain(std::iter::once(0)).collect();
    under_modal(|| {
        // SAFETY: a menu created, shown and destroyed here; the owner is our window; the text outlives the append.
        unsafe {
            let Ok(menu) = CreatePopupMenu() else { return };
            if AppendMenuW(menu, MF_STRING | MF_GRAYED, 1, PCWSTR(text.as_ptr())).is_ok() {
                let _ = SetForegroundWindow(owner);
                let flags = TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_LEFTALIGN | TPM_TOPALIGN;
                let _ = TrackPopupMenuEx(menu, flags.0, at.x, at.y, owner, None);
                let _ = PostMessageW(Some(owner), WM_NULL, WPARAM(0), LPARAM(0));
            }
            let _ = DestroyMenu(menu);
        }
    });
}

/// Runs a menu or dialog this module shows itself under the launcher's modal mark (`dialogs::modal_open`).
fn under_modal<R>(show: impl FnOnce() -> R) -> R {
    crate::dialogs::as_modal(show)
}

// ---------------------------------------------------------------------------------------------------------------
// 常规.

/// The app's publish after any accepted change of what 常规 shows (a click, a hand edit of `preferences.json`, a
/// change the system made): the page shows `now`.
pub fn general_changed(now: &GeneralNow) {
    SHOWN_GENERAL.with(|g| *g.borrow_mut() = Some(now.clone()));
    if shows(PageId::General) {
        general::refresh();
        dirty();
    }
}

/// A click on one of the 常规 page's switches: applied by the app against the values the page showed, after a fresh
/// read of the entry (an entry the system has switched off is refused there with its note, Q6 a), and the page shows
/// the answer.
fn general_click(edit: GeneralEdit) {
    let Some(hooks) = GENERAL.with(|g| g.get()) else { return };
    let shown = SHOWN_GENERAL.with(|g| g.borrow().clone()).or_else(|| (hooks.current)());
    let Some(shown) = shown else { return };
    let done = (hooks.apply)(edit, &shown);
    let (now, line) = match &done {
        GeneralDone::Applied(now) => (now, None),
        GeneralDone::Stale(now) => (now, Some(general::text::FILE_CHANGED.to_string())),
        GeneralDone::Refused { reason, now } => (now, Some(reason.clone())),
    };
    general_changed(now);
    if let Some(text) = line {
        log(&format!("settings: 常规 click refused: {text}"));
        if shows(PageId::General) {
            general::say(&text);
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------
// The hub's queue (输入窗), the close and the page switch.

fn pending<R>(f: impl FnOnce(&mut Pending) -> R) -> R {
    PENDING.with(|p| f(&mut p.borrow_mut()))
}

fn current() -> Option<Current> {
    HOOKS.with(|h| h.get()).and_then(|h| (h.current)())
}

fn run_hub() {
    if let Some(h) = HOOKS.with(|h| h.get()) {
        (h.run)();
    }
}

/// Esc in number field `f`: its typed text goes, and it shows the value in effect unless a change of it still waits.
fn revert(f: LimitField) {
    let reverted = pending(|p| if p.typed.as_ref().is_some_and(|t| t.field == f) { p.revert() } else { None });
    if reverted.is_none() || pending(|p| p.protects(f.field())) {
        return;
    }
    if let (true, Some(now)) = (shows(PageId::Launcher), current()) {
        launcher::show(f.field(), &now.launcher, Reason::Keep);
    }
}

/// The hub's side of the waiting changes: the front change, which stays queued (and its field protected) until
/// [`finish_front`].
pub fn front_change() -> Option<Change> {
    pending(|p| p.front().cloned())
}

/// Pops the front change. The field shows the value in effect, and its reason line the refusal or nothing, only if
/// no text typed since and no later change of it waits.
pub fn finish_front(done: Done) {
    let popped = pending(|p| {
        let field = p.front().map(Change::field)?;
        Some((field, p.pop_front()?))
    });
    let Some((field, may_write)) = popped else { return };
    if !may_write || !shows(PageId::Launcher) {
        return;
    }
    let Some(now) = current() else { return };
    match &done {
        Done::Refused { text, .. } => {
            // REQ-405: the field shows the value in effect and the reason beside it says why.
            launcher::show(field, &now.launcher, Reason::Say(text));
            REFUSED.with(|r| r.borrow_mut().push(field));
        }
        Done::Applied | Done::Unchanged => launcher::show(field, &now.launcher, Reason::Clear),
    }
}

/// Whether a value refused since the close or the page switch was asked still shows its reason: a later commit of
/// the same field, or a change of it from outside, has cleared it otherwise.
fn refusal_shown() -> bool {
    if !is_open() {
        return false;
    }
    let refused = REFUSED.with(|r| r.borrow().clone());
    (shows(PageId::Launcher) && refused.iter().any(|f| launcher::shows_reason(*f))) || APPEARANCE_REFUSED.with(|r| r.get()) || MORE_REFUSED.with(|r| r.get())
}

/// The hub: the waiting changes in order, front first, each resolved over the values in effect when its turn comes.
/// `drain` takes what arrived from outside first; `settings` reads the values in effect (`None` if the app state is
/// in use: the change then stays queued and protected); `apply` makes a value the one in effect and asks its one
/// save. A run inside a run returns at once: the outer run takes the new change at its next turn.
pub fn run_queue(mut drain: impl FnMut(), mut settings: impl FnMut() -> Option<Settings>, mut apply: impl FnMut(Settings)) {
    if RUNNING.with(|r| r.replace(true)) {
        return;
    }
    struct Ran;
    impl Drop for Ran {
        fn drop(&mut self) {
            RUNNING.with(|r| r.set(false));
        }
    }
    let _ran = Ran;
    loop {
        drain();
        let Some(change) = front_change() else { break };
        let Some(now) = settings() else {
            log("settings: a change waits; the app state is in use");
            break;
        };
        let (done, next) = fields::decide(&change, &now);
        if let Some(next) = next {
            apply(next);
        }
        finish_front(done);
    }
    if CLOSE_WAITS.with(|c| c.replace(false)) {
        close_if_done();
    }
    dirty();
}

/// The values in effect changed (a commit, a hand edit): every field with no typed text and no waiting change shows
/// them, and every field whose value changed loses its reason, its typed text kept.
pub fn changed(now: &Current) {
    if !is_open() {
        return;
    }
    let before = SHOWN.with(|s| s.borrow_mut().replace(now.clone()));
    if let (true, Some(before)) = (shows(PageId::Launcher), before) {
        launcher::refresh(&before.launcher, &now.launcher, |f| pending(|p| p.protects(f)));
    }
    dirty();
}

/// A close (the close button, Alt+F4): the typed text becomes a change and the hub runs; a refusal or a change still
/// waiting keeps the window open, with the reason beside the field. A close that comes inside a hub run (a message
/// one of its calls dispatched) is carried out by that run when it ends.
fn close_asked() {
    if shows(PageId::Screenshot) && !screenshot::commit() { return; }
    cancel_recording("close");
    REFUSED.with(|r| r.borrow_mut().clear());
    APPEARANCE_REFUSED.with(|r| r.set(!appearance_commit_typed()));
    MORE_REFUSED.with(|r| r.set(!more::commit_typed()));
    pending(|p| p.left());
    if RUNNING.with(|r| r.get()) {
        CLOSE_WAITS.with(|c| c.set(true));
        return;
    }
    run_hub();
    close_if_done();
}

/// Closes the window unless a refusal shows or a change still waits. On the way back it shrinks to the input window's
/// row first, when it may.
fn close_if_done() {
    if refusal_shown() || !pending(|p| p.is_empty()) {
        return;
    }
    if !BACK.with(|b| b.take()) {
        hide_now();
        return;
    }
    match way_back() {
        Some(way) => {
            // Still growing, it has not the size the person left it at.
            if let (true, Some(hwnd)) = (WAY.with(|w| w.get()).is_none(), hwnd()) {
                keep_size(hwnd);
            }
            WAY.with(|w| w.set(Some(way)));
        }
        None => gone_back(),
    }
}

fn names(fields: &[LauncherField]) -> String {
    fields.iter().map(|f| format!("{f:?}")).collect::<Vec<_>>().join(", ")
}

/// R5: the exit diagnostic's names: the 输入窗 fields left, then `CustomColour` when 自定义颜色 holds typed text.
/// Names only, never the text; empty when nothing is left.
fn names_left(fields: &[LauncherField], custom_typed: bool) -> String {
    let mut out = names(fields);
    if custom_typed {
        if !out.is_empty() {
            out.push_str(", ");
        }
        out.push_str("CustomColour");
    }
    out
}

// ---------------------------------------------------------------------------------------------------------------
// Test seams.

/// Test builds only: the window as the state file says it: whether it shows, the pages it lists, its page, and
/// each line of the page that says something (texts and headings counted apart, so a heading added to a page moves
/// no text's number).
#[cfg(feature = "desktop-tests")]
pub fn test_lines() -> String {
    let esc = |v: &str| v.replace('\\', "\\\\").replace('\t', "\\t").replace('\n', "\\n").replace('\r', "\\r");
    let Some(page) = shown_page() else { return "settings_open\t0\n".to_string() };
    let pages = pages_shown().iter().map(|p| p.title()).collect::<Vec<_>>().join(",");
    let mut out = format!("settings_open\t1\nsettings_pages\t{pages}\nsettings_page\t{}\nsettings_recording\t{}\nsettings_moving\t{}\n", page.title(), u8::from(recording()), u8::from(WAY.with(|w| w.get()).is_some()));
    let (mut texts, mut headings) = (0, 0);
    // What the store and the installed plug-ins are shown with, as the texts they hold.
    let mut items = Vec::new();
    let scene = build_scene();
    for fold in scene.nav.iter().flat_map(|g| &g.pages).filter_map(|p| p.fold.as_ref()) {
        out.push_str(&format!("settings_list_{}\t{}\t{}\n", fold.id, fold.selected.map_or(-1, |r| r as i64), fold.rows.len()));
    }
    for item in kit::plain(scene.items).into_iter().chain(scene.foot) {
        match item {
            Item::Shelf { id, rows, empty } => {
                out.push_str(&format!("settings_list_{id}\t-1\t{}\n", rows.len()));
                if rows.is_empty() {
                    items.extend(empty);
                }
                items.extend(rows.iter().map(|row| kit::text(&row.line)));
            }
            Item::Goods { id, shelves, empty } => {
                let rows: Vec<_> = shelves.iter().flat_map(|s| &s.rows).collect();
                out.push_str(&format!("settings_list_{id}\t-1\t{}\n", rows.len()));
                if rows.is_empty() {
                    items.extend(empty);
                }
                items.extend(rows.iter().map(|row| kit::text(&row.line)));
            }
            Item::Banner(banner) => items.extend([kit::text(&banner.name), kit::note(&banner.line), kit::buttons(banner.button)]),
            Item::Cells(cells) => items.extend(cells.iter().flat_map(|c| [kit::text(&c.text), kit::note(&c.note)])),
            Item::Hero(hero) => items.extend([Item::Heading(hero.name), kit::text(&hero.line), kit::note(&hero.note)]),
            Item::About { blocks, .. } => items.extend(blocks.iter().flat_map(|b| b.lines.iter().map(|l| kit::text(l)))),
            item => items.push(item),
        }
    }
    if let Some(roster) = scene.roster {
        let rows = roster.lines.iter().filter(|l| matches!(l, ft_ui::centre::RosterLine::Row(_))).count();
        out.push_str(&format!("settings_list_{}\t{}\t{rows}\n", roster.id, roster.selected.map_or(-1, |r| r as i64)));
        items.extend(roster.field.into_iter().chain(roster.said));
    }
    match scene.sheet {
        Some(ft_ui::centre::Sheet::Ask { title, note, texts, .. }) => {
            items.extend([Item::Heading(title), kit::note(&note)]);
            items.extend(texts);
        }
        Some(ft_ui::centre::Sheet::Pick { id, title, field, rows, selected, said, .. }) => {
            out.push_str(&format!("settings_list_{id}\t{}\t{}\n", selected.map_or(-1, |r| r as i64), rows.len()));
            items.extend([Item::Heading(title), kit::warn(&said)]);
            items.extend(field);
        }
        _ => {}
    }
    for item in &items {
        match item {
            Item::Text { text, .. } if !text.is_empty() => {
                out.push_str(&format!("settings_text_{texts}\t{}\n", esc(text)));
                texts += 1;
            }
            // The third parties' notices are too long for a state.
            Item::Box { text, .. } if text.len() < 8192 => {
                out.push_str(&format!("settings_text_{texts}\t{}\n", esc(text)));
                texts += 1;
            }
            Item::Heading(text) => {
                out.push_str(&format!("settings_heading_{headings}\t{}\n", esc(text)));
                headings += 1;
            }
            Item::Switch { id, on, .. } => out.push_str(&format!("settings_switch_{id}\t{}\n", u8::from(*on))),
            Item::Choice { id, selected, .. } => out.push_str(&format!("settings_choice_{id}\t{}\n", selected.map_or(-1, |s| s as i64))),
            Item::Field { id, value, .. } => out.push_str(&format!("settings_field_{id}\t{}\n", esc(value))),
            Item::Hotkey { id, text, .. } => out.push_str(&format!("settings_hotkey_{id}\t{}\n", esc(text))),
            Item::List { id, rows, selected, .. } => out.push_str(&format!("settings_list_{id}\t{}\t{}\n", selected.map_or(-1, |s| s as i64), rows.len())),
            Item::Tokens { id, tokens, entering, .. } => out.push_str(&format!("settings_tokens_{id}\t{}\t{}\n", tokens.len(), u8::from(entering.is_some()))),
            _ => {}
        }
    }
    out
}

/// Test builds only: what a test asks of the window.
#[cfg(feature = "desktop-tests")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TestCommand {
    Front,
    Minimize,
    Close,
    Query,
    Page(PageId),
    Unknown,
}

#[cfg(feature = "desktop-tests")]
impl TestCommand {
    /// 1 front, 2 minimize, 3 close, 5 query, 6 page `n` of [`pages_shown`] (in the high word).
    pub fn from_wparam(wp: usize) -> TestCommand {
        match wp & 0xFFFF {
            1 => TestCommand::Front,
            2 => TestCommand::Minimize,
            3 => TestCommand::Close,
            5 => TestCommand::Query,
            6 => pages_shown().get((wp >> 16) & 0xFFFF).map_or(TestCommand::Unknown, |id| TestCommand::Page(*id)),
            _ => TestCommand::Unknown,
        }
    }
}

/// Test builds only: one command to the window; 1 when it was carried out or posted.
#[cfg(feature = "desktop-tests")]
pub fn test_command(c: TestCommand) -> isize {
    if c == TestCommand::Query {
        return 1;
    }
    let Some(hwnd) = window() else { return 0 };
    // SAFETY: posting to, and activating, our own window.
    let done = unsafe {
        match c {
            TestCommand::Front => SetForegroundWindow(hwnd).as_bool(),
            TestCommand::Minimize => PostMessageW(Some(hwnd), WM_SYSCOMMAND, WPARAM(SC_MINIMIZE as usize), LPARAM(0)).is_ok(),
            TestCommand::Close => PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)).is_ok(),
            TestCommand::Page(id) => {
                switch_to(id);
                true
            }
            TestCommand::Query | TestCommand::Unknown => false,
        }
    };
    dirty();
    isize::from(done)
}

/// Test builds only: one control of the page shown acted on as a person would. `action` 0 clicks button, switch or
/// hotkey field `id`; 1 puts `text` in field `id` as typed and presses Enter in it; 2 chooses option or row `row` of
/// `id`; 3 puts `text` in field `id` as typed, uncommitted; 4 is the second thing row `row` of `id` offers
/// ([`Event::Press`]). Posted by the tests, since a confirm step may open.
#[cfg(feature = "desktop-tests")]
pub fn test_act(id: kit::Id, action: u8, row: usize, text: &str) -> bool {
    if !is_open() {
        return false;
    }
    let events = match action {
        0 => vec![Event::Click(id)],
        1 => vec![Event::Typed(id, text.to_string()), Event::Enter(id)],
        2 => vec![Event::Choose(id, row), Event::Select(id, row)],
        3 => vec![Event::Typed(id, text.to_string())],
        4 => vec![Event::Press(id, row)],
        _ => return false,
    };
    for event in events {
        on_told(Told::Ui(event));
    }
    dirty();
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    #[test]
    fn dark_is_read_from_the_background() {
        assert!(is_dark(Rgb(0x20, 0x20, 0x20)));
        assert!(!is_dark(Rgb(0xFF, 0xFF, 0xFF)));
        assert!(!is_dark(Rgb(0xF3, 0xF3, 0xF3)));
        assert!(is_dark(Rgb(0, 0, 0)));
    }

    /// REQ-412: the system's mode changes while the person has chosen the other one here. GPUI turns the frame to the
    /// system's; the palette's stands once the message is done.
    #[test]
    fn the_frame_stays_the_palette_s_when_the_system_s_mode_changes() {
        use windows::core::w;
        use windows::Win32::Graphics::Dwm::DwmGetWindowAttribute;
        fn bar(hwnd: HWND) -> Option<bool> {
            let mut on = BOOL::default();
            // SAFETY: a documented attribute of the test's own window, read into a local of its size.
            unsafe { DwmGetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, &mut on as *mut _ as *mut _, std::mem::size_of::<BOOL>() as u32) }.ok().map(|()| on.as_bool())
        }
        /// What GPUI's own procedure does with the message, for a system gone light.
        unsafe extern "system" fn gone_light(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
            if msg == WM_SETTINGCHANGE {
                let light = BOOL::from(false);
                // SAFETY: a documented attribute of the test's own window, from a local.
                let _ = unsafe { DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, &light as *const _ as *const _, std::mem::size_of::<BOOL>() as u32) };
            }
            // SAFETY: the default procedure, with the message as it came.
            unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
        }
        // SAFETY: a window of a system class, never shown, destroyed below on this thread.
        let hwnd = unsafe { CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), w!("bar"), WS_OVERLAPPEDWINDOW, 0, 0, 100, 100, None, None, None, None) }.expect("a window");
        GPUI_PROC.with(|p| p.set(Some(gone_light)));
        let system = ft_prefs_core::palette::System { dark: false, high_contrast: None, transparency: false };
        let dark = crate::theme::current(ft_prefs_core::prefs::ThemeMode::Dark, ft_prefs_core::prefs::Accent::Preset(ft_prefs_core::prefs::Preset::Blue), system);
        PALETTE.with(|p| p.set(Some(Palette::from(dark))));
        set_frame(hwnd);
        // A system without the attribute has nothing to keep.
        if bar(hwnd) == Some(true) {
            // SAFETY: this module's procedure, called for the test's own window.
            unsafe { centre_proc(hwnd, WM_SETTINGCHANGE, WPARAM(0), LPARAM(0)) };
            assert_eq!(bar(hwnd), Some(true));
        }
        // SAFETY: the window made above.
        unsafe { DestroyWindow(hwnd) }.expect("destroyed");
    }

    #[test]
    fn nothing_is_held_with_no_window() {
        assert!(!holds(HWND(std::ptr::dangling_mut())));
        assert!(!is_other(HWND::default()));
        assert!(front_change().is_none());
        assert!(open_window().is_none());
    }

    #[test]
    fn the_window_s_going_ends_the_recording_and_clears_the_page() {
        use ft_prefs_core::recorder::{Input, Recorder, Step};
        // R7, sketch 3.2: whatever path closed the window, nothing of its page is left.
        let mut recorder = Recorder::OFF;
        assert_eq!(recorder.step(Input::Arm), Step::Armed);
        RECORDING.with(|r| r.set(hotkeys::Recording { slot: Some(Slot::Summon), recorder }));
        IN_HAND.with(|i| i.set(true));
        HOTKEY_SAID.with(|s| *s.borrow_mut() = Some((Slot::Summon, "x".to_string())));
        // Fix 2, S6: the rows shown are set too, so the test fails when their reset is removed.
        let row = ft_prefs_core::table::Row { stored: ft_common::summon::Hotkey::DEFAULT, status: ft_prefs_core::table::Status::Unavailable(ft_prefs_core::table::Why::Taken) };
        SHOWN_HOTKEYS.with(|s| s.set(Some(hotkeys::HotkeysNow::plain(row, row))));
        assert!(recording() && swallowing());
        assert!(end_hotkeys_page(), "the recording ended");
        assert!(!recording() && !swallowing(), "nothing records or swallows after the window is gone");
        assert!(RECORDING.with(|r| r.get()).slot.is_none());
        assert!(!IN_HAND.with(|i| i.get()));
        assert!(SHOWN_HOTKEYS.with(|s| s.get()).is_none());
        assert!(HOTKEY_SAID.with(|s| s.borrow().is_none()));
        assert!(!end_hotkeys_page(), "a second end has nothing to end");
    }

    /// B12 (sketch v4 12.1): a row that has just become Lost shows its own line, never a refusal said earlier for that
    /// slot; the other slot's refusal stays.
    #[test]
    fn a_row_that_becomes_lost_drops_an_earlier_refusal_line() {
        use ft_prefs_core::table::{HotkeyId, Row, Status, Why};
        let k = ft_common::summon::Hotkey::DEFAULT;
        let held = Row { stored: k, status: Status::Registered(HotkeyId::from_message(1).expect("an id")) };
        let lost = Row { stored: k, status: Status::Unavailable(Why::Lost) };
        SHOWN_HOTKEYS.with(|s| s.set(Some(hotkeys::HotkeysNow::plain(held, held))));
        HOTKEY_SAID.with(|s| *s.borrow_mut() = Some((Slot::Summon, "older refusal".to_string())));
        hotkeys_changed(&hotkeys::HotkeysNow::plain(lost, held));
        assert!(HOTKEY_SAID.with(|s| s.borrow().is_none()), "the summon's older refusal is dropped");
        // A row that was already Lost keeps a line said since.
        HOTKEY_SAID.with(|s| *s.borrow_mut() = Some((Slot::Summon, "said since".to_string())));
        hotkeys_changed(&hotkeys::HotkeysNow::plain(lost, held));
        assert!(HOTKEY_SAID.with(|s| s.borrow().as_ref().is_some_and(|(_, t)| t == "said since")));
        // The history's refusal is not the summon's.
        HOTKEY_SAID.with(|s| *s.borrow_mut() = Some((Slot::History, "history's".to_string())));
        SHOWN_HOTKEYS.with(|s| s.set(Some(hotkeys::HotkeysNow::plain(held, held))));
        hotkeys_changed(&hotkeys::HotkeysNow::plain(lost, held));
        assert!(HOTKEY_SAID.with(|s| s.borrow().as_ref().is_some_and(|(slot, _)| *slot == Slot::History)));
        SHOWN_HOTKEYS.with(|s| s.set(None));
        HOTKEY_SAID.with(|s| *s.borrow_mut() = None);
    }

    /// Q11 (a): the commit counter is session-wide; nothing but an add sent to the hub raises it, and with no page
    /// and no hooks nothing is sent.
    #[test]
    fn the_quiet_commit_count_is_raised_only_by_an_add_sent_to_the_hub() {
        let before = quiet_commits();
        quiet_add_typed();
        quiet_remove();
        assert_eq!(quiet_commits(), before, "no page shown: nothing sent");
    }

    #[test]
    fn the_exit_line_names_what_was_left() {
        assert_eq!(names_left(&[], false), "");
        assert_eq!(names_left(&[LauncherField::PinnedLimit], true), "PinnedLimit, CustomColour");
        assert_eq!(names_left(&[], true), "CustomColour");
    }

    static PINNED: AtomicU32 = AtomicU32::new(8);

    thread_local! {
        /// How often the way back to the input window was taken on this test's thread.
        static BACKS: Cell<u32> = const { Cell::new(0) };
    }

    fn test_current() -> Option<Current> {
        Some(Current { launcher: Settings { pinned_limit: PINNED.load(Ordering::SeqCst) as u16, ..Settings::default() } })
    }

    /// The hub as the app runs it, over a value this test holds.
    fn test_run() {
        run_queue(|| {}, || test_current().map(|c| c.launcher), |next| PINNED.store(u32::from(next.pinned_limit), Ordering::SeqCst));
    }

    /// The 插件 pages as a test has them: a store that does not connect (so entering 商店 fetches nothing).
    fn plugins_hooks_for_tests() {
        install_plugins(plugins::PluginsHooks { current: || Some(plugins::PluginsNow { store_allowed: false, ..plugins::tests::now() }), act: |_| unreachable!(), leave: || {} });
    }

    /// The window as a test has it: shown, with no native window behind it, on `page`.
    fn shown_on(page: PageId) {
        plugins_hooks_for_tests();
        HOOKS.with(|h| h.set(Some(Hooks { run: test_run, current: test_current, back: || BACKS.with(|b| b.set(b.get() + 1)), row: || None })));
        OPEN.with(|o| o.set(true));
        FROM_INPUT.with(|f| f.set(true));
        begin(test_current().expect("values"), page);
    }

    fn told(event: Event) {
        on_told(Told::Ui(event));
    }

    fn go(page: PageId) {
        told(Event::Page(page.key()));
    }

    /// The column as a scene has it: each group's name and its pages' titles, and the title of the page selected.
    fn column(scene: &Scene) -> (Vec<(String, Vec<String>)>, Vec<String>) {
        let names = scene.nav.iter().map(|g| (g.name.clone(), g.pages.iter().map(|p| p.label.clone()).collect())).collect();
        (names, scene.nav.iter().flat_map(|g| &g.pages).filter(|p| p.selected).map(|p| p.label.clone()).collect())
    }

    /// With only the 插件 pages' hooks installed, the window lists what needs no other hooks: 输入窗 in 设置, and 商店
    /// and 我的扩展 in 管理中心. The column shows the side of the page shown; a group with no page is not in it.
    #[test]
    fn the_column_lists_the_pages_in_their_groups() {
        std::thread::spawn(|| {
            shown_on(PageId::Launcher);
            let scene = build_scene();
            assert_eq!(column(&scene), (vec![("功能".to_string(), vec!["输入窗".to_string()])], vec!["输入窗".to_string()]));
            assert_eq!((scene.title.as_str(), scene.chip.as_str(), scene.search.as_str()), ("输入窗", "设置", "搜索设置"));
            assert_eq!((scene.home.as_deref(), scene.in_settings), (Some("管理中心"), true));
            assert_eq!(pages_shown(), [PageId::PluginStore, PageId::PluginsInstalled, PageId::Launcher]);
            let before = scene.page;
            go(PageId::PluginsInstalled);
            let scene = build_scene();
            assert_eq!(shown_page(), Some(PageId::PluginsInstalled));
            assert_eq!(column(&scene), (vec![("扩展".to_string(), vec!["商店".to_string(), "我的扩展".to_string()])], vec!["我的扩展".to_string()]));
            assert_eq!((scene.chip.as_str(), scene.home.as_deref(), scene.in_settings), ("管理中心", None, false));
            assert_ne!(scene.page, before, "a new visit begins");
            assert_eq!(first_of(Side::Manage), PageId::PluginStore, "what 管理中心 opens on");
            go(PageId::PluginStore);
            assert_eq!(column(&build_scene()).1, ["商店"]);
            go(PageId::PluginsInstalled);
            // A page that is not listed here keeps the page shown.
            go(PageId::Commands);
            assert_eq!(shown_page(), Some(PageId::PluginsInstalled));
        })
        .join()
        .unwrap();
    }

    /// 14's REQ-1401 and REQ-1429: 搜索文件 is there with its hooks, the computer is looked at when it is entered, and what the
    /// person does reaches the app.
    #[test]
    fn the_file_search_is_chosen_on_its_page() {
        std::thread::spawn(|| {
            use ft_files_core::tier::Tier;
            use ft_launcher_core::settings::{FileRange, FileSearch};
            thread_local! {
                static NOW: RefCell<FilesNow> = RefCell::new(FilesNow { choice: FileSearch::default(), health: crate::files::Health::Off, computer: None, preview: files::PreviewNow { on: true, offer: None, other: None } });
                static REBUILT: Cell<u32> = const { Cell::new(0) };
                static INSTALLS: Cell<u32> = const { Cell::new(0) };
            }
            let preview = |on| NOW.with(|n| n.borrow_mut().preview = files::PreviewNow { on, offer: Some(ft_ui::input_window::preview::Offer::Install), other: None });
            let previewer = || INSTALLS.with(|i| i.set(i.get() + 1));
            let apply = |edit| {
                NOW.with(|n| {
                    let mut n = n.borrow_mut();
                    let next = files::edited(&n.choice, &edit, Tier::Plain).ok_or("不变")?;
                    n.choice = next;
                    Ok(())
                })
            };
            let look = || NOW.with(|n| n.borrow_mut().computer = Some(files::unknown()));
            shown_on(PageId::Launcher);
            go(PageId::Files);
            assert_eq!(shown_page(), Some(PageId::Launcher), "not without its hooks");
            install_files(FilesHooks { current: || Some(NOW.with(|n| n.borrow().clone())), apply, rebuild: || REBUILT.with(|r| r.set(r.get() + 1)), look, preview, previewer });
            go(PageId::Files);
            assert_eq!(build_scene().title, "搜索文件");
            told(Event::Click(files::ID_START));
            assert_eq!(NOW.with(|n| n.borrow().choice.range), FileRange::Unasked, "it is not known yet what is recommended");
            files_changed();
            told(Event::Click(files::ID_START));
            told(Event::Choose(files::ID_TIER, 2));
            assert_eq!(NOW.with(|n| (n.borrow().choice.range, n.borrow().choice.tier)), (FileRange::All, Tier::Drive));
            told(Event::Click(files::ID_PREVIEWER));
            told(Event::Click(files::ID_PREVIEW));
            assert!(!NOW.with(|n| n.borrow().preview.on));
            told(Event::Click(files::ID_PREVIEWER));
            assert_eq!(INSTALLS.with(|i| i.get()), 1, "only once there is a button for it");
            told(Event::Click(files::ID_REBUILD));
            assert_eq!(REBUILT.with(|r| r.get()), 1);
            told(Event::Choose(files::ID_TIER, 2));
            assert!(format!("{:?}", build_scene().items).contains("不变"), "why it was not done");
            // What was added is selected: the list is longer than what shows of it.
            let hooks = FILES.with(|f| f.get()).unwrap();
            let at = || {
                let is = |i: &Item| if let Item::List { rows, selected, .. } = i { Some((selected.as_ref().copied()?, rows.len())) } else { None };
                kit::plain(build_scene().items).iter().find_map(is)
            };
            assert_eq!(at(), None);
            files_edit(hooks, FilesEdit::Add(files::List::Secondary, "素材库".into()));
            let (row, rows) = at().expect("a selected row");
            assert!(row == rows - 1 && rows > 6, "{row} of {rows}");
        })
        .join()
        .unwrap();
    }

    /// REQ-454: 搜索截图与录屏 is there with its hooks, what the person does reaches the app, and the page follows what changes.
    #[test]
    fn the_shot_search_is_set_on_its_page() {
        std::thread::spawn(|| {
            use ft_launcher_core::settings::{ReadPictures, ShotSearch};
            thread_local! {
                static NOW: RefCell<ShotsNow> = RefCell::new(shots::tests::now());
                static AGAIN: Cell<u32> = const { Cell::new(0) };
                static LOOKED: Cell<u32> = const { Cell::new(0) };
            }
            fn choice() -> ShotSearch {
                NOW.with(|n| n.borrow().choice.clone())
            }
            let apply = |edit| {
                NOW.with(|n| {
                    let mut n = n.borrow_mut();
                    n.choice = shots::edited(&n.choice, &edit).ok_or("不变")?;
                    Ok(())
                })
            };
            let texts = || format!("{:?}", build_scene().items);
            shown_on(PageId::Launcher);
            go(PageId::Shots);
            assert_eq!(shown_page(), Some(PageId::Launcher), "not without its hooks");
            install_shots(ShotsHooks { current: || Some(NOW.with(|n| n.borrow().clone())), apply, read_again: || AGAIN.with(|a| a.set(a.get() + 1)), look: || LOOKED.with(|l| l.set(l.get() + 1)) });
            go(PageId::Shots);
            assert_eq!(LOOKED.with(|l| l.get()), 1, "the languages are asked for");
            assert_eq!(build_scene().title, "搜索截图与录屏");
            told(Event::Click(shots::ID_READ));
            assert_eq!(choice().read, ReadPictures::On);
            told(Event::Click(shots::ID_AGAIN));
            assert_eq!(AGAIN.with(|a| a.get()), 1);
            told(Event::Choose(shots::ID_LANGUAGE, 1));
            assert_eq!(choice().language.as_deref(), Some("zh-Hans-CN"));
            told(Event::Choose(shots::ID_LANGUAGE, 1));
            assert!(texts().contains("不变"), "why it was not done");
            // K-469: the state follows the recognition.
            NOW.with(|n| {
                let mut n = n.borrow_mut();
                (n.state, n.read, n.left) = (crate::shots::State::Reading, 41, 7);
            });
            assert!(!texts().contains("已识别 41 张"), "not before it is told");
            shots_changed();
            assert!(texts().contains("已识别 41 张，还剩 7 张"));
            shots_edit(SHOTS.with(|s| s.get()).unwrap(), ShotsEdit::Add(r"D:\素材".into()));
            told(Event::Click(shots::ID_REMOVE));
            assert_eq!(choice().added, [""; 0], "what was added was selected");
            told(Event::Click(shots::ID_ON));
            told(Event::Click(shots::ID_READ));
            assert_eq!((choice().on, choice().read), (false, ReadPictures::On), "nothing else can be changed while it is off");
        })
        .join()
        .unwrap();
    }

    /// The store has a box of its own beside the column; a plug-in's page leads back to it as it was left, and it stays marked
    /// in the column meanwhile.
    #[test]
    fn the_store_has_its_own_box_and_is_come_back_to() {
        std::thread::spawn(|| {
            let entries = vec![plugins::tests::entry("echo", "0.2.0"), plugins::tests::entry("unit", "1.0.0")];
            thread_local!(static ENTRIES: RefCell<Vec<ft_plugin_store::index::Entry>> = const { RefCell::new(Vec::new()) });
            ENTRIES.with(|e| *e.borrow_mut() = entries);
            shown_on(PageId::Launcher);
            let current = || Some(plugins::PluginsNow { store_allowed: false, index: plugins::IndexNow::Ready { entries: ENTRIES.with(|e| e.borrow().clone()).into(), front: Default::default(), age_secs: 1, refresh_failed: None }, ..plugins::tests::now() });
            install_plugins(plugins::PluginsHooks { current, act: |_| unreachable!(), leave: || {} });
            begin(test_current().expect("values"), PageId::PluginsInstalled);
            told(Event::Search("商店".into()));
            told(Event::Enter(SEARCH));
            let store = build_scene();
            assert_eq!((store.chip.as_str(), store.back, store.search.as_str(), store.typed.0.as_str()), ("管理中心", false, "搜索扩展商店", ""));
            told(Event::Search("unit".into()));
            told(Event::Step(1));
            assert_eq!(shown_page(), Some(PageId::PluginStore));
            let found = build_scene();
            assert_ne!(found.page, store.page, "what is found begins at its top");
            told(Event::Select(plugins::ids::STORE_LIST, 0));
            let page = build_scene();
            assert_eq!((shown_page(), page.chip.as_str(), page.back, page.search.as_str(), column(&page).1), (Some(PageId::PluginPage), "搜索结果", true, "", vec!["商店".to_string()]));
            assert!(page.page != store.page && page.page != found.page);
            assert!(page.tabs.is_none() && found.tabs.is_some());
            told(Event::Leave);
            let back = build_scene();
            assert_eq!((back.page, back.typed.0.as_str()), (found.page, "unit"));
            assert_ne!(back.typed.1, page.typed.1, "the box is filled again");
            // The row marked in the column leads back too.
            told(Event::Select(plugins::ids::STORE_LIST, 0));
            go(PageId::PluginStore);
            assert_eq!(build_scene().page, found.page);
            // With the box emptied 发现 shows where it was left; from it a page says so, and one it leads to says from which.
            told(Event::Search(String::new()));
            assert_eq!(build_scene().page, store.page);
            leads_to(plugins::Way::Page("echo".into()));
            let first = build_scene();
            leads_to(plugins::Way::Page("unit".into()));
            let second = build_scene();
            assert_eq!((first.chip.as_str(), second.chip.as_str()), ("发现", "echo tool"));
            assert_ne!(first.page, second.page);
            told(Event::Leave);
            assert_eq!((shown_page(), build_scene().page), (Some(PageId::PluginPage), first.page));
            told(Event::Leave);
            assert_eq!((shown_page(), build_scene().page), (Some(PageId::PluginStore), store.page));
            go(PageId::PluginsInstalled);
            let scene = build_scene();
            assert_eq!((shown_page(), scene.typed.0.as_str()), (Some(PageId::PluginsInstalled), ""));
            assert_ne!(scene.page, store.page, "from the store it is a new visit");
            // From 我的扩展 the page of a plug-in leads back there.
            leads_to(plugins::Way::Page("echo".into()));
            assert_eq!(build_scene().chip, "我的扩展");
            told(Event::Leave);
            assert_eq!((shown_page(), build_scene().page), (Some(PageId::PluginsInstalled), scene.page));
            leads_to(plugins::Way::Store("echo".into()));
            assert_eq!((shown_page(), build_scene().typed.0.as_str()), (Some(PageId::PluginStore), "echo"));
            leads_to(plugins::Way::Manage("echo".into()));
            assert_eq!((shown_page(), TRAIL.with(|t| t.borrow().len())), (Some(PageId::PluginsInstalled), 0));
        })
        .join()
        .unwrap();
    }

    /// 打开 gives the window's place to the input window, whatever this one was opened from, and the plug-in comes up in it.
    #[test]
    fn a_plug_in_opens_in_the_input_window() {
        std::thread::spawn(|| {
            thread_local!(static ACTS: RefCell<Vec<(plugins::PluginsAct, u32)>> = const { RefCell::new(Vec::new()) });
            shown_on(PageId::PluginsInstalled);
            install_plugins(plugins::PluginsHooks {
                current: || Some(plugins::tests::now()),
                act: |a| {
                    ACTS.with(|x| x.borrow_mut().push((a, BACKS.with(|b| b.get()))));
                    plugins::tests::now()
                },
                leave: || {},
            });
            FROM_INPUT.with(|f| f.set(false));
            leads_to(plugins::Way::Open("echo".into()));
            assert_eq!(shown_page(), None);
            assert_eq!(ACTS.with(|x| x.borrow().clone()), [(plugins::PluginsAct::Open("echo".into(), String::new()), 1)], "once the input window is there");
            shown_on(PageId::PluginsInstalled);
            told(Event::Leave);
            assert_eq!(ACTS.with(|x| x.borrow().len()), 1);
        })
        .join()
        .unwrap();
    }

    /// The box in the top row: the column keeps the pages its text finds, those of the other side in a group that says
    /// so, and says which setting it found; the page shown stays until one is chosen, Enter goes to the first, and the
    /// arrows walk what is listed.
    #[test]
    fn the_search_narrows_the_column() {
        std::thread::spawn(|| {
            shown_on(PageId::PluginsInstalled);
            told(Event::Enter(SEARCH));
            assert_eq!(shown_page(), Some(PageId::PluginsInstalled), "Enter in an empty box goes nowhere");
            told(Event::Search("最近区".into()));
            let scene = build_scene();
            assert_eq!(column(&scene), (vec![("在设置中".to_string(), vec!["输入窗".to_string()])], vec![]));
            assert!(scene.nav[0].pages[0].note.contains("最近区"), "{:?}", scene.nav);
            assert_eq!((shown_page(), scene.typed.0.as_str()), (Some(PageId::PluginsInstalled), "最近区"), "the page shown stays");
            told(Event::Enter(SEARCH));
            assert_eq!(shown_page(), Some(PageId::Launcher));
            told(Event::Search("没有这样的设置".into()));
            assert!(build_scene().nav.is_empty());
            told(Event::Step(1));
            assert_eq!(shown_page(), Some(PageId::Launcher));
            told(Event::Search(String::new()));
            told(Event::Step(1));
            assert_eq!(shown_page(), Some(PageId::Launcher), "the arrows stay on the side shown");
            go(PageId::PluginsInstalled);
            told(Event::Step(1));
            assert_eq!(shown_page(), Some(PageId::PluginsInstalled), "the last page is the end");
        })
        .join()
        .unwrap();
    }

    /// Under 我的扩展 the installed ones are listed while its page shows; a second press closes the list and opens it again. The
    /// box over the column finds them too, from any page, and one chosen there is the one its page shows.
    #[test]
    fn my_plug_ins_are_listed_under_their_page_and_found_from_the_others() {
        std::thread::spawn(|| {
            shown_on(PageId::Launcher);
            let current = || {
                let word = |id: &str, k: &str| plugins::InstalledNow { keywords: vec![k.to_string()], ..plugins::tests::installed_now(id, "1.0.0") };
                Some(plugins::PluginsNow { store_allowed: false, installed: vec![word("echo", "回声"), word("sound", "音量"), word("unit", "单位")], ..plugins::tests::now() })
            };
            install_plugins(plugins::PluginsHooks { current, act: |_| unreachable!(), leave: || {} });
            // Whether the list is open, its rows, the one chosen, and the plug-in the page is about.
            let list = || {
                let scene = build_scene();
                let fold = scene.nav.iter().flat_map(|g| &g.pages).find(|p| p.key == PageId::PluginsInstalled.key()).and_then(|p| p.fold.clone())?;
                let about = scene.items.iter().find_map(|i| if let Item::Hero(h) = i { Some(h.name.clone()) } else { None }).unwrap_or_default();
                Some((fold.open, fold.rows.into_iter().map(|r| r.name).collect::<Vec<_>>().join(", "), fold.selected, about))
            };
            let row = |r| Event::Select(plugins::ids::INSTALLED_LIST, r);
            let all = "echo tool, sound tool, unit tool".to_string();
            assert_eq!(list(), None, "on the other side");
            go(PageId::PluginsInstalled);
            assert_eq!(list(), Some((true, all.clone(), Some(0), "echo tool".into())));
            assert_eq!(build_scene().title, "我的扩展");
            told(row(2));
            assert_eq!(list(), Some((true, all.clone(), Some(2), "unit tool".into())));
            go(PageId::PluginsInstalled);
            assert_eq!(list(), Some((false, String::new(), None, "unit tool".into())), "closed, and the page stays");
            go(PageId::PluginsInstalled);
            assert_eq!(list(), Some((true, all.clone(), Some(2), "unit tool".into())));
            // The box finds one by a keyword's initials; the page stays until it is gone to.
            told(Event::Search("yl".into()));
            assert_eq!(list(), Some((true, "sound tool".into(), None, "unit tool".into())));
            told(row(0));
            assert_eq!(list(), Some((true, "sound tool".into(), Some(0), "sound tool".into())));
            told(Event::Search(String::new()));
            assert_eq!(list(), Some((true, all.clone(), Some(1), "sound tool".into())));
            // From a page of the settings, by Enter and by a press.
            for how in [Event::Enter(SEARCH), row(0), Event::Step(1), Event::Page(PageId::PluginsInstalled.key())] {
                told(Event::Settings);
                told(Event::Search("danwei".into()));
                assert_eq!((shown_page(), list()), (Some(PageId::Launcher), Some((true, "unit tool".into(), None, String::new()))));
                told(how.clone());
                assert_eq!((shown_page(), list()), (Some(PageId::PluginsInstalled), Some((true, "unit tool".into(), Some(0), "unit tool".into()))), "{how:?}");
                told(Event::Search(String::new()));
            }
            // The page's own name brings all of them.
            told(Event::Search("我的扩展".into()));
            assert_eq!(list(), Some((true, all, Some(2), "unit tool".into())));
        })
        .join()
        .unwrap();
    }

    /// 管理中心, then 设置 by the gear, then the account: the way back goes up the same way, one step at a time, then to
    /// the input window; with none to go back to, the window closes.
    #[test]
    fn the_way_back_goes_up_through_the_sides() {
        std::thread::spawn(|| {
            let backs = || BACKS.with(|b| b.get());
            shown_on(PageId::PluginsInstalled);
            told(Event::Settings);
            assert_eq!(shown_page(), Some(PageId::Launcher), "the first page of 设置 listed");
            told(Event::Settings);
            assert_eq!(shown_page(), Some(PageId::Launcher), "the gear is where they are");
            told(Event::Account);
            let scene = build_scene();
            assert_eq!((scene.chip.as_str(), scene.in_settings, scene.person.selected), ("设置", false, true), "the column stays");
            told(Event::Settings);
            assert_eq!(shown_page(), Some(PageId::Launcher));
            told(Event::Account);
            told(Event::Leave);
            assert_eq!(shown_page(), Some(PageId::Launcher));
            told(Event::Leave);
            assert_eq!((shown_page(), backs()), (Some(PageId::PluginsInstalled), 0));
            told(Event::Leave);
            assert_eq!((shown_page(), backs()), (None, 1));
            // The row above the settings goes to the page they came from; a page chosen there leaves no step back.
            shown_on(PageId::PluginsInstalled);
            told(Event::Settings);
            told(Event::Home);
            assert_eq!(shown_page(), Some(PageId::PluginsInstalled));
            // Opened by the tray or a notice, there is no input window to go back to.
            FROM_INPUT.with(|f| f.set(false));
            told(Event::Leave);
            assert_eq!((shown_page(), backs()), (None, 1));
            // The store opened on its own leads out of the window.
            shown_on(PageId::PluginStore);
            told(Event::Leave);
            assert_eq!((shown_page(), backs()), (None, 2));
        })
        .join()
        .unwrap();
    }

    /// Esc on a page inside 运行状态 leads to the page before it, which is drawn at once.
    #[test]
    fn a_step_back_in_the_running_status_is_drawn() {
        std::thread::spawn(|| {
            running::install(running::RunningHooks { current: Default::default, act: |_| unreachable!(), windows: |_| {}, said: |_| None, copy: |_| false });
            for leave in [Event::Leave, Event::Escape(0)] {
                shown_on(PageId::Running);
                told(Event::Click(running::ids::RECORDS));
                SCENE.with(|s| *s.borrow_mut() = Some(Rc::default()));
                told(leave.clone());
                assert_eq!(shown_page(), Some(PageId::Running));
                assert!(SCENE.with(|s| s.borrow().is_none()), "{leave:?}");
                told(leave);
                assert_eq!(shown_page(), None, "there is no step left");
            }
        })
        .join()
        .unwrap();
    }

    /// The × of the chip and Esc lead back to the input window, once and only when the window really goes; the close
    /// button, Alt+F4 and the system menu close it and nothing comes up.
    #[test]
    fn only_the_way_back_brings_the_input_window_up() {
        std::thread::spawn(|| {
            let backs = || BACKS.with(|b| b.get());
            shown_on(PageId::Launcher);
            told(Event::Typed(launcher::ID_PINNED, "0".into()));
            told(Event::Leave);
            assert_eq!((shown_page(), backs()), (Some(PageId::Launcher), 0), "a value refused keeps the window");
            on_told(Told::Close);
            assert_eq!((shown_page(), backs()), (None, 0), "a close after a refused way back is a close");
            shown_on(PageId::Launcher);
            told(Event::Leave);
            assert_eq!((shown_page(), backs()), (None, 1));
            shown_on(PageId::Launcher);
            told(Event::Close);
            assert_eq!((shown_page(), backs()), (None, 1));
        })
        .join()
        .unwrap();
    }

    /// The window is around the middle of the launcher's place, across and down; whole inside the work area, and never
    /// larger than it.
    #[test]
    fn the_window_is_around_the_middle_of_the_launchers_place() {
        let p = Palette::from(crate::theme::current(
            ft_prefs_core::prefs::ThemeMode::Dark,
            ft_prefs_core::prefs::Accent::Preset(ft_prefs_core::prefs::Preset::Blue),
            ft_prefs_core::palette::System { dark: true, high_contrast: None, transparency: false },
        ));
        let work = RECT { left: 0, top: 0, right: 1920, bottom: 1040 };
        let look = |dpi, over: Option<(i32, i32)>| Look { palette: p, work, dpi, over: over.map(|(x, y)| POINT { x, y }), from: None };
        let at = |l: Look, size| {
            let r = placed(&l, size);
            (r.left, r.top, r.right - r.left, r.bottom - r.top)
        };
        assert_eq!(at(look(96, Some((960, 520))), (980.0, 640.0)), (470, 200, 980, 640), "in the middle of the screen");
        assert_eq!(at(look(96, None), (980.0, 640.0)), (470, 200, 980, 640), "there too before the launcher has a place");
        assert_eq!(at(look(96, Some((700, 420))), (980.0, 640.0)), (210, 100, 980, 640), "with a launcher that was moved");
        assert_eq!(at(look(96, Some((100, 900))), (980.0, 640.0)), (0, 400, 980, 640), "moved in from the edges");
        assert_eq!(at(look(192, Some((960, 520))), (1000.0, 660.0)), (0, 0, 1920, 1040), "no larger than the work area");
    }

    /// REQ-401's entries: the tray's 设置 and the 设置 action name no page and mean 设置; a notice names
    /// 快捷键; the logo names 应用与动作. A page the window does not list falls back to the first of 设置.
    #[test]
    fn an_entry_lands_on_its_page() {
        std::thread::spawn(|| {
            plugins_hooks_for_tests();
            install_hotkeys(HotkeysHooks { current: || None, apply: |_, _| unreachable!(), retry: || None, switch: |_| unreachable!() });
            assert_eq!(landing(None, None), Some(PageId::Hotkeys), "closed: the first page of 设置 listed");
            assert_eq!(landing(None, Some(PageId::Hotkeys)), Some(PageId::Hotkeys));
            assert_eq!(landing(None, Some(PageId::Commands)), Some(PageId::Hotkeys), "应用与动作 is not listed without its hooks");
            assert_eq!(landing(Some(PageId::Launcher), None), None, "open on a page of 设置: it stays");
            assert_eq!(landing(Some(PageId::PluginStore), None), Some(PageId::Hotkeys), "open elsewhere: 设置 comes up");
            assert_eq!(landing(Some(PageId::Launcher), Some(PageId::Launcher)), None);
            assert_eq!(landing(Some(PageId::Launcher), Some(PageId::PluginsInstalled)), Some(PageId::PluginsInstalled));
        })
        .join()
        .unwrap();
    }

    /// REQ-404, REQ-405: a number typed and left is committed through the hub; one out of range is refused, the
    /// field shows the value in effect with the reason, and the page switch asked meanwhile does not happen.
    #[test]
    fn a_refused_number_keeps_the_page_and_a_good_one_is_saved() {
        std::thread::spawn(|| {
            shown_on(PageId::Launcher);
            told(Event::Typed(launcher::ID_PINNED, "12".into()));
            told(Event::Enter(launcher::ID_PINNED));
            assert_eq!(PINNED.load(Ordering::SeqCst), 12, "Enter commits the field");
            assert_eq!(launcher::reasons(), [String::new(), String::new()]);
            told(Event::Typed(launcher::ID_PINNED, "0".into()));
            go(PageId::PluginStore);
            assert_eq!(shown_page(), Some(PageId::Launcher), "the switch waits for a value that passes");
            assert_eq!(PINNED.load(Ordering::SeqCst), 12);
            assert!(!launcher::reasons()[0].is_empty(), "the reason shows beside the field");
            // Esc has nothing typed to put back; a value that passes lets the switch through.
            told(Event::Typed(launcher::ID_PINNED, "9".into()));
            go(PageId::PluginStore);
            assert_eq!((shown_page(), PINNED.load(Ordering::SeqCst)), (Some(PageId::PluginStore), 9));
            // A close hides the window and leaves nothing of the opening.
            on_told(Told::Close);
            assert_eq!(shown_page(), None);
            assert!(SHOWN.with(|s| s.borrow().is_none()));
        })
        .join()
        .unwrap();
    }

    /// The window on 快捷键 as a test has it: shown, with no native window and no hooks of the app.
    fn on_hotkeys_page() {
        OPEN.with(|o| o.set(true));
        PAGE.with(|p| p.set(PageId::Hotkeys));
    }

    fn armed(slot: Slot) {
        let mut recorder = ft_prefs_core::recorder::Recorder::OFF;
        let _ = recorder.step(ft_prefs_core::recorder::Input::Arm);
        RECORDING.with(|r| r.set(hotkeys::Recording { slot: Some(slot), recorder }));
    }

    /// REQ-414: the keyboard going to a text field of the page (查找应用或动作) ends a recording, so what is typed next is
    /// the field's and is never taken as a combination. A click on the field that records does not end it.
    #[test]
    fn the_keyboard_going_to_a_text_field_ends_a_recording() {
        std::thread::spawn(|| {
            on_hotkeys_page();
            armed(Slot::Summon);
            page_event(PageId::Hotkeys, &Event::Focus(command_hotkeys::ID_FIND));
            assert!(!recording() && !swallowing(), "the recording ended with the field's focus");
            armed(Slot::Summon);
            page_event(PageId::Hotkeys, &Event::Click(hotkeys::ID_SUMMON));
            assert!(recording(), "a click on the recording field starts the attempt over");
            assert_eq!(RECORDING.with(|r| r.get()).slot, Some(Slot::Summon));
        })
        .join()
        .unwrap();
    }

    /// REQ-417: a 新增 waiting for its combination ends when another field starts to record: what that field
    /// records is its own, and a combination recorded later is not added to the target chosen for the 新增.
    #[test]
    fn another_field_recording_ends_a_waiting_add() {
        use ft_launcher_core::catalog::EntryKey;
        use ft_launcher_core::session::TargetKind;
        std::thread::spawn(|| {
            on_hotkeys_page();
            command_hotkeys::set_pending(Some(command_hotkeys::Pick { key: EntryKey::new("action|lock"), name: "锁屏".to_string(), kind: TargetKind::Named }));
            armed(Slot::Command(Binding::NEW));
            page_event(PageId::Hotkeys, &Event::Click(hotkeys::ID_SUMMON));
            assert!(command_hotkeys::pending().is_none(), "the add no longer waits");
            assert_eq!(RECORDING.with(|r| r.get()).slot, Some(Slot::Summon), "the summon's field records");
            assert!(recording());
            // The same field clicked again keeps its own waiting add.
            cancel_recording("test");
            command_hotkeys::set_pending(Some(command_hotkeys::Pick { key: EntryKey::new("action|lock"), name: "锁屏".to_string(), kind: TargetKind::Named }));
            armed(Slot::Command(Binding::NEW));
            hotkeys_arm(Slot::Command(Binding::NEW));
            assert!(command_hotkeys::pending().is_some(), "the add still waits for its combination");
        })
        .join()
        .unwrap();
    }

    /// REQ-414, REQ-417: anything done elsewhere on the page with the command hotkeys ends the recording, what was said of it, and
    /// the new hotkey that waited for it.
    #[test]
    fn anything_done_elsewhere_ends_a_new_command_hotkey() {
        use ft_launcher_core::catalog::EntryKey;
        use ft_launcher_core::session::TargetKind;
        std::thread::spawn(|| {
            OPEN.with(|o| o.set(true));
            PAGE.with(|p| p.set(PageId::Commands));
            for event in [Event::Select(commands::ID_LIST, 2), Event::Click(commands::ID_BACK), Event::Focus(commands::ID_QUERY), Event::Dropped(vec![])] {
                command_record(command_hotkeys::Pick { key: EntryKey::new("action|lock"), name: "锁屏".to_string(), kind: TargetKind::Named });
                assert!(recording() && command_hotkeys::pending().is_some());
                hotkeys_say(Slot::Command(Binding::NEW), Some("x".to_string()));
                page_event(PageId::Commands, &event);
                assert!(!recording() && command_hotkeys::pending().is_none(), "{event:?}");
                assert!(HOTKEY_SAID.with(|s| s.borrow().is_none()));
            }
        })
        .join()
        .unwrap();
    }

    /// SAFE-404: a confirm row asks for the keyboard on its 取消 once each time it appears; a page switch drops the ask.
    #[test]
    fn a_confirm_row_asks_for_the_keyboard_on_cancel() {
        std::thread::spawn(|| {
            shown_on(PageId::Launcher);
            assert_eq!(build_scene().focus, None);
            focus_on(commands::ID_CONFIRM_CANCEL);
            let first = build_scene().focus.expect("the ask is in the scene");
            assert_eq!(first.0, commands::ID_CONFIRM_CANCEL);
            focus_on(commands::ID_CONFIRM_CANCEL);
            let second = build_scene().focus.expect("the ask is in the scene");
            assert_ne!(first.1, second.1, "a row that appears again asks again");
            go(PageId::PluginStore);
            assert_eq!(build_scene().focus, None, "the ask belongs to the page it was made on");
        })
        .join()
        .unwrap();
    }

    /// SAFE-410: a menu this module shows itself runs under the launcher's modal mark, as the menus and dialogs of
    /// `dialogs` do, so the app's own loop does not start inside it.
    #[test]
    fn a_menu_of_this_module_runs_under_the_modal_mark() {
        std::thread::spawn(|| {
            assert!(!crate::dialogs::modal_open());
            assert!(under_modal(crate::dialogs::modal_open), "the mark is set while the menu is up");
            assert!(!crate::dialogs::modal_open(), "and cleared when it has ended");
        })
        .join()
        .unwrap();
    }

    #[test]
    fn a_normal_start_keeps_the_input_method() {
        std::thread::spawn(|| {
            sync_input_method();
            assert!(!IME_OFF.with(|i| i.get()), "no window, and no --no-ime: nothing is detached");
            assert!(!DETACH_IME.with(|d| d.get()));
        })
        .join()
        .unwrap();
    }
}
