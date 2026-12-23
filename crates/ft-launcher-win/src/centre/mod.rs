//! The management centre (04-preferences' settings centre, REQ-401 to REQ-406, grown into one window for every
//! function): a GPUI window (`ft_ui::centre`) with a rail of functions, and under each its pages. This module is the
//! window's host: it holds what each page shows, says it to the window as plain items, and turns what the person
//! does there into edits. No page holds a value of its own: every edit goes to the app through the hooks it
//! installed and is answered with the values as they stand after it.
//!
//! The window is made once, hidden, and kept; opening shows it, closing hides it. It is never touched from inside
//! one of GPUI's own callbacks: what the window tells is queued and handled in a message posted to the window
//! itself, which this module's procedure takes before GPUI's.
//!
//! A hotkey is recorded from the key messages of the thread's own loop, before they are dispatched; no keyboard hook
//! is installed. While a field records, the app's own loop runs instead of GPUI's ([`swallowing`]).

pub mod appearance;
pub mod command_hotkeys;
pub mod commands;
pub mod general;
pub mod hotkeys;
mod kit;
mod launcher;
pub mod more;
pub mod page;
pub mod plugins;
pub mod screenshot;
pub mod quiet;

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;

use ft_launcher_core::settings::Settings;
use ft_prefs_core::fields::{self, LauncherField, LimitField, Pending};
use ft_prefs_core::table::{Binding, Slot};
use ft_ui::centre::{CentreHandle, CentreHost, Rail, Scene, Tab};
use ft_ui::picture::Picture;
use windows::core::{BOOL, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_CAPTION_COLOR, DWMWA_COLOR_DEFAULT, DWMWA_USE_IMMERSIVE_DARK_MODE};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST};
use windows::Win32::UI::Controls::{DRAWITEMSTRUCT, MEASUREITEMSTRUCT};
use windows::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow};
use windows::Win32::UI::Input::Ime::{ImmAssociateContext, ImmAssociateContextEx, HIMC, IACE_DEFAULT};
use windows::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::theme::{Palette, Rgb};
use crate::tool::{after_hide, check, Lost, Started};
use crate::util::{guarded, log};

pub use appearance::{AppearanceDone, AppearanceEdit, AppearanceHooks, AppearanceNow};
pub use commands::{CommandsDone, CommandsEdit, CommandsHooks, CommandsNow, UserItemsNow};
pub use fields::{Change, Done};
pub use general::{GeneralDone, GeneralEdit, GeneralHooks, GeneralNow};
pub use hotkeys::{HotkeysDone, HotkeysEdit, HotkeysHooks, HotkeysNow};
pub use page::{Current, PageId, Section};
pub use quiet::{QuietDone, QuietEdit, QuietHooks, QuietNow};

use kit::{Event, Item};
use launcher::Reason;

/// The window's title.
pub const TITLE: &str = "FinalTools";
/// The window's class: GPUI's own, shared by every window GPUI makes.
pub const CLASS: &str = "Zed::Window";

/// The window told something: the events wait in this thread's queue.
const WM_CENTRE_EVENTS: u32 = WM_APP + 29;
/// The 指令 page's check came back.
const WM_CENTRE_CHECKED: u32 = WM_APP + 30;
/// PR 9's pages show the app's values again, once the message in hand is done.
const WM_CENTRE_MORE: u32 = WM_APP + 31;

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
}

/// Where the window opens and how it looks.
#[derive(Clone, Copy)]
pub struct Look {
    pub palette: Palette,
    pub work: RECT,
    pub dpi: u32,
}

impl Look {
    /// The work area and DPI of the monitor `from` is on.
    pub fn at(from: HWND, palette: Palette) -> Option<Look> {
        let (work, dpi) = monitor_of(from)?;
        Some(Look { palette, work, dpi })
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
    static TOLD: RefCell<VecDeque<Told>> = const { RefCell::new(VecDeque::new()) };
    /// What the window draws, until something changes.
    static SCENE: RefCell<Option<Rc<Scene>>> = const { RefCell::new(None) };
    /// Whether the window has no input method now ([`sync_input_method`]).
    static IME_OFF: Cell<bool> = const { Cell::new(false) };
    /// Set while what the window told is acted on: a dialog a page opened dispatches this window's messages too.
    static HANDLING: Cell<bool> = const { Cell::new(false) };
    /// The button the window is to give the keyboard to ([`focus_on`]), with the count of such asks.
    static FOCUS: Cell<Option<(kit::Id, u32)>> = const { Cell::new(None) };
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
    /// R1: high contrast as the app resolved it, and the palette, for the title bar.
    static HIGH_CONTRAST: Cell<bool> = const { Cell::new(false) };
    static PALETTE: Cell<Option<Palette>> = const { Cell::new(None) };
    /// The title bar's colour; `None` leaves it the system's.
    static CAPTION: Cell<Option<Rgb>> = const { Cell::new(None) };
    /// The 快捷键 page's hooks, installed once by the app; without them the page is not listed.
    static HOTKEYS: Cell<Option<HotkeysHooks>> = const { Cell::new(None) };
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

    fn event(&self, event: Event) {
        tell(Told::Ui(event));
    }

    fn avatar(&self, side_px: u32) -> Option<Picture> {
        // The app's icon, until there is an account to show: the pre-rendered size at or above the box.
        let (pixels, side) = crate::logo::for_side(side_px);
        Picture::from_premultiplied_bgra(side, side, pixels)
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
    }
    CENTRE.with(|c| *c.borrow_mut() = Some(handle));
    sync_input_method();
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
    SCENE.with(|s| *s.borrow_mut() = None);
    sync_input_method();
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
    /// The 指令 page's check has its answer. False when the message could not be posted.
    pub fn checked(&self) -> bool {
        // SAFETY: a post by value; it carries no pointer, so a window that is gone loses nothing.
        self.0 != 0 && unsafe { PostMessageW(Some(HWND(self.0 as *mut _)), WM_CENTRE_CHECKED, WPARAM(0), LPARAM(0)) }.is_ok()
    }
}

fn waker() -> Waker {
    Waker(hwnd().map_or(0, |h| h.0 as isize))
}

unsafe extern "system" fn centre_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let r = match guarded("centre message", || on_message(msg, wp, lp)).flatten() {
        Some(r) => r,
        // SAFETY: the procedure the window had, called with the message as it came.
        None => unsafe { CallWindowProcW(GPUI_PROC.with(|p| p.get()), hwnd, msg, wp, lp) },
    };
    // GPUI turns the title bar dark or light with the system's mode, whatever mode the person chose here (REQ-412):
    // the bar is put back to the palette's, or its text would be lost on the bar's colour.
    if msg == WM_SETTINGCHANGE {
        guarded("centre title bar", || set_title_bar(hwnd));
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
        WM_CENTRE_MORE => {
            more::refresh();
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
        // S3: the window's own move, size or menu loop runs with this window still active, so no deactivation ends
        // a recording; it ends as the loop starts.
        WM_ENTERSIZEMOVE | WM_ENTERMENULOOP => {
            cancel_recording(if msg == WM_ENTERSIZEMOVE { "move or size loop" } else { "menu loop" });
            dirty();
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
                // Back from elsewhere (Task Manager, say): the 常规 page is read again (REQ-410).
                if let Some(now) = general_now() {
                    general_changed(&now);
                }
                // And the 快捷键 page tries again what the system refused (section 5).
                if shows(PageId::Hotkeys) {
                    hotkeys_retry();
                }
                if shows(PageId::Screenshot) {
                    screenshot::active_again();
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
    match told {
        Told::Close => close_asked(),
        Told::Ui(Event::Rail(i)) => {
            let Some(section) = Section::ALL.get(i).copied() else { return };
            if section != page.section() {
                if let Some(first) = section_pages(section).first() {
                    switch_to(*first);
                }
            }
        }
        Told::Ui(Event::Tab(i)) => {
            if let Some(id) = section_pages(page.section()).get(i) {
                switch_to(*id);
            }
        }
        // The avatar opens 关于, until there is an account behind it.
        Told::Ui(Event::Avatar) => switch_to(PageId::About),
        Told::Ui(event) => page_event(page, &event),
    }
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
            }
        }
        PageId::Hotkeys => {
            let said = hotkeys::said(event);
            // A click anywhere but on a hotkey field, and the keyboard going to a text field, end a recording, as the
            // focus leaving the field did: what is typed next is that field's, not a combination (REQ-414).
            let elsewhere = matches!(event, Event::Click(_) | Event::Choose(..) | Event::Select(..) | Event::Focus(_));
            if elsewhere && !matches!(said, hotkeys::HotkeysSaid::Arm(_)) {
                cancel_recording("focus lost");
            }
            match said {
                hotkeys::HotkeysSaid::Nothing => {}
                hotkeys::HotkeysSaid::Arm(slot) => hotkeys_arm(slot),
                hotkeys::HotkeysSaid::Default(slot) => hotkeys_apply(HotkeysEdit::Default(slot)),
                hotkeys::HotkeysSaid::TakeBack => hotkeys_take_back(),
                hotkeys::HotkeysSaid::Command(said) => command_said(said),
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
            let _ = commands::event(event);
        }
        PageId::Clipboard | PageId::Actions | PageId::Data | PageId::About => {
            let _ = more::event(event);
        }
        PageId::Screenshot => screenshot::event(event),
        PageId::PluginStore | PageId::PluginsInstalled => {
            let _ = plugins::event(event);
        }
    }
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
    let section = page.section();
    let rail = Section::ALL.iter().map(|s| Rail { glyph: s.glyph(), label: s.title().to_string(), selected: *s == section }).collect();
    let pages = section_pages(section);
    let tabs = if pages.len() > 1 { pages.iter().map(|p| Tab { label: p.title().to_string(), selected: *p == page }).collect() } else { Vec::new() };
    let mut items: Vec<Item> = Vec::new();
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
        PageId::Hotkeys => {
            if let Some(now) = SHOWN_HOTKEYS.with(|s| s.get()) {
                let rec = RECORDING.with(|r| r.get());
                let recording = rec.slot.filter(|_| rec.recorder.recording());
                let said = HOTKEY_SAID.with(|s| s.borrow().clone());
                hotkeys::items(&now, recording, said.as_ref().map(|(slot, text)| (*slot, text.as_str())), &mut items);
            }
        }
        PageId::Quiet => {
            if let Some(now) = SHOWN_QUIET.with(|q| q.borrow().clone()) {
                quiet::items(&now, &mut items);
            }
        }
        PageId::Commands => commands::items(&mut items),
        PageId::Clipboard | PageId::Actions | PageId::Data | PageId::About => more::items(&mut items),
        PageId::Screenshot => screenshot::items(&mut items),
        PageId::PluginStore | PageId::PluginsInstalled => plugins::items(&mut items),
    }
    Scene { rail, tabs, page: VISIT.with(|v| v.get()), title: page.title().to_string(), items, focus: FOCUS.with(|f| f.get()) }
}

/// The window gives the keyboard to button `id` of the page shown and brings it into view: a confirm row's 取消, as
/// the row appears (SAFE-404), so that Enter cancels.
pub(super) fn focus_on(id: kit::Id) {
    let asks = FOCUS_ASKS.with(|a| a.replace(a.get().wrapping_add(1)).wrapping_add(1));
    FOCUS.with(|f| f.set(Some((id, asks))));
}

/// Whether the window lists page `id`: a page whose hooks the app did not install is left out (the window's own
/// tests install none).
fn listed(id: PageId) -> bool {
    match id {
        PageId::Launcher => true,
        PageId::Screenshot => screenshot::installed(),
        PageId::PluginStore | PageId::PluginsInstalled => plugins::installed(),
        PageId::General => GENERAL.with(|g| g.get().is_some()),
        PageId::Appearance => APPEARANCE.with(|a| a.get().is_some()),
        PageId::Hotkeys => HOTKEYS.with(|h| h.get().is_some()),
        PageId::Commands => commands::installed(),
        PageId::Quiet => QUIET.with(|q| q.get().is_some()),
        PageId::Clipboard | PageId::Actions | PageId::Data | PageId::About => more::installed(),
    }
}

/// The pages a function lists, in order.
fn section_pages(section: Section) -> Vec<PageId> {
    section.pages().iter().copied().filter(|p| listed(*p)).collect()
}

/// Every page the window lists, function by function.
pub fn pages_shown() -> Vec<PageId> {
    Section::ALL.into_iter().flat_map(section_pages).collect()
}

/// The page an entry lands on. `asked` is the page the entry names; with none, the entry means the 设置 function:
/// its first page, or the page shown when the window already shows one of that function. `None`: the page shown
/// stays.
fn landing(open: Option<PageId>, asked: Option<PageId>) -> Option<PageId> {
    let first = || section_pages(Section::Settings).first().copied().unwrap_or(PageId::Launcher);
    let wanted = match (asked, open) {
        (Some(id), _) => Some(if listed(id) { id } else { first() }),
        (None, Some(shown)) if shown.section() == Section::Settings => None,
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

/// The title bar follows the palette: dark when the background is dark and high contrast is off. R1: the bit is the
/// one the app resolved in `theme.rs` and handed over ([`palette_changed`]). This file reads no system state.
fn set_title_bar(hwnd: HWND) {
    let Some(p) = PALETTE.with(|p| p.get()) else { return };
    let dark = BOOL::from(is_dark(p.background) && !HIGH_CONTRAST.with(|h| h.get()));
    // The bar's colour goes with the glass under it, on Windows 11; elsewhere the call fails and the bar is the system's.
    let caption = CAPTION.with(|c| c.get()).map_or(DWMWA_COLOR_DEFAULT, |c| c.colorref().0);
    // SAFETY: documented attributes of our own window, from local values.
    unsafe {
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, &dark as *const _ as *const _, std::mem::size_of::<BOOL>() as u32);
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_CAPTION_COLOR, &caption as *const _ as *const _, std::mem::size_of::<u32>() as u32);
    }
}

/// The window in the middle of the look's work area, at its size at open, never larger than the work area.
fn place(hwnd: HWND, look: &Look) {
    let scale = |v: f32| (v * look.dpi as f32 / 96.0).round() as i32;
    let mut r = RECT { left: 0, top: 0, right: scale(ft_ui::centre::DEFAULT_SIZE.0), bottom: scale(ft_ui::centre::DEFAULT_SIZE.1) };
    // SAFETY: plain queries and moving our own window; the rectangles live on this stack.
    unsafe {
        let style = WINDOW_STYLE(GetWindowLongW(hwnd, GWL_STYLE) as u32);
        let ex = WINDOW_EX_STYLE(GetWindowLongW(hwnd, GWL_EXSTYLE) as u32);
        let _ = AdjustWindowRectExForDpi(&mut r, style, false, ex, look.dpi);
        let (work_w, work_h) = (look.work.right - look.work.left, look.work.bottom - look.work.top);
        let (w, h) = ((r.right - r.left).min(work_w), (r.bottom - r.top).min(work_h));
        let (x, y) = (look.work.left + (work_w - w) / 2, look.work.top + (work_h - h) / 2);
        // Twice at most: a move onto a monitor with another scale makes the system size the window itself, and the
        // second call, now on that monitor, gives it the size asked for.
        for _ in 0..2 {
            let _ = SetWindowPos(hwnd, None, x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE);
            let mut got = RECT::default();
            let _ = GetWindowRect(hwnd, &mut got);
            if got == (RECT { left: x, top: y, right: x + w, bottom: y + h }) {
                break;
            }
        }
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
    LOST.with(|l| l.set(Lost::Nothing));
    HOOKS.with(|h| h.set(Some(hooks)));
    PALETTE.with(|p| p.set(Some(look.palette)));
    let was_open = is_open();
    if was_open {
        // A page whose typed field refuses the switch (REQ-404, REQ-405) keeps the window on it.
        if let Some(id) = landing(shown_page(), page) {
            switch_to(id);
        }
    } else {
        let Some(now) = (hooks.current)() else { return refused };
        begin(now, landing(None, page).unwrap_or(PageId::Launcher));
        place(hwnd, &look);
    }
    set_title_bar(hwnd);
    OPEN.with(|o| o.set(true));
    // SAFETY: showing, restoring and activating our own window.
    unsafe {
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        } else if !was_open {
            let _ = ShowWindow(hwnd, SW_SHOW);
        }
        let _ = SetForegroundWindow(hwnd);
        if !was_open {
            let _ = SetFocus(Some(hwnd));
        }
    }
    dirty();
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
    if !enter_page(id, now.clone()) {
        let _ = enter_page(PageId::Launcher, now);
    }
}

/// Page `id` becomes the page shown, with the values as they stand: each page is read again on entering it
/// (REQ-410). False, with the page shown before left as it is, when the app has nothing to show for `id` now.
fn enter_page(id: PageId, now: Current) -> bool {
    let general = general_now();
    let appearance = appearance_now();
    let hotkeys = hotkeys_now();
    let quiet = quiet_now();
    let ready = match id {
        PageId::General => general.is_some(),
        PageId::Appearance => appearance.is_some(),
        PageId::Hotkeys => hotkeys.is_some(),
        PageId::Quiet => quiet.is_some(),
        PageId::Commands => commands::installed(),
        PageId::Launcher => true,
        PageId::Screenshot => screenshot::installed(),
        PageId::PluginStore | PageId::PluginsInstalled => plugins::create(id),
        PageId::Clipboard | PageId::Actions | PageId::Data | PageId::About => more::create(id),
    };
    if !ready {
        log("settings: a page could not be shown");
        return false;
    }
    // What the page left held goes with it: the 程序文件名 box's text (Q11 a), the 指令 page's rows and check.
    if !more::is_more(id) {
        more::forget();
    }
    if !plugins::is_plugins(id) {
        plugins::leave();
    }
    commands::dispose();
    PAGE.with(|p| p.set(id));
    VISIT.with(|v| v.set(v.get().wrapping_add(1)));
    FOCUS.with(|f| f.set(None));
    SHOWN.with(|s| *s.borrow_mut() = Some(now.clone()));
    SHOWN_GENERAL.with(|s| *s.borrow_mut() = general);
    SHOWN_APPEARANCE.with(|s| s.set(appearance));
    SHOWN_HOTKEYS.with(|s| s.set(hotkeys));
    SHOWN_QUIET.with(|s| *s.borrow_mut() = quiet);
    let _ = APPEARANCE_TYPED.with(appearance::TypedEdit::take);
    HOTKEY_SAID.with(|s| *s.borrow_mut() = None);
    match id {
        PageId::General => general::enter(),
        PageId::Launcher => launcher::enter(&now.launcher),
        PageId::Appearance => {
            if let Some(a) = appearance {
                appearance::enter(&a);
            }
        }
        PageId::Hotkeys => command_hotkeys::enter(),
        PageId::Screenshot => screenshot::enter(),
        PageId::Quiet => quiet::enter(),
        PageId::Commands => commands::enter(),
        PageId::Clipboard | PageId::Actions | PageId::Data | PageId::About | PageId::PluginStore | PageId::PluginsInstalled => {}
    }
    if id == PageId::Hotkeys {
        hotkeys_retry();
    }
    true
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
    let _ = enter_page(id, now);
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
    // The 指令 page lets go of its rows, names and pending work before any later refresh could reach it.
    commands::dispose();
    more::forget();
    plugins::leave();
    // Sketch 3.2: the window's going ends a recording, on every path.
    if end_hotkeys_page() {
        log("settings: recording ended (window closed)");
    }
    TOLD.with(|q| q.borrow_mut().clear());
    SCENE.with(|s| *s.borrow_mut() = None);
    FOCUS.with(|f| f.set(None));
    sync_input_method();
    if let Some(hwnd) = hwnd() {
        // SAFETY: hiding our own window.
        unsafe {
            let _ = ShowWindow(hwnd, SW_HIDE);
        }
    }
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

/// The window, while it shows.
pub fn holds(hwnd: HWND) -> bool {
    !hwnd.is_invalid() && window() == Some(hwnd)
}

/// [`holds`] once the window is up: false for the whole of an open (D9). Reads cells, never borrows.
pub fn is_other(hwnd: HWND) -> bool {
    !OPENING.with(|o| o.get()) && holds(hwnd)
}

/// The palette changed: the title bar follows, and the window draws in the new colours. `high_contrast` is the app's
/// resolved bit (R1).
pub fn palette_changed(p: Palette, high_contrast: bool, caption: Option<Rgb>) {
    CAPTION.with(|c| c.set(caption));
    HIGH_CONTRAST.with(|h| h.set(high_contrast));
    PALETTE.with(|c| c.set(Some(p)));
    if let Some(hwnd) = hwnd() {
        set_title_bar(hwnd);
    }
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

/// Installs the 常规 page's hooks; from then on the window lists 常规. Called once, before the message loop.
pub fn install_general(hooks: GeneralHooks) {
    GENERAL.with(|g| g.set(Some(hooks)));
}

fn general_now() -> Option<GeneralNow> {
    GENERAL.with(|g| g.get()).and_then(|h| (h.current)())
}

/// Installs the 指令 page's hooks; from then on the window lists 指令. Called once, before the message loop.
pub fn install_commands(hooks: CommandsHooks) {
    commands::install(hooks);
}

/// The app's command data changed (04's REQ-424): the 指令 page shows it, if it is shown.
pub fn commands_changed() {
    commands::changed();
    if shows(PageId::Commands) {
        dirty();
    }
}

/// Installs the 插件 pages' hooks; from then on the window lists 商店 and 已安装. Called once, before the message loop.
pub fn install_plugins(hooks: plugins::PluginsHooks) {
    plugins::install(hooks);
}

/// The store's state changed (an index or a package came back, the switch moved): a 插件 page shows it, if one is
/// shown, and 常规's switch follows.
pub fn plugins_changed() {
    let Some(page) = shown_page() else { return };
    if plugins::is_plugins(page) {
        plugins::refresh();
        dirty();
    } else if page == PageId::General {
        general::refresh();
        dirty();
    }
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

/// Whether the 快捷键 page shows now: the app publishes the command rows to it after each event (REQ-419's marks).
pub fn shows_hotkeys() -> bool {
    shows(PageId::Hotkeys)
}

// ---------------------------------------------------------------------------------------------------------------
// 快捷键.

/// The app's publish of the command rows after any change of one (an edit, a hand edit, a retry, a target that went
/// or came back): the page shows them, the selected row kept; a field being recorded keeps its prompt.
pub fn command_hotkeys_changed(lines: Vec<command_hotkeys::CommandLine>) {
    if command_hotkeys::shown_rows_are(&lines) {
        return;
    }
    command_hotkeys::set_shown(lines);
    if shows_hotkeys() {
        command_hotkeys::refresh_list();
        dirty();
    }
}

/// REQ-425's 绑定快捷键 on the 指令 page: 快捷键 opens with `pick` chosen as the target and its 新增 starts.
fn bind_command_hotkey(pick: command_hotkeys::Pick) {
    switch_to(PageId::Hotkeys);
    if !shows_hotkeys() {
        return;
    }
    log(&format!("settings: 绑定快捷键 for {}", pick.name));
    command_hotkeys::choose(pick);
    command_said(command_hotkeys::CommandSaid::Add);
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
        command_say(general::text::FILE_CHANGED);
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
            let text = hotkeys::refused_text(r);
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
        // The field with no row selected and no 新增 waiting: nothing to record for.
        command_say(command_hotkeys::text::SELECT_ROW);
        return;
    }
    let mut recorder = ft_prefs_core::recorder::Recorder::OFF;
    let _ = recorder.step(ft_prefs_core::recorder::Input::Arm);
    RECORDING.with(|r| r.set(hotkeys::Recording { slot: Some(slot), recorder }));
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
    let holds_now = |hk| hotkeys_now().is_some_and(|n| n.holds(hk));
    let Some(input) = crate::hotkeys::recorder_input(msg, holds_now) else { return false };
    let answer = recorder_step(input);
    dirty();
    match answer {
        Some(true) => true,
        _ if !swallowing() && matches!(msg.message, WM_KEYDOWN | WM_SYSKEYDOWN) => {
            // SAFETY: posting to our own window the message it was sent.
            let _ = unsafe { PostMessageW(Some(msg.hwnd), msg.message, msg.wParam, msg.lParam) };
            true
        }
        _ => false,
    }
}

/// The command block's status line says `text`.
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

/// What the person did in the command block (REQ-417).
fn command_said(said: command_hotkeys::CommandSaid) {
    use command_hotkeys::{CommandEdit, CommandSaid};
    if !shows_hotkeys() {
        return;
    }
    let Some(hooks) = command_hotkeys::hooks() else { return };
    match said {
        CommandSaid::Find => command_hotkeys::refresh_picks(),
        CommandSaid::Picked => {}
        CommandSaid::Selected => command_say(""),
        CommandSaid::Add => {
            let Some(pick) = command_hotkeys::picked() else { return command_say(command_hotkeys::text::SELECT_PICK) };
            if command_hotkeys::shown_count() >= ft_prefs_core::prefs::COMMAND_HOTKEY_CAP {
                return command_say(&command_hotkeys::text::full());
            }
            cancel_recording("新增");
            let name = pick.name.clone();
            command_hotkeys::set_pending(Some(pick));
            command_say(&command_hotkeys::text::press_for(&name));
            hotkeys_arm(command_hotkeys::field_slot());
        }
        CommandSaid::Retarget | CommandSaid::Remove => {
            let Some(b) = command_hotkeys::selected() else { return command_say(command_hotkeys::text::SELECT_ROW) };
            let edit = if said == CommandSaid::Remove {
                CommandEdit::Remove(b)
            } else {
                let Some(pick) = command_hotkeys::picked() else { return command_say(command_hotkeys::text::SELECT_PICK) };
                CommandEdit::Retarget(b, pick.key)
            };
            cancel_recording("指令快捷键 edit");
            match (hooks.apply)(edit) {
                command_hotkeys::CommandDone::Done { said, .. } => {
                    log(&format!("settings: {said}"));
                    command_say(&said);
                }
                command_hotkeys::CommandDone::Refused(reason) | command_hotkeys::CommandDone::Dropped(reason) => {
                    log(&format!("settings: 指令快捷键 change not made: {reason}"));
                    command_say(&reason);
                }
            }
            command_hotkeys::refresh_list();
        }
    }
}

/// 新增's recorded hotkey (REQ-417): the app registers it, saves the list with the new row, and the row is selected.
/// A refusal keeps the field recording, as PR 5's refused recording does, with the reason on its line.
fn command_add(hk: ft_common::summon::Hotkey) {
    let slot = Slot::Command(Binding::NEW);
    let (Some(hooks), Some(pick)) = (command_hotkeys::hooks(), command_hotkeys::pending()) else { return };
    match (hooks.apply)(command_hotkeys::CommandEdit::Add(pick.key, hk)) {
        command_hotkeys::CommandDone::Done { said, added } => {
            command_hotkeys::set_pending(None);
            hotkeys_say(slot, None);
            if let (true, Some(b)) = (shows_hotkeys(), added) {
                command_hotkeys::select(b);
            }
            log(&format!("settings: {said}"));
            command_say(&said);
        }
        // G2-2: a dropped add ends the 新增, with no rearm.
        command_hotkeys::CommandDone::Dropped(reason) => {
            command_hotkeys::set_pending(None);
            hotkeys_say(slot, None);
            log(&format!("settings: 指令快捷键 not added: {reason}"));
            command_say(&reason);
        }
        command_hotkeys::CommandDone::Refused(reason) => {
            rearm(slot);
            log(&format!("settings: 指令快捷键 change not made: {reason}"));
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

/// 抢回呼出快捷键 clicked: a refusal goes on the summon's line.
fn hotkeys_take_back() {
    let (Some(hooks), Some(shown)) = (HOTKEYS.with(|h| h.get()), SHOWN_HOTKEYS.with(|s| s.get())) else { return };
    match (hooks.take_back)(!shown.take_back) {
        Ok(now) => {
            hotkeys_say(Slot::Summon, None);
            hotkeys_changed(&now);
        }
        Err(reason) => {
            hotkeys_say(Slot::Summon, Some(reason));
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
            None => {}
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
            quiet_say(&if matches!(done, QuietDone::Already(_)) { quiet::text::already(&short) } else { quiet::text::added(&short) });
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
        None => quiet_say(&quiet::text::removed(&short)),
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
    let chosen = crate::dialogs::track_menu(owner, &quiet::labels(&entries), at);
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

/// Closes the window unless a refusal shows or a change still waits.
fn close_if_done() {
    if refusal_shown() || !pending(|p| p.is_empty()) {
        return;
    }
    hide_now();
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
    let mut out = format!("settings_open\t1\nsettings_pages\t{pages}\nsettings_page\t{}\nsettings_recording\t{}\n", page.title(), u8::from(recording()));
    let (mut texts, mut headings) = (0, 0);
    for item in &build_scene().items {
        match item {
            Item::Text { text, .. } if !text.is_empty() => {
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
/// `id`; 3 puts `text` in field `id` as typed, uncommitted. Posted by the tests, since a confirm step may open.
#[cfg(feature = "desktop-tests")]
pub fn test_act(id: kit::Id, action: u8, row: usize, text: &str) -> bool {
    let Some(page) = shown_page() else { return false };
    let events = match action {
        0 => vec![Event::Click(id)],
        1 => vec![Event::Typed(id, text.to_string()), Event::Enter(id)],
        2 => vec![Event::Choose(id, row), Event::Select(id, row)],
        3 => vec![Event::Typed(id, text.to_string())],
        _ => return false,
    };
    for event in &events {
        page_event(page, event);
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

    /// REQ-412: the system's mode changes while the person has chosen the other one here. GPUI turns the bar to the
    /// system's; the palette's stands once the message is done.
    #[test]
    fn the_title_bar_stays_the_palette_s_when_the_system_s_mode_changes() {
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
        set_title_bar(hwnd);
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
        SHOWN_HOTKEYS.with(|s| s.set(Some(hotkeys::HotkeysNow { summon: row, history: row, take_back: false, taking: false })));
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
        SHOWN_HOTKEYS.with(|s| s.set(Some(hotkeys::HotkeysNow { summon: held, history: held, take_back: false, taking: false })));
        HOTKEY_SAID.with(|s| *s.borrow_mut() = Some((Slot::Summon, "older refusal".to_string())));
        hotkeys_changed(&hotkeys::HotkeysNow { summon: lost, history: held, take_back: false, taking: false });
        assert!(HOTKEY_SAID.with(|s| s.borrow().is_none()), "the summon's older refusal is dropped");
        // A row that was already Lost keeps a line said since.
        HOTKEY_SAID.with(|s| *s.borrow_mut() = Some((Slot::Summon, "said since".to_string())));
        hotkeys_changed(&hotkeys::HotkeysNow { summon: lost, history: held, take_back: false, taking: false });
        assert!(HOTKEY_SAID.with(|s| s.borrow().as_ref().is_some_and(|(_, t)| t == "said since")));
        // The history's refusal is not the summon's.
        HOTKEY_SAID.with(|s| *s.borrow_mut() = Some((Slot::History, "history's".to_string())));
        SHOWN_HOTKEYS.with(|s| s.set(Some(hotkeys::HotkeysNow { summon: held, history: held, take_back: false, taking: false })));
        hotkeys_changed(&hotkeys::HotkeysNow { summon: lost, history: held, take_back: false, taking: false });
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
        HOOKS.with(|h| h.set(Some(Hooks { run: test_run, current: test_current })));
        OPEN.with(|o| o.set(true));
        begin(test_current().expect("values"), page);
    }

    fn told(event: Event) {
        on_told(Told::Ui(event));
    }

    /// With only the 插件 pages' hooks installed, the window lists what needs no other hooks: 输入窗, and 商店 and
    /// 已安装 under 插件. The rail still shows its four functions.
    #[test]
    fn the_rail_has_four_functions_and_a_function_with_one_page_has_no_page_column() {
        std::thread::spawn(|| {
            shown_on(PageId::Launcher);
            let scene = build_scene();
            assert_eq!(scene.rail.iter().map(|r| r.label.as_str()).collect::<Vec<_>>(), ["指令", "剪贴板历史", "插件", "设置"]);
            assert_eq!(scene.rail.iter().map(|r| r.selected).collect::<Vec<_>>(), [false, false, false, true]);
            assert!(scene.tabs.is_empty(), "输入窗 alone under 设置 here: no page column");
            assert_eq!(scene.title, "输入窗");
            assert_eq!(pages_shown(), [PageId::PluginStore, PageId::PluginsInstalled, PageId::Launcher]);
            // A click on 插件: its first page, 商店, with the two pages in the column, and a new visit begins.
            let before = scene.page;
            told(Event::Rail(2));
            let scene = build_scene();
            assert_eq!(shown_page(), Some(PageId::PluginStore));
            assert_eq!(scene.tabs.iter().map(|t| (t.label.as_str(), t.selected)).collect::<Vec<_>>(), [("商店", true), ("已安装", false)]);
            assert_eq!(scene.title, "商店");
            assert!(scene.items.contains(&kit::warn(ft_plugin_store::text::STORE_OFF)), "{:?}", scene.items);
            assert_ne!(scene.page, before);
            assert_eq!(scene.rail.iter().position(|r| r.selected), Some(2));
            // The second page of the column.
            told(Event::Tab(1));
            let scene = build_scene();
            assert_eq!(shown_page(), Some(PageId::PluginsInstalled));
            assert_eq!(scene.title, "已安装");
            // A function with no page listed here keeps the page shown.
            told(Event::Rail(0));
            assert_eq!(shown_page(), Some(PageId::PluginsInstalled));
            told(Event::Rail(3));
            assert_eq!(shown_page(), Some(PageId::Launcher));
        })
        .join()
        .unwrap();
    }

    /// REQ-401's entries: the tray's 设置 and the 设置 action name no page and mean the 设置 function; a notice names
    /// 快捷键; the logo names 指令. A page the window does not list falls back to the function's first.
    #[test]
    fn an_entry_lands_on_its_page() {
        std::thread::spawn(|| {
            plugins_hooks_for_tests();
            install_hotkeys(HotkeysHooks { current: || None, apply: |_, _| unreachable!(), retry: || None, take_back: |_| unreachable!() });
            assert_eq!(landing(None, None), Some(PageId::Launcher), "closed: the first page of 设置 listed");
            assert_eq!(landing(None, Some(PageId::Hotkeys)), Some(PageId::Hotkeys));
            assert_eq!(landing(None, Some(PageId::Commands)), Some(PageId::Launcher), "指令 is not listed without its hooks");
            assert_eq!(landing(Some(PageId::Hotkeys), None), None, "open on a page of 设置: it stays");
            assert_eq!(landing(Some(PageId::PluginStore), None), Some(PageId::Launcher), "open elsewhere: 设置 comes up");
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
            told(Event::Rail(2));
            assert_eq!(shown_page(), Some(PageId::Launcher), "the switch waits for a value that passes");
            assert_eq!(PINNED.load(Ordering::SeqCst), 12);
            assert!(!launcher::reasons()[0].is_empty(), "the reason shows beside the field");
            // Esc has nothing typed to put back; a value that passes lets the switch through.
            told(Event::Typed(launcher::ID_PINNED, "9".into()));
            told(Event::Rail(2));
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

    /// REQ-414: the keyboard going to a text field of the page (查找指令) ends a recording, so what is typed next is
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
            told(Event::Rail(2));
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
