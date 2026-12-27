//! The launcher window and its message loop. Window messages become session events; session effects become
//! calls. The app state lives in a thread-local cell that is borrowed only for short, non-reentrant work: no
//! borrow is held across a call that can send a message to one of our windows (showing, hiding, focusing,
//! moving, menus, dialogs). A panic while handling one action is caught here, logged, and costs that one
//! action, not the process.

use ft_common::lang::Text;
use ft_common::{lang, tr, trf};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ft_actions_core::content::{FrontWindow, Unread, WindowKind};
use ft_actions_core::offer::{ContentAction, StartAt};
use ft_actions_core::registry::Named;
use ft_actions_win::System;
use ft_clip_core::session as clip;
use ft_clip_core::history::{Clear, Refusal};
use ft_clip_core::model::Kind;
use ft_clip_core::settings::ClipSettings;
use ft_clip_win::engine::{Engine, EngineOptions};
use ft_clip_win::ops::{Done, Op, Ops};
use ft_clip_win::paste::Delivered;
use ft_clip_win::tap::{self, Brought, Tap};
use ft_launcher_core::catalog::{CatalogSnapshot, EntryKey};
use ft_launcher_core::chip;
use ft_common::placement::{centred_under, enlarged, launcher_left, under_strip, LARGE_PANEL_SURFACE, PIN_CELL_DIP};
use ft_launcher_core::placement::{pins_left, slot_rect, window_height, PlaceInput, PointPx, FOOTER_HEIGHT_DIP, INPUT_HEIGHT_DIP, LINE_HEIGHT_DIP};
use ft_launcher_core::surface::{self, Foreground, Input, Mode, Surface};
use ft_launcher_core::session::PIN_PLACE;
use ft_launcher_core::session::{
    Action, ActionOutcome, ActionRow, ActionSettings, AllowAll, Attachment, Choice, Command, Confirm, Copied, Effect, Event, Failure, Key,
    LaunchOutcome, Line, MenuItem, Notice, PastedPaths, Pick, Power, Rgb, Section, Session, Spot, Status, SummonGate, TargetState, Tool, WindowItem,
};
use ft_actions_core::registry::ContentKind;
use ft_launcher_core::settings::Hotkey;
use ft_launcher_core::user::UserItem;
use ft_prefs_core::groups::Group;
use ft_prefs_core::table::{self, HotkeyId, HotkeyTable, Slot as HotkeySlot, Status as RowStatus, Why};
use ft_prefs_core::linked_notice::LinkedHeld;
use ft_prefs_core::notice::{kept_notice, report_notice};
use ft_prefs_core::prefs::Prefs;
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::Graphics::Gdi::{
    BeginPaint, ClientToScreen, CreateFontW, CreateSolidBrush, DeleteObject, DrawTextW, EndPaint, FillRect,
    InvalidateRect, UpdateWindow, SelectObject, SetBkMode, SetTextColor, CLEARTYPE_QUALITY,
    CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET, DT_CALCRECT, DT_LEFT, DT_NOPREFIX, DT_WORDBREAK, HFONT,
    OUT_DEFAULT_PRECIS, PAINTSTRUCT, TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND};
use windows::Win32::UI::HiDpi::{GetDpiForWindow, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetActiveWindow, GetDoubleClickTime, SetFocus};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::copy::{EngineSlot, Slot, ThisRun, EXIT_WAIT, RUN_WITHIN, SHOWINGS};
use crate::dialogs::{ask_alias, ask_clear, counts_as_ours, modal_open, ours, pick_path, track_menu, track_menu_entries, track_menu_from, Corner, MenuEntry, MenuResult};
use crate::startup::{StartupEntry, StartupError};
use crate::tray::{self, SelectAction, TrayCommand, TrayEvent};
use crate::front::{classify, Classified, Give, OnSummon, Reads};
use crate::icons::{self, IconReady, IconRequest};
use crate::indexer::{self, FromIndexer, Indexer, ToIndexer};
use crate::info;
use crate::picker;
use crate::centre as settings;
use crate::tool::{Started, FONT};
use crate::instance::{self, Acquired, Handover, WM_SECOND_INSTANCE};
use crate::history::{Answer, HistoryMode, Job};
use crate::live::{
    ActionMailbox, ActionSettingsLink, ClipSettingsLink, LaunchMailbox, Links, PrefsLink, SettingsFileWatch, SettingsLink,
    WM_ACTION_SETTINGS, WM_CLIP_SETTINGS, WM_PREFS, WM_SETTINGS, WM_STORE,
};
use crate::launch::launch;
use crate::monitors::{self, Monitors};
use crate::paste_slot::PasteSlot;
use ft_ui::footer::Footer;
use ft_ui::input_window::{Face, Line as SceneLine, Marked, Pin, Scene, Shown};
use ft_ui::listing::Extent;
use crate::sources::SourceDirs;

/// The input window drawn by GPUI, and the two message loops of the thread.
mod gui;
mod hgui;
mod notes;
pub(crate) use notes::is_other as notes_is_other;
mod plugins;
mod pr9;
mod setup;
pub use setup::setup_keys;
mod setup_ui;
pub use setup_ui::setup_ui;
mod shot;
mod shot_settings;
pub(crate) mod hosted;
mod glide;
mod strip;
pub(crate) use shot::is_shot_process;
pub use shot::TEST_ACTIONS as SHOT_TEST_ACTIONS;
#[cfg(feature = "shot-test-actions")]
pub use shot::WM_TEST_SHOT;
#[cfg(feature = "shot-test-actions")]
pub use ft_shot_core::wire::TEST_PIN_BUTTON;
/// PR B: the update (the owner's decisions of 2026-12-18), its clock, threads and the pages' hooks.
mod update;
pub use update::UpdateOptions;
#[cfg(feature = "desktop-tests")]
pub use update::TEST_FILE as UPDATE_TEST_FILE;
pub use plugins::composio_icon;
#[cfg(feature = "desktop-tests")]
pub use plugins::TEST_FILE as STORE_TEST_FILE;
/// PR B: the update crates, reachable from the program's tests through this library (the root manifest names no
/// other crate; decision 17 approved the dependency here).
pub use ft_update_core as update_core;
pub use ft_update_win as update_win;
/// Plug-ins PR 3: the store's model and formats, for the desktop tests.
pub use ft_plugin_core as plugin_core;
pub use ft_plugin_store as plugin_store;
use crate::storage::{Flusher, Start, Store};
use crate::theme::{self, Palette};
use crate::util::{flush_log, guarded, log, open_log, Apartment};

const WM_INDEXER: u32 = WM_APP + 2;
const WM_ICON: u32 = WM_APP + 3;
const WM_LAUNCHED: u32 = WM_APP + 4;
/// The engine: the history changed (02's REQ-258).
const WM_HISTORY_CHANGED: u32 = WM_APP + 6;
/// The history worker answered.
const WM_HISTORY_WORKER: u32 = WM_APP + 7;
/// The clipboard history's engine has started, or could not.
const WM_ENGINE_STARTED: u32 = WM_APP + 9;
/// The history's command thread answered.
const WM_HISTORY_OPS: u32 = WM_APP + 10;
/// An action thread finished (03).
const WM_ACTED: u32 = WM_APP + 12;
/// A paste key's reader finished (03's REQ-328).
const WM_PASTED: u32 = WM_APP + 14;
/// The read of File Explorer's folder ended; its answer waits in the app's slot (03's REQ-303).
const WM_FRONT_READ: u32 = WM_APP + 15;
/// A deactivation toward this program's settings window, settled once that activation has finished (04's D9):
/// `wParam` is its number, and only the latest one acts.
const WM_SETTLE_DEACTIVATION: u32 = WM_APP + 22;
/// The tray icon's callback (04's REQ-411), under `NOTIFYICON_VERSION_4`.
const WM_TRAY: u32 = WM_APP + 23;
/// Test builds only: a direct clipboard write saw something; the state file is written again.
#[cfg(feature = "desktop-tests")]
const WM_TEST_SEEN: u32 = WM_APP + 0x34;
/// Test builds only: a command for the management centre while it shows (`centre::TestCommand`); wParam names it.
#[cfg(feature = "desktop-tests")]
pub const WM_TEST_SETTINGS: u32 = WM_APP + 0x35;
/// Test builds only: the next clipboard write of a take fails after the clipboard was emptied (the way CP-17
/// asks the implementation to give; the clipboard thread's `WriteFault`).
#[cfg(feature = "desktop-tests")]
pub const WM_TEST_WRITE_FAULT: u32 = WM_APP + 0x33;
/// Test builds only: one control of the management centre's page acted on as a person would (`centre::test_act`).
/// wParam: bits 0-15 the control's id, bits 16-23 the action (0 click, 1 type and commit, 2 choose an option or a
/// row, 3 type without committing), bits 24-39 the row. The text typed is `form-input.txt` in the data folder,
/// UTF-8. Posted: a confirm may open. Returns 1 if the centre shows, else 0.
#[cfg(feature = "desktop-tests")]
pub const WM_TEST_FORM: u32 = WM_APP + 0x3C;
/// Test builds only: the tray seam of the desktop tests (K-416). wParam 2 is a press on the icon, 3 the select a
/// left click ends with; the answer is 1 handled, 2 refused because a nested loop of ours runs, 0 when the tray is
/// not shown or the command is none of these.
#[cfg(feature = "desktop-tests")]
pub const WM_TEST_TRAY: u32 = WM_APP + 0x37;
/// Test builds only (04's PR 10, plan 9): wParam 1 exports, 2 imports, 3 restores defaults, each confirmed at once,
/// with the backup's path read from `backup-path.txt` in the data folder (`backup.json` there when absent). The
/// result goes to `backup-result.txt`: `ok` or `refused`, a tab, the notice. Returns 1 done, 2 refused, 0 unknown.
/// K-427's desktop test drives the import through it, with no window shown.
#[cfg(feature = "desktop-tests")]
pub const WM_TEST_BACKUP: u32 = WM_APP + 0x50;
/// The sentence of a hotkey notice whose click opens the 快捷键 page (REQ-401 ③).
const HOTKEY_LINK: Text = Text::new("点击此提示，打开设置", "Click this notice to open Settings");
/// How a notice about a command hotkey begins ([`notice_page`]).
const COMMAND_NOTICE: Text = Text::new("FinalTools：指令快捷键", "FinalTools: command shortcut");
const NOTICE_CLASS: &str = "FinalTools.Notice";
const NOTICE_TIMER: usize = 1;
/// On the launcher window: paint a confirm step again that no frame has shown yet.
const STEP_PAINT_TIMER: usize = 2;
const STEP_PAINT_MS: u32 = 100;
/// The running read of File Explorer's folder reached its deadline.
const FRONT_READ_TIMER: usize = 3;
/// While the tray icon is wanted and the shell has not taken it: try again (04's PR 3, 1.3).
const TRAY_RETRY_TIMER: usize = 4;
const TRAY_RETRY_MS: u32 = 5_000;
/// The input window's way to another size takes too long, and a plug-in that was opened has nothing to show yet ([`glide`]).
const GLIDE_TIMER: usize = 10;
const HOLD_TIMER: usize = 11;
const NOTICE_MS: u32 = 8000;
const EDIT_FONT_DIP: u32 = 20;
/// An entry's icon, in logical units.
const ICON_DIP: u32 = 32;

pub struct Options {
    pub data_dir: PathBuf,
    pub sources: SourceDirs,
    /// Asked before every summon (WIN-10); allows by default. 04-preferences supplies its own.
    pub gate: Box<dyn SummonGate>,
    /// Lock, sleep, sign out, restart and shut down (03's REQ-312 to REQ-314), handed over by the program's binary.
    /// `None`: each fails with a notice. A `desktop-tests` build ignores it and records what it would have run.
    pub power: Option<fn(Power) -> ActionOutcome>,
    /// The system's startup entry (04's REQ-410), handed over by the program's binary. `None`: the 常规 page says this
    /// build does not provide it. A `desktop-tests` build ignores it and uses the fake in the data folder.
    pub startup: Option<&'static dyn StartupEntry>,
    /// Started from the system's startup entry (`--autostart`): a second start then hands over silently.
    pub autostart: bool,
    /// Started for an `ms-screenclip:` address (`snip`): this copy, or the one already running, takes a capture.
    pub capture: bool,
    /// `--data-dir` was given on the command line. A test build refuses to run without it, so no test build ever
    /// touches the real data folder.
    pub data_dir_given: bool,
    /// PR B: the update's options, handed over by the program's binary: its version and whether 03's gate found a
    /// development build; a test build adds its server, key and clock.
    pub update: UpdateOptions,
    /// Test builds only: detach the input method from the input boxes, so injected letters are not composed.
    #[cfg(feature = "desktop-tests")]
    pub detach_input_method: bool,
    /// Test builds only: after every event, write what the window shows to this file.
    #[cfg(feature = "desktop-tests")]
    pub state_file: Option<PathBuf>,
    /// Test builds only: every monitor's work area cut to at most this width and height in pixels (CM-05).
    #[cfg(feature = "desktop-tests")]
    pub work_area: Option<(i32, i32)>,
}

impl Options {
    /// This data folder and these sources, with the default gate.
    pub fn new(data_dir: PathBuf, sources: SourceDirs) -> Options {
        Options {
            data_dir,
            sources,
            gate: Box::new(AllowAll),
            power: None,
            startup: None,
            autostart: false,
            capture: false,
            data_dir_given: false,
            update: UpdateOptions::default(),
            #[cfg(feature = "desktop-tests")]
            detach_input_method: false,
            #[cfg(feature = "desktop-tests")]
            state_file: None,
            #[cfg(feature = "desktop-tests")]
            work_area: None,
        }
    }
}

#[derive(Clone, Copy, Default)]
struct Handles {
    /// The window that receives the hotkeys, the tray and the mailboxes; it is never shown.
    hwnd: HWND,
    notice: HWND,
    /// The input window, drawn by GPUI; null until GPUI has made it.
    input: HWND,
    /// The clipboard history's window, drawn by GPUI; null until GPUI has made it.
    history: HWND,
}

struct App {
    session: Session,
    /// The plug-ins: their rows in the input window and the open panel (08-plugins).
    plugins: plugins::Plugins,
    /// The plug-in's input, taken out of the box while a confirm step shows over its panel ([`cover_panel`]).
    covered_input: Option<String>,
    /// The history mode (02-clipboard).
    history: HistoryMode,
    /// Each hotkey slot: what the settings store and whether the system holds it for us (REQ-415, REQ-416).
    table: HotkeyTable,
    clip_link: ClipSettingsLink,
    _clip_watch: Option<SettingsFileWatch>,
    /// The clipboard history's settings now in force.
    clip: ClipSettings,
    /// The engine while it starts on its own thread.
    engine_start: Option<EngineStart>,
    store: Store,
    screenshot: shot_settings::FileSettings,
    /// 抢回呼出快捷键 and 单按 Win 键呼出: the keyboard hook, while one of them is on or a hotkey field records.
    key_hook: Option<crate::takeback::KeyHook>,
    monitors: Monitors,
    gate: Box<dyn SummonGate>,
    settings_link: SettingsLink,
    _settings_watch: Option<SettingsFileWatch>,
    launched: LaunchMailbox,
    actions_link: ActionSettingsLink,
    _actions_watch: Option<SettingsFileWatch>,
    /// 04's settings now in force (spec 2.9).
    prefs: Prefs,
    /// The system's startup entry, through the seam (04's REQ-410).
    startup: Option<&'static dyn StartupEntry>,
    prefs_link: PrefsLink,
    _prefs_watch: Option<SettingsFileWatch>,
    /// While notices are held (at start, and while the mailboxes are drained), the hold, with each notice's entry
    /// flag moving with its text (S4).
    held: Option<LinkedHeld>,
    /// What actions run against: the real system, or in test builds the recorder.
    system: Arc<dyn System>,
    acted: ActionMailbox,
    /// What 03 may bring in from the last copy; the clipboard thread fills it (03's REQ-325).
    tap: Arc<Tap>,
    /// The paste key's request for the files on the clipboard and its one reader (03's REQ-328). A hide or the next
    /// paste key ends the request, so a late answer is dropped unread.
    paste: PasteSlot<ClipSettings>,
    /// Test builds only: the age the tap gave the attached copy at its summon.
    #[cfg(feature = "desktop-tests")]
    brought_age: Option<u32>,
    /// The window the focus went back to before the launcher's last hide, as the surface had it then.
    hidden_origin: Option<HWND>,
    /// A plug-in had a strip when the launcher was summoned: a centred window leaves room for it until the next summon, so the
    /// input row stays where it is when the strip comes or goes.
    strip_at_summon: Option<u32>,
    /// The strip used the last time we set the input window's top, even during a drag.
    strip_at_place: Option<u32>,
    /// What the command hotkey being dispatched acts on (04's REQ-418, rule C1): set by [`command_press`] around the
    /// dispatch of its own event only, and taken by the tool that event runs. No later effect can see it.
    press: Option<Press>,
    /// For each action that runs, the window in front at its summon: a failure gives it the focus back (REQ-306).
    running: HashMap<u64, Summoner>,
    /// How many times the surface has been shown, in either mode.
    showings: u64,
    /// Test builds only: what the actions handed on instead of opening it.
    #[cfg(feature = "desktop-tests")]
    recorder: ft_actions_win::Recorder,
    indexer: Indexer,
    from_indexer: Receiver<FromIndexer>,
    icon_tx: Sender<IconRequest>,
    icon_rx: Receiver<IconReady>,
    icons: HashMap<(EntryKey, u32), Option<ft_ui::picture::Picture>>,
    icons_asked: HashSet<(EntryKey, u32)>,
    /// The confirm step whose shown report was posted: reported once, after a frame that drew it.
    reported_step: Option<u64>,
    /// The front rows whose shown report was posted, as `(generation, rows)`: each pair once.
    reported_front: Option<(u64, u8)>,
    /// Which showing gets which answer of File Explorer's folder (03's REQ-303).
    reads: Reads,
    /// The answer of the read that ended, until the window thread takes it.
    front_answer: Arc<Mutex<Option<crate::front::Done>>>,
    /// The clipboard history's engine as copy path sees it (03's REQ-331).
    engine_slot: Arc<EngineSlot<Engine>>,
    /// Test builds only: what direct clipboard writes saw.
    #[cfg(feature = "desktop-tests")]
    direct_seen: Arc<DirectSeen>,
    palette: Palette,
    font: HFONT,
    font_dpi: u32,
    /// Which mode the window shows, and the window the focus goes back to.
    surface: Surface<HWND>,
    start: Instant,
    /// Where the next item menu opens.
    menu_at: MenuAt,
    /// The history's commands, run in order off this thread (plan 1.6).
    ops: Option<Ops>,
    /// Tickets of the history's takes, counting up, and the one whose answer is awaited.
    take_ticket: u64,
    pending_take: Option<u64>,
    /// The window the focus was handed back to at the history's last hide: where a paste goes (REQ-280, REQ-287).
    handed: Option<HWND>,
    /// A left press landed in the history since it showed: only then does a double-click there take a row (03's
    /// entry to the history, the operator's (S)).
    history_pressed: bool,
    notice: String,
    /// The notice on screen carries the 快捷键 entry (R9): set by each placement with that notice's own flag, in the
    /// same borrow as its text, cleared on hide. A join carries it as `LinkedHeld` says (S4). Never a search of the
    /// text.
    notice_entry: bool,
    detach_input_method: bool,
    #[cfg(feature = "desktop-tests")]
    state_file: Option<PathBuf>,
    #[cfg(feature = "desktop-tests")]
    menu_open: Option<Vec<String>>,
    /// Test builds only: CP-17's write fault, handed to the engine at its start.
    #[cfg(feature = "desktop-tests")]
    write_fault: ft_clip_win::WriteFault,
    /// Test builds only: the clear dialog while it is open, by what it clears.
    #[cfg(feature = "desktop-tests")]
    dialog_open: Option<String>,
}

/// The window in front when the launcher was summoned for an action, and the showing it was summoned at.
struct Summoner {
    window: HWND,
    showings: u64,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
    static H: Cell<Handles> = Cell::new(Handles::default());
    /// Rows changed through `adopt` (`Adopted::Held`), so the hub knows an edit came during its apply (V2).
    static HOTKEY_EDITS: Cell<u64> = const { Cell::new(0) };
    /// The rows as last read, for the hub's answer while the app state is in use.
    static LAST_HOTKEYS: Cell<Option<settings::HotkeysNow>> = const { Cell::new(None) };
    /// The take-back hook was wanted and could not be put in.
    static KEY_HOOK_FAILED: Cell<bool> = const { Cell::new(false) };
    /// A hotkey field records, as [`key_hook_recording`] heard last.
    static RECORDS: Cell<bool> = const { Cell::new(false) };
    /// The launcher's window is gone: this thread's message loop is to end.
    static ENDS: Cell<bool> = const { Cell::new(false) };
    /// Approval bytes off the observed rule that were logged already, so one value is logged once, not at every read.
    static UNKNOWN_APPROVAL_LOGGED: RefCell<Vec<Vec<u8>>> = const { RefCell::new(Vec::new()) };
    /// Test builds only: the tray menu's labels after a context-menu seam call.
    #[cfg(feature = "desktop-tests")]
    static TRAY_MENU: RefCell<Option<Vec<String>>> = const { RefCell::new(None) };
    /// The deactivation toward the settings window waiting to be settled (04's D9), and the last number given.
    static SETTLING: Cell<Option<Settling>> = const { Cell::new(None) };
    static SETTLE_SEQ: Cell<usize> = const { Cell::new(0) };
}

/// A deactivation toward this program's settings window, put off until that activation has finished (04's D9):
/// with one input queue the window being deactivated is told first, before the other is active, and hiding it
/// there makes the system activate yet another window, so the settings window's activation fails.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Settling {
    /// Its number, the `wParam` of its [`WM_SETTLE_DEACTIVATION`].
    id: usize,
    /// The mode that was shown and deactivated.
    mode: Mode,
    /// The surface's showings then: a summon since, in either mode, counts one more.
    showings: u64,
}

/// What the settling step finds when its message arrives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct SettleNow {
    /// The number the message carries.
    arrived: usize,
    /// The deactivation waiting, if any.
    pending: Option<Settling>,
    /// The mode shown now; `None` while hidden or once the app state is gone.
    shown: Option<Mode>,
    /// The surface's showings now.
    showings: u64,
    /// The foreground is one of this program's windows that count as it (the input window included), or the input
    /// window is active again.
    ours_in_front: bool,
    /// A menu, prompt or dialog of the launcher is open.
    modal: bool,
}

/// Whether the settling step tells the shown session it was deactivated: only for the latest deactivation, while
/// the same mode is still shown with no summon since, the input window has not taken the foreground or the
/// activation back, and no menu, prompt or dialog of the launcher is open.
fn settle_hides(n: SettleNow) -> bool {
    n.pending.is_some_and(|p| p.id == n.arrived && n.shown == Some(p.mode) && n.showings == p.showings) && !n.ours_in_front && !n.modal
}

/// Puts the deactivation of `mode` off until the activation under way has finished (04's D9). If the message
/// cannot be posted, the deactivation is handled at once, as every other one is, and the log names the error: the
/// window then hides inside its own deactivation, the order D9 avoids, rather than staying shown and inactive.
fn defer_deactivation(mode: Mode) {
    let id = SETTLE_SEQ.with(|n| {
        let id = n.get().wrapping_add(1);
        n.set(id);
        id
    });
    let Some(showings) = with(|a| a.showings) else { return };
    SETTLING.with(|s| s.set(Some(Settling { id, mode, showings })));
    // SAFETY: posting to our own window.
    match unsafe { PostMessageW(Some(handles().hwnd), WM_SETTLE_DEACTIVATION, WPARAM(id), LPARAM(0)) } {
        Ok(()) => trace(|| format!("deactivation {id}: toward the settings window, settled once its activation has finished")),
        Err(e) => {
            // Handled at once, inside the deactivation: the order D9 avoids, kept over leaving the window shown.
            log(&format!("deactivation {id}: toward the settings window, not deferred (post failed, {:#010x}); handled at once", e.code().0));
            SETTLING.with(|s| s.set(None));
            deactivated(mode);
        }
    }
}

/// The settling step: the deactivation `arrived` hides only if [`settle_hides`] says so.
fn settle_deactivation(arrived: usize) {
    let pending = SETTLING.with(|s| s.get());
    if pending.is_some_and(|p| p.id == arrived) {
        SETTLING.with(|s| s.set(None));
    }
    let h = handles();
    // SAFETY: plain queries.
    let (fg, active) = unsafe { (GetForegroundWindow(), GetActiveWindow()) };
    let (shown, showings) = with(|a| (a.surface.shown(), a.showings)).unwrap_or((None, 0));
    let now = SettleNow { arrived, pending, shown, showings, ours_in_front: counts_as_ours(fg) || active == h.hwnd || active == h.input, modal: modal_open() };
    let hides = settle_hides(now);
    trace(|| format!("deactivation {arrived}: settled, {}; foreground {}", if hides { "the window hides" } else { "nothing to do" }, describe(fg)));
    if hides {
        if let Some(p) = pending {
            deactivated(p.mode);
        }
    }
}

/// Tells the session of `mode` it was deactivated.
fn deactivated(mode: Mode) {
    match mode {
        Mode::Launcher => launcher_deactivated(),
        Mode::History => history_dispatch(clip::Event::Deactivated),
    }
}

/// Whether the launcher's window hides when it loses the activation to another program's window (01's rule): not
/// while a plug-in's panel is open (08-plugins: the person drags files into the panel from File Explorer, whose
/// press takes the activation). Esc, the hotkey, a launch, the tray and the panel's close hide or close as before. A
/// confirm step over the panel goes with the activation, as every confirm step does (03's SAFE-301).
fn deactivation_hides(panel_open: bool) -> bool {
    !panel_open
}

/// The launcher's window lost the activation to another program's window: the session hides it, unless a plug-in's
/// panel is open.
fn launcher_deactivated() {
    if deactivation_hides(with(|a| panel_shows(a)).unwrap_or(false)) {
        dispatch(Event::Deactivated);
    } else {
        trace(|| "deactivated with a plug-in's panel open: the window stays".to_string());
    }
}

/// When a panel closes, whether the window then hides: it is shown and another program's window has the activation
/// (it stayed for the panel only), so it does what that deactivation would have done.
fn hides_after_panel(visible: bool, ours_in_front: bool) -> bool {
    visible && !ours_in_front
}

/// Runs `f` on the app state. The borrow ends when `f` returns; `f` must not call anything that can send a
/// message to one of our windows.
fn with<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    APP.with(|cell| match cell.try_borrow_mut() {
        Ok(mut g) => g.as_mut().map(f),
        Err(_) => {
            log("app state was already borrowed; event dropped");
            None
        }
    })
}

fn handles() -> Handles {
    H.with(|h| h.get())
}

/// A line of the detailed trace that the desktop tests read when one fails: what the hotkey found, what showing
/// and hiding achieved, where the activation went. Written when 详细日志 is on (04's REQ-437), and always in test
/// builds unless a test asks for the switch's rule; the line is not even built otherwise. No line holds clipboard
/// content or typed text: windows are named by process id and class.
fn trace(line: impl FnOnce() -> String) {
    if pr9::verbose() {
        log(&line());
    }
}

/// A window for the trace: ours (and which), none, or another process's, by process id and class.
fn describe(hwnd: HWND) -> String {
    if hwnd.is_invalid() {
        return "none".into();
    }
    let h = handles();
    if hwnd == h.hwnd || hwnd == h.input || hwnd == h.history {
        return "the launcher".into();
    }
    if hwnd == h.notice {
        return "the notice".into();
    }
    let mut pid = 0u32;
    let mut class = [0u16; 64];
    // SAFETY: plain queries; the buffer outlives the call.
    let n = unsafe {
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        GetClassNameW(hwnd, &mut class)
    };
    let class = String::from_utf16_lossy(&class[..n.max(0) as usize]);
    if ours(hwnd) {
        format!("our {class}")
    } else {
        format!("process {pid} {class}")
    }
}

fn px(dpi: u32, dip: u32) -> i32 {
    ft_launcher_core::placement::Dpi(dpi).px(dip)
}

/// Runs the launcher until its window is closed. Returns the process exit code.
pub fn run(opts: Options) -> i32 {
    // 04's PR 10 (finding 6, owner approved): the data folder made absolute once, so a dialog that changes the current
    // directory cannot move where the files are read and written.
    let opts = Options { data_dir: std::path::absolute(&opts.data_dir).unwrap_or_else(|_| opts.data_dir.clone()), ..opts };
    // SAFETY: set once, before any window exists (WIN-01).
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    let _apartment = Apartment::enter();
    // What a start without its settings has to say.
    crate::language::apply(ft_prefs_core::prefs::UiLanguage::System);
    // 04's PR 3 (7.1): a test build never runs on the real data folder.
    #[cfg(feature = "desktop-tests")]
    if !opts.data_dir_given {
        return 5;
    }
    let fresh = shot::launcher::fresh(&opts.data_dir);
    let Ok(store) = Store::open(&opts.data_dir) else {
        refuse(&trf!("无法使用数据文件夹 {}。", "The data folder {} can't be used.", opts.data_dir.display()));
        return 2;
    };
    open_log(&opts.data_dir);
    // A diagnosing run (PERF-204's): the clipboard thread's holds and the paste's surroundings in the trace.
    #[cfg(feature = "desktop-tests")]
    if std::env::var_os("FT_TRACE_CLIPBOARD").is_some() {
        ft_clip_win::diag::switch_on();
    }
    let handover = match (opts.capture, opts.autostart) {
        (true, _) => Handover::Capture,
        (false, true) => Handover::Silent,
        (false, false) => Handover::Summon,
    };
    let _instance = match instance::acquire(&opts.data_dir, handover) {
        Acquired::First(i) => i,
        Acquired::HandedOver => {
            log(&format!("another launcher runs on this data folder; handed over ({handover:?})"));
            flush_log(Duration::from_secs(2));
            return 0;
        }
        Acquired::Failed(reason) => {
            log(&format!("second start could not hand over: {reason}"));
            refuse(&reason);
            return 4;
        }
    };
    // PR B (decision 20): a downloaded update that waited through a session's end is installed before anything
    // else, once no other copy runs on this data folder; the installer starts the new version and this process ends.
    if update::pending_at_start(&opts.update, &opts.data_dir, opts.data_dir_given) {
        log("a waiting update is being installed; this start ends");
        flush_log(Duration::from_secs(2));
        return 0;
    }
    // The window first, then the settings and the hotkey (PERF-04). The window gets the name a second start
    // finds it by only after the hotkey is registered: whoever finds it can summon it.
    let Some(h) = guarded("window creation", create_windows).flatten() else {
        log("the launcher window could not be created");
        flush_log(Duration::from_secs(2));
        return 3;
    };
    // Every settings file is loaded, then watched through the store, and each watch's start check reads its file
    // once more: one cutoff then gives what the program starts on and what the startup notice says, together. A
    // change accepted after the cutoff reaches the program through its link, as any change to a file does.
    let _ = store.load_settings();
    let mut user = store.load_user_data();
    let _ = store.load_clip_settings();
    let _ = store.load_action_settings();
    let _ = store.load_prefs();
    let links = Links::new();
    store.connect(links.clone());
    let checker = store.checker();
    let [settings_watch, clip_watch, actions_watch, prefs_watch] = Group::ALL.map(|g| {
        let watch = SettingsFileWatch::start_group(&opts.data_dir, g, checker.clone());
        if watch.is_none() {
            log(&format!("the {} file cannot be watched; its changes reach this launcher through its link only", g.file()));
        }
        watch
    });
    let Start { mut settings, clip: clip_settings, actions: action_settings, mut prefs, report } = store.cutoff();
    setup::take_settings(&store, &mut settings, &mut prefs);
    crate::language::apply(prefs.language);
    setup::take_pins(&store, &mut user, settings.pinned_limit, fresh);
    pr9::start_log(&opts.data_dir, prefs.verbose_log);
    // 04's PR 9: a reset clipboard group removes nothing already recorded until the person confirms it.
    pr9::hold_from(&opts.data_dir, &report);
    #[cfg(feature = "desktop-tests")]
    if let Some(cut) = opts.work_area {
        let _ = WORK_AREA.set(cut);
    }
    let monitors = enumerate_monitors();
    let tap = Arc::new(Tap::default());
    tap.want(action_settings.bring_in.limit());
    let mut session = Session::with_actions(settings.clone(), user, monitors.infos.clone(), action_settings);
    shot::launcher::init(&mut session, &opts.data_dir, fresh);
    // 04's 停用的条目 (REQ-425): the session leaves them out from its first showing.
    let _ = session.handle(0, Event::DisabledEntries(disabled_set(&prefs)));
    let _ = session.handle(0, Event::PinLookChanged(prefs.pin_look));
    // Both registered here, before the window is named (S-01); what came of it is announced once the app exists.
    let mut table = HotkeyTable::start(settings.hotkey, clip_settings.hotkey, &mut crate::hotkeys::System { hwnd: h.hwnd });
    // 04's command hotkeys (REQ-417), after the summon and history, which win an equal value (D11).
    table.adopt_commands(&prefs.command_hotkeys, &mut crate::hotkeys::System { hwnd: h.hwnd });
    let history = HistoryMode::new(history_session(&settings, &clip_settings, &monitors, None), None);

    H.with(|c| c.set(h));
    #[cfg(feature = "desktop-tests")]
    let detach = opts.detach_input_method;
    #[cfg(not(feature = "desktop-tests"))]
    let detach = false;
    if detach {
        // The input window and the history window detach theirs when GPUI has made them (`gui`, `hgui`).
        settings::detach_input_method();
    }
    let (indexer, from_indexer) = indexer::spawn(opts.sources.clone(), h.hwnd.0 as isize, WM_INDEXER);
    let (icon_tx, icon_rx) = icons::spawn(h.hwnd.0 as isize, WM_ICON);
    let look = theme::system();
    let resolved = theme::current(prefs.theme, prefs.accent, look);
    let apps = crate::composio::Apps::new(&opts.data_dir, ft_update_core::manifest::user_agent(opts.update.version));
    let mut plugins = plugins::Plugins::scanned(plugin_scan(&opts.data_dir), plugin_wake(h.hwnd.0 as isize), apps.clone());
    plugins.set_dark(dark(&prefs, look));
    if session.replace_plugins(plugins.pins()) {
        store.save_user_data(session.user());
    }
    let palette: theme::Palette = resolved.into();
    let high_contrast = resolved.look == ft_prefs_core::palette::Look::HighContrast;
    crate::dialogs::palette_changed(palette, resolved.disabled.into(), high_contrast);
    settings::palette_changed(palette, high_contrast);
    // The palette installed now is the one `refresh_palette` compares with: a first refresh that resolves the same look
    // ends no menu, closes no window info and repaints nothing.
    LAST_RESOLVED.with(|l| l.set(Some(resolved)));
    gui::set_palette(resolved);
    // A build with the desktop tests has no real system: nothing reaches a browser or a separate Explorer.
    // Terminal starts reach only the test's own helper copies, named by the desktop tests at spawn.
    #[cfg(feature = "desktop-tests")]
    let recorder = ft_actions_win::Recorder::with_helpers(
        std::env::var_os("FT_TEST_HELPERS").map(|v| std::env::split_paths(&v).collect()).unwrap_or_default(),
    );
    #[cfg(feature = "desktop-tests")]
    let system: Arc<dyn System> = Arc::new(recorder.clone());
    // The recorder stands in for the power calls too: whatever was handed over is never called.
    #[cfg(feature = "desktop-tests")]
    let _ = opts.power;
    #[cfg(not(feature = "desktop-tests"))]
    let system: Arc<dyn System> = Arc::new(Desk { power: opts.power });
    // A test build reaches no real startup entry: the fake in the data folder stands in, whatever was handed over.
    #[cfg(feature = "desktop-tests")]
    let startup: Option<&'static dyn StartupEntry> = {
        let _ = opts.startup;
        Some(Box::leak(Box::new(crate::startup::FileEntry::in_dir(&opts.data_dir))))
    };
    #[cfg(not(feature = "desktop-tests"))]
    let startup = opts.startup;
    let app = App {
        session,
        plugins,
        covered_input: None,
        history,
        table,
        clip_link: links.clip.clone(),
        _clip_watch: clip_watch,
        clip: clip_settings,
        engine_start: None,
        screenshot: shot_settings::FileSettings::load(store.dir()),
        key_hook: None,
        store,
        monitors,
        gate: opts.gate,
        settings_link: links.settings.clone(),
        _settings_watch: settings_watch,
        launched: LaunchMailbox::default(),
        actions_link: links.actions.clone(),
        _actions_watch: actions_watch,
        prefs,
        startup,
        prefs_link: links.prefs.clone(),
        _prefs_watch: prefs_watch,
        // The startup hold: released once start is over, just before the message loop.
        held: Some(LinkedHeld::new()),
        system,
        acted: ActionMailbox::default(),
        tap,
        paste: PasteSlot::default(),
        #[cfg(feature = "desktop-tests")]
        brought_age: None,
        hidden_origin: None,
        strip_at_summon: None,
        strip_at_place: None,
        press: None,
        running: HashMap::new(),
        showings: 0,
        #[cfg(feature = "desktop-tests")]
        recorder,
        indexer,
        from_indexer,
        icon_tx,
        icon_rx,
        icons: HashMap::new(),
        icons_asked: HashSet::new(),
        reported_step: None,
        reported_front: None,
        reads: Reads::default(),
        front_answer: Arc::new(Mutex::new(None)),
        engine_slot: EngineSlot::new(),
        #[cfg(feature = "desktop-tests")]
        direct_seen: Arc::new(DirectSeen::default()),
        palette,
        font: HFONT::default(),
        font_dpi: 0,
        surface: Surface::new(),
        start: Instant::now(),
        menu_at: MenuAt::Row,
        ops: None,
        take_ticket: 0,
        pending_take: None,
        handed: None,
        history_pressed: false,
        notice: String::new(),
        notice_entry: false,
        detach_input_method: detach,
        #[cfg(feature = "desktop-tests")]
        state_file: opts.state_file.clone(),
        #[cfg(feature = "desktop-tests")]
        menu_open: None,
        #[cfg(feature = "desktop-tests")]
        write_fault: ft_clip_win::WriteFault::default(),
        #[cfg(feature = "desktop-tests")]
        dialog_open: None,
    };
    APP.with(|c| *c.borrow_mut() = Some(app));
    notes::start(&opts.data_dir);
    // SAFETY: plain query on our window.
    set_edit_font(unsafe { GetDpiForWindow(h.hwnd) });
    let user_items = user_item_paths();
    announce_hotkeys();
    with(|a| a.indexer.send(ToIndexer::Summoned { user_items }));
    links.settings.attach(h.hwnd, WM_SETTINGS);
    // SAFETY: naming our own window; from here a second start finds it.
    if unsafe { SetWindowTextW(h.hwnd, &HSTRING::from(instance::window_title(&opts.data_dir))) }.is_err() {
        log("the launcher window could not be named; a second start will not find it");
    }
    // 04's 常规 page and the tray icon (REQ-410, REQ-411): the program's icon pair, drawn once for the process's life
    // and shared by the tray and the settings window's class; the page's hooks; then the icon as the preferences say.
    crate::tray_icon::make_now();
    settings::install_general(settings::GeneralHooks { current: general_current, apply: general_apply });
    settings::install_appearance(settings::AppearanceHooks { current: appearance_current, apply: appearance_apply });
    settings::install_hotkeys(settings::HotkeysHooks { current: hotkeys_current, apply: hotkeys_apply, retry: hotkeys_retry, switch: hotkeys_switch });
    settings::install_commands(settings::CommandsHooks { current: commands_current, apply: commands_apply, live: commands_live });
    settings::install_row_icons(icon_source);
    // PR 6: the 免打扰 page (REQ-420 to REQ-422); its menu's candidates come from the windows open now.
    settings::install_quiet(settings::QuietHooks { current: quiet_current, apply: quiet_apply, candidates: crate::guard::candidates });
    settings::install_command_hotkeys(settings::command_hotkeys::CommandHooks {
        current: cmd_hotkeys_current,
        find: cmd_hotkeys_find,
        apply: cmd_hotkeys_apply,
        detach_input_method: detach,
    });
    pr9::install();
    // PR B: the update's switches on 常规 and its clock; its buttons on 关于 went in with PR 9's hooks.
    settings::general::install_update(settings::general::UpdateHooks { current: update::switches_current, apply: update::switches_apply });
    update::start(opts.update.clone(), &opts.data_dir, opts.data_dir_given, h.hwnd);
    settings::install_account(&opts.data_dir, ft_update_core::manifest::user_agent(opts.update.version));
    settings::install_apps(apps);
    // Plug-ins PR 3: the store's switches on 常规, its two pages under 插件, and its state (nothing is fetched here).
    settings::general::install_store(settings::general::StoreHooks { current: plugins::switches_current, apply: plugins::switches_apply });
    settings::install_guide(guide_watch);
    settings::install_plugins(settings::plugins::PluginsHooks { current: plugins::current, act: plugins::act, leave: plugins::leave });
    plugins::start(opts.update.version, opts.update.dev_build, &opts.data_dir, opts.data_dir_given, h.hwnd);
    plugins::take_setup(&opts.data_dir);
    shot::start(h.hwnd);
    shot::update_language(lang::current());
    shot_settings::install();
    // The input window's plug-ins were read before the store's start put back or cleared what an unfinished step left:
    // read again once it has. Which are switched off is known only now.
    with(put_pins);
    plugins_changed();
    tray::install(h.hwnd, WM_TRAY);
    tray_sync();
    // PR 6: after the start notices, as PR 5 registered; then the first evaluation places the hooks.
    crate::guard::set_target(h.hwnd);
    guard_evaluate("start");
    #[cfg(feature = "desktop-tests")]
    pr9::seed_history(&opts.data_dir, pr9::engine_view(clip_settings));
    start_engine(&opts.data_dir, pr9::engine_view(clip_settings), h.hwnd);
    links.clip.attach(h.hwnd, WM_CLIP_SETTINGS);
    links.actions.attach(h.hwnd, WM_ACTION_SETTINGS);
    links.prefs.attach(h.hwnd, WM_PREFS);
    with(|a| a.store.announce_to(h.hwnd, WM_STORE));
    // What this start was made for goes the way a second start's request does: it waits for the windows.
    let shows = update::show_after_update(opts.update.version, &opts.data_dir);
    for (what, wanted) in [(instance::FOR_CAPTURE, opts.capture), (instance::FOR_SUMMON, shows && !opts.capture)] {
        // SAFETY: posting a number to our own window.
        if wanted && unsafe { PostMessageW(Some(h.hwnd), WM_SECOND_INSTANCE, WPARAM(what), LPARAM(0)) }.is_err() {
            log("start: the request could not be posted");
        }
    }
    // The startup notice (REQ-408), after the notices start placed and held.
    let report = report_notice(&report);
    if let Some(r) = &report {
        log(&format!("notice: {r}"));
    }
    release_notices(report.as_deref());
    // PR 10's L5: what the start had to tell, as placed; a hold reminder while it is still on screen goes after it.
    if report.is_some() {
        START_NOTICE.with(|s| *s.borrow_mut() = with(|a| a.notice.clone()));
    }
    // 04's PR 10 (J5c, owner item 26): a settled import record is closed only now that the notice has told about it.
    // Fix round 4, G2 A: not removed, the next backup flow tries again ([`earlier_record`]).
    if with(|a| a.store.close_journal()) == Some(false) {
        FLOW.with(|c| c.set(Flow { left_open: true, ..c.get() }));
    }

    // GPUI's loop, and inside it this program's own (see `gui`): both end with the quit message.
    if !gui::run() {
        log("GPUI could not start; the program ends");
        refuse(tr!("FinalTools 无法启动图形界面。", "FinalTools could not start its interface."));
    }
    // 03's tools end with the loop, giving nothing back; a pick's ticket ends with the session.
    guarded("tools at exit", || {
        picker::finish_exit();
        info::close_exit();
        settings::close_exit();
    });
    // Dropping the app finishes every pending write and stops its threads: the history's workers first, then the
    // engine. Copy path is refused from here on; a copy already handed to the engine is waited for, at most
    // `EXIT_WAIT`, and one still in flight then keeps the engine until the process ends.
    let app = APP.with(|c| c.borrow_mut().take());
    let app = app.map(|mut a| {
        a.engine_slot.close();
        if let Some(start) = a.engine_start.take() {
            let _ = start.thread.join();
        }
        if let Some(mut ops) = a.ops.take() {
            ops.stop();
        }
        a.history.shutdown();
        if !a.engine_slot.wait_idle(EXIT_WAIT) {
            log("exit: a copy path is still with the clipboard engine; the process end stops it");
        }
        a
    });
    drop(app);
    flush_log(Duration::from_secs(2));
    0
}

/// Says why this start ends, in a message box, since there is no launcher window to show it in.
fn refuse(reason: &str) {
    // SAFETY: a message box with no owner; the strings outlive the call.
    unsafe {
        MessageBoxW(None, &HSTRING::from(reason), w!("FinalTools"), MB_OK | MB_ICONERROR | MB_SETFOREGROUND);
    }
}

/// The real system, with the power calls the binary handed over (03's REQ-312 to REQ-314); without them every power
/// action is refused.
#[cfg(not(feature = "desktop-tests"))]
struct Desk {
    power: Option<fn(Power) -> ActionOutcome>,
}

#[cfg(not(feature = "desktop-tests"))]
impl System for Desk {
    fn home(&self) -> Option<String> {
        ft_actions_win::Shell.home()
    }
    fn variable(&self, name: &str) -> Option<String> {
        ft_actions_win::Shell.variable(name)
    }
    fn kind(&self, path: &std::path::Path) -> Option<ft_actions_win::Kind> {
        ft_actions_win::Shell.kind(path)
    }
    fn open_address(&self, address: &str) -> ActionOutcome {
        ft_actions_win::Shell.open_address(address)
    }
    fn open_folder(&self, folder: &std::path::Path) -> ActionOutcome {
        ft_actions_win::Shell.open_folder(folder)
    }
    fn select_in_folder(&self, file: &std::path::Path) -> ActionOutcome {
        ft_actions_win::Shell.select_in_folder(file)
    }
    fn select_in_explorer(&self, path: &std::path::Path) -> ActionOutcome {
        ft_actions_win::Shell.select_in_explorer(path)
    }
    fn power(&self, p: Power) -> ActionOutcome {
        self.power.map_or(ActionOutcome::Failed(Failure::Refused), |f| f(p))
    }
    fn find(&self, file: &str) -> Option<PathBuf> {
        ft_actions_win::Shell.find(file)
    }
    fn identify(&self, word: &str) -> Result<(PathBuf, String), Failure> {
        ft_actions_win::Shell.identify(word)
    }
    fn start(&self, s: &ft_actions_win::Start) -> ActionOutcome {
        ft_actions_win::Shell.start(s)
    }
    fn snip(&self) -> ActionOutcome {
        ft_actions_win::Shell.snip()
    }
}

/// Test builds only: what direct clipboard writes saw, for the state file: failed opens, and whether the owner
/// right after the text was set was the writer's window (0 not seen, 1 no, 2 yes).
#[cfg(feature = "desktop-tests")]
#[derive(Default)]
struct DirectSeen {
    opens_failed: std::sync::atomic::AtomicU32,
    owner: std::sync::atomic::AtomicU8,
}

/// How long an action that ends the Windows session, or the end of the session itself, waits for the data to be on
/// disk (the operator's decision: not on disk within 2 s, the action does not run).
const FLUSH_WITHIN: Duration = Duration::from_secs(2);

/// Whether an action ends the Windows session, so it runs only once the data is on disk.
fn ends_session(action: &Action) -> bool {
    matches!(action, Action::Named(n) if n.power().is_some_and(Power::ends_session))
}

/// Runs an action on its own thread. One that ends the Windows session first has `flush` put the data on disk; when
/// it cannot, in time or at all, the action does not run (the operator's decision).
fn run_action(action: &Action, system: &dyn System, flush: impl FnOnce() -> bool) -> ActionOutcome {
    if ends_session(action) && !flush() {
        return ActionOutcome::Failed(Failure::Unsaved);
    }
    guarded("action", || ft_actions_win::run(action, system)).unwrap_or(ActionOutcome::Failed(Failure::Refused))
}

impl Drop for App {
    fn drop(&mut self) {
        // SAFETY: GDI objects the app owns; the windows that used them are gone by now.
        unsafe {
            if !self.font.is_invalid() {
                let _ = DeleteObject(self.font.into());
            }
        }
    }
}

/// Launch and action outcomes and settings that wait in their mailboxes. Notices of this module are held while they
/// are applied, then shown together after any notice placed meanwhile, so none replaces another.
fn drain_mailboxes() {
    let held = hold_notices();
    let _ = guarded("mailboxes", drain_mailboxes_held);
    if held {
        release_notices(None);
    }
}

fn drain_mailboxes_held() {
    // PR B: a check or download whose post failed arrives here; plug-ins PR 3: a fetch of the store's.
    update::drain();
    plugins::drain();
    let Some((outcomes, acted, settings, clip, actions, prefs, kept)) = with(|a| {
        (a.launched.drain(), a.acted.drain(), a.settings_link.take(), a.clip_link.take(), a.actions_link.take(), a.prefs_link.take(), a.store.take_kept())
    }) else {
        return;
    };
    for (ticket, outcome) in outcomes {
        log(&format!("launch {ticket}: {outcome:?}"));
        dispatch(Event::LaunchFinished { ticket, outcome });
    }
    for (ticket, outcome) in acted {
        action_finished(ticket, outcome);
    }
    pasted();
    if let Some(s) = settings {
        apply_settings(s);
    }
    if let Some(s) = clip {
        apply_clip_settings(s);
    }
    if let Some(s) = actions {
        apply_action_settings(s);
    }
    if let Some(p) = prefs {
        apply_prefs(p);
    }
    for k in kept {
        hold_or_show(&kept_notice(k.holder, &k.name, k.unread, k.saved));
    }
    drain_history_ops();
}

/// 04's settings, from `preferences.json`, applied without a restart: the tray icon follows 托盘图标, and the 常规 page
/// shows the values as they stand (REQ-406).
fn apply_prefs(p: Prefs) {
    let disabled = disabled_set(&p);
    let h = handles();
    // The command hotkeys as the file now holds them (the file wins, REQ-416 ③): a row it changed ends a recording,
    // as a hand edit of the summon does (V2).
    let commands = with(|a| {
        let changed = a.table.adopt_commands(&p.command_hotkeys, &mut crate::hotkeys::System { hwnd: h.hwnd });
        (changed, a.table.take_failed())
    });
    let (verbose, look) = (p.verbose_log, p.pin_look);
    with(|a| a.prefs = p);
    // A change of the language brings the look along.
    if !language_sync() {
        dispatch(Event::PinLookChanged(look));
    }
    pr9::prefs_changed(verbose);
    // 04's REQ-425: the disabled entries as the file now holds them.
    if with(|a| *a.session.disabled_entries() != disabled).unwrap_or(false) {
        dispatch(Event::DisabledEntries(disabled));
    }
    if let Some((changed, failed)) = commands {
        log_failed(&failed);
        announce_all_retried();
        if changed {
            log("hotkeys: the command hotkeys changed by hand");
            HOTKEY_EDITS.with(|c| c.set(c.get().wrapping_add(1)));
            if let Some(now) = hotkeys_current() {
                settings::hotkeys_edited(&now);
            }
        }
    }
    // A disabled set or a list changed: the rows' marks as they stand.
    cmd_hotkeys_publish();
    // The bound command hotkeys show on the 指令 page.
    settings::commands_changed();
    tray_sync();
    if let Some(now) = general_current() {
        settings::general_changed(&now);
    }
    // PR 6: an outside edit of the two settings reaches an open 免打扰 page (REQ-406) and the guard.
    if let Some(now) = quiet_current() {
        settings::quiet_changed(&now);
    }
    guard_evaluate("preferences changed");
    if let Some(now) = hotkeys_current() {
        settings::hotkeys_changed(&now);
    }
    refresh_palette();
    write_test_state();
}

/// The interface goes over to the language the settings ask for (04's REQ-442), every window that is open too. This
/// thread is the one that makes the change, so nothing it has put together before is half in either; what a window
/// keeps of it is written again here, or goes. False when it is in that language already.
fn language_sync() -> bool {
    let Some((wanted, look)) = with(|a| (a.prefs.language, a.prefs.pin_look)) else { return false };
    if !crate::language::apply(wanted) {
        return false;
    }
    let now = lang::current();
    log(&format!("language: {now:?}"));
    with(|a| shot::launcher::language_changed(&mut a.session));
    shot::update_language(now);
    // Any event has the session follow; this one changes nothing else.
    dispatch(Event::PinLookChanged(look));
    plugins::language_changed();
    cmd_hotkeys_publish();
    settings::language_changed();
    notes::language_changed();
    crate::dialogs::language_changed();
    drop(info::take_for_summon());
    gui::refresh();
    hgui::refresh();
    write_test_state();
    true
}

/// 04's 停用的条目 as the session takes them.
fn disabled_set(p: &Prefs) -> std::collections::BTreeSet<EntryKey> {
    p.disabled_entries.iter().cloned().collect()
}

/// What the 外观 page shows: the two settings, the shade the theme mode gives on the system as it is, and high
/// contrast. The page's own reads (at opening, at a page switch) read the system once here.
fn appearance_current() -> Option<settings::AppearanceNow> {
    let prefs = with(|a| a.prefs.clone())?;
    Some(appearance_now(&prefs, theme::system()))
}

/// The same from preferences and a system already read: [`refresh_palette`] reads the system once and hands it to
/// both the palette and the page (R1, one reader, one read).
fn appearance_now(p: &Prefs, system: ft_prefs_core::palette::System) -> settings::AppearanceNow {
    settings::AppearanceNow {
        theme: p.theme,
        accent: p.accent,
        pins: p.pin_look,
        shade: ft_prefs_core::palette::shade(p.theme, system.dark),
        high_contrast: system.high_contrast.is_some(),
    }
}

/// Whether the program's look is dark, for the plug-ins.
fn dark(p: &Prefs, system: ft_prefs_core::palette::System) -> bool {
    appearance_now(p, system).shade == ft_prefs_core::palette::Shade::Dark
}

/// The hub of the 外观 page: one edit, applied against the values the page showed under the store's generation
/// (as [`general_apply`]), then the palette everywhere before it returns (K-402). R13: stale compares the stored
/// theme and accent only ([`settings::AppearanceNow::stored`]); after each stale drain it compares again against
/// `base` ([`settings::appearance::after_drain`]) and retries only over unrelated changes. `base` is the stored pair
/// the edit was made on: the rows shown, the dialog's opening, or the first change of typed text (S5).
fn appearance_apply(edit: settings::AppearanceEdit, base: settings::appearance::Stored) -> settings::AppearanceDone {
    use settings::appearance::{after_drain, AfterDrain};
    use settings::{AppearanceDone, AppearanceEdit};
    // With the app state in use, the values the edit was made on, on the system as it is.
    let fallback = || {
        appearance_current().unwrap_or_else(|| {
            let system = theme::system();
            settings::AppearanceNow {
                theme: base.0,
                accent: base.1,
                pins: base.2,
                shade: ft_prefs_core::palette::shade(base.0, system.dark),
                high_contrast: system.high_contrast.is_some(),
            }
        })
    };
    let refused = || AppearanceDone::Refused { reason: settings::general::text::NOT_SAVED.to_string(), now: fallback() };
    let Some(seen) = with(|a| a.store.accepted(Group::Preferences)) else { return refused() };
    drain_mailboxes();
    let Some(now) = appearance_current() else { return refused() };
    if now.stored() != base {
        log("settings: a 外观 edit was made on values that had changed; nothing written");
        return AppearanceDone::Stale(now);
    }
    let mut seen = seen;
    for attempt in 0..2 {
        let Some(saved) = with(|a| {
            let mut p = a.prefs.clone();
            match edit {
                AppearanceEdit::Theme(t) => p.theme = t,
                AppearanceEdit::Accent(c) => p.accent = c,
                AppearanceEdit::Pins(l) => p.pin_look = l,
            }
            a.store.save_unless_accepted_since(ft_prefs_core::groups::Value::Preferences(p.clone()), seen).map(|()| p)
        }) else {
            return refused();
        };
        match saved {
            Ok(p) => {
                let look = p.pin_look;
                with(|a| a.prefs = p);
                dispatch(Event::PinLookChanged(look));
                // K-402: every window of the program in the new palette before the page shows the answer.
                refresh_palette();
                return AppearanceDone::Applied(appearance_current().unwrap_or(now));
            }
            Err(crate::storage::SaveRefusal::Stale { now: fresh }) if attempt == 0 => {
                // R13: an outside edit was accepted after the generation was read. It is applied first; the edit is
                // made again only if the theme and the accent are still those it was made on.
                seen = fresh;
                drain_mailboxes();
                let Some(after) = appearance_current() else { return refused() };
                if after_drain(base, &after) == AfterDrain::Conflict {
                    log("settings: preferences.json changed the theme or the accent under the 外观 edit; nothing written");
                    return AppearanceDone::Stale(after);
                }
                log("settings: preferences.json changed under the 外观 edit; merged again");
            }
            Err(crate::storage::SaveRefusal::Stale { .. }) => {
                drain_mailboxes();
                return AppearanceDone::Stale(fallback());
            }
            Err(crate::storage::SaveRefusal::Refused(e)) => {
                log(&format!("settings: preferences not saved ({e:?})"));
                return refused();
            }
        }
    }
    AppearanceDone::Stale(fallback())
}

// ------------------------------------------------------------------------------------------ 04's 指令 page

/// What the 指令 page shows (REQ-424, REQ-427): every command from 01's session (its entries, disabled ones included,
/// its user data and 03's settings as it runs them) and 04's preferences, and every alias with its entry.
fn commands_current() -> Option<settings::CommandsNow> {
    with(|a| {
        let name = |hk: ft_common::summon::Hotkey| crate::hotkeys::text(hk);
        let inputs = ft_prefs_core::commands::Inputs {
            entries: a.session.entries(),
            user: a.session.user(),
            actions: a.session.action_settings(),
            prefs: &a.prefs,
            runs: ft_launcher_core::session::runs,
            hotkey_name: &name,
        };
        settings::CommandsNow {
            rows: ft_prefs_core::commands::rows(&inputs),
            aliases: ft_prefs_core::commands::alias_rows(a.session.entries(), a.session.user(), a.session.catalog().all_scanned()),
        }
    })
}

/// What the shell is asked for to get the icon of the entry `key`; `None` when there is no such entry.
fn icon_source(key: &EntryKey) -> Option<String> {
    with(|a| a.session.entries().get(key).map(|i| icons::source_of(&i.entry))).flatten()
}

thread_local! {
    /// The revision of the user items and of what belongs to them, for the 指令 page's confirm rows and its check
    /// before 全部移除: advanced by [`dispatch`] in the same step as every change (`ft_prefs_core::bulk::advances`).
    static USER_REVISION: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// The user items now, for the 指令 page: the revision, and each item's key, path and 已失效 mark, read live.
fn commands_live() -> Option<settings::UserItemsNow> {
    with(|a| {
        let items = a
            .session
            .user()
            .user_items
            .iter()
            .map(|u| {
                let key = EntryKey::for_user_item(&u.path);
                let broken = a.session.entries().get(&key).is_some_and(|i| i.entry.broken);
                (key, u.path.clone(), broken)
            })
            .collect();
        (USER_REVISION.with(|r| r.get()), items)
    })
}

/// Whether `event`, about to go to the session, is a check that changes a user item's 已失效 mark.
fn changes_marks(a: &App, event: &Event) -> bool {
    match event {
        Event::UserItemsChecked(list) => ft_prefs_core::bulk::marks_change(list, |k| a.session.entries().get(k).map(|i| i.entry.broken)),
        _ => false,
    }
}

/// Advances the user items' revision if the step that gave `effects` changed them (or panicked, which may have).
fn advance_revision(marks: bool, effects: Option<&[Effect]>) {
    let saves = effects.is_none_or(|e| e.iter().any(|e| matches!(e, Effect::SaveUserData)));
    if ft_prefs_core::bulk::advances(saves, marks) {
        USER_REVISION.with(|r| r.set(r.get() + 1));
    }
}

/// The hub of the 指令 page: one edit, through 01's session for the user data, `preferences.json` for a disabled
/// entry and 03's `actions.json` for a disabled action (REQ-425), each under its store generation as the other pages'
/// saves; the answer is the line to show and the values after it.
fn commands_apply(edit: settings::CommandsEdit) -> settings::CommandsDone {
    use ft_prefs_core::commands::{alias_refusal, text, CommandId};
    use settings::CommandsEdit;
    let line = match edit {
        CommandsEdit::Pin(key, on) => {
            dispatch(Event::Command(if on { Command::Pin(key) } else { Command::Unpin(key) }));
            None
        }
        CommandsEdit::Disable(CommandId::Entry(key), on) => disable_entries(|d| d.set(&key, on).ok()),
        CommandsEdit::Disable(CommandId::Named(Named::Settings), _) => Some(text::NO_DISABLE_SETTINGS.to_string()),
        CommandsEdit::Disable(id, on) => match id.builtin() {
            Some(b) => disable_action(b, on),
            None => None,
        },
        CommandsEdit::Add(paths) => Some(add_user_items(paths, dispatch_counted)),
        CommandsEdit::Remove(keys) => Some(remove_user_items(keys, dispatch_counted)),
        // The check 全部移除 makes first: 01's session takes it as it takes its own check (01's REQ-32).
        CommandsEdit::Checked(list) => {
            log(&format!("settings: user items checked before removal {}, failed {}", list.len(), list.iter().filter(|(_, e)| !e).count()));
            dispatch(Event::UserItemsChecked(list));
            None
        }
        CommandsEdit::AddAlias(key, alias) => {
            let list = with(|a| a.session.entries().get(&key).map(|_| a.session.user().aliases.get(&key).cloned().unwrap_or_default())).flatten();
            match list.map(|l| ft_launcher_core::user::check_alias(&l, &alias, None)) {
                None => Some(text::GONE.to_string()),
                Some(Err(e)) => Some(alias_refusal(&e)),
                Some(Ok(a)) => {
                    dispatch(Event::Command(Command::AddAlias { key, alias: a }));
                    Some(String::new())
                }
            }
        }
        CommandsEdit::RenameAlias { key, old, new } => {
            let list = with(|a| a.session.user().aliases.get(&key).cloned()).flatten().unwrap_or_default();
            match list.iter().position(|x| *x == old).map(|at| ft_launcher_core::user::check_alias(&list, &new, Some(at))) {
                None => Some(text::NO_SUCH_ALIAS.to_string()),
                Some(Err(e)) => Some(alias_refusal(&e)),
                Some(Ok(_)) => {
                    dispatch(Event::Command(Command::RenameAlias { key, old, new }));
                    Some(String::new())
                }
            }
        }
        CommandsEdit::RemoveAlias(key, alias) => {
            dispatch(Event::Command(Command::RemoveAlias { key, alias }));
            Some(String::new())
        }
    };
    write_test_state();
    settings::CommandsDone { line, now: commands_current() }
}

/// K-421: name the duplicate for a single path. A batch counts duplicates within the pick too.
fn add_user_items(paths: Vec<(String, bool)>, send: impl FnOnce(Event) -> Option<usize>) -> String {
    use ft_prefs_core::commands::text;
    let total = paths.len();
    let single = (total == 1).then(|| ft_launcher_core::pathkey::file_name(&paths[0].0).to_string());
    let items = paths.into_iter().map(|(path, is_dir)| UserItem { path, is_dir }).collect();
    let Some(added) = send(Event::Command(Command::AddUserItems(items))) else {
        return settings::general::text::NOT_SAVED.to_string();
    };
    let existing = total - added;
    log(&format!("settings: user items added {added}, already there {existing}"));
    match single {
        Some(name) if added == 0 => text::exists(&name),
        _ => text::added(added, existing),
    }
}

fn remove_user_items(keys: Vec<EntryKey>, send: impl FnOnce(Event) -> Option<usize>) -> String {
    let confirmed = keys.len();
    let keys: HashSet<_> = keys.into_iter().collect();
    let Some(removed) = send(Event::Command(Command::RemoveUserItems(keys.clone()))) else {
        return settings::general::text::NOT_SAVED.to_string();
    };
    // A removed item's place in the disabled set goes with it (01's REQ-31).
    if removed > 0 && with(|a| keys.iter().any(|k| a.prefs.disabled_entries.contains(k))).unwrap_or(false) {
        if let Some(why) = disable_entries(|d| {
            ft_prefs_core::prefs::DisabledEntries::new(d.iter().filter(|k| !keys.contains(*k)).cloned()).ok()
        }) {
            log(&format!("settings: the disabled set kept a removed item ({why})"));
        }
    }
    // A single confirmation names one visible item even when several stored paths share its key.
    // The bulk confirmation counts each checked path. A no-op must still report zero.
    let n = removed.min(confirmed);
    log(&format!("settings: user items removed {n}"));
    ft_prefs_core::commands::text::removed(n)
}

/// Saves 停用的条目 as `change` makes it from the stored set, under the generation of `preferences.json` read before
/// the outside edits are taken (as [`general_apply`]): a Stale answer takes them and merges once more. `None` when
/// saved (or nothing changed); otherwise the line to show.
fn disable_entries(change: impl Fn(&ft_prefs_core::prefs::DisabledEntries) -> Option<ft_prefs_core::prefs::DisabledEntries>) -> Option<String> {
    use settings::general::text::{FILE_CHANGED, NOT_SAVED};
    let Some(mut seen) = with(|a| a.store.accepted(Group::Preferences)) else { return Some(NOT_SAVED.to_string()) };
    drain_mailboxes();
    for attempt in 0..2 {
        let saved = with(|a| {
            let set = change(&a.prefs.disabled_entries)?;
            if set == a.prefs.disabled_entries {
                return Some(Ok(None));
            }
            let mut p = a.prefs.clone();
            p.disabled_entries = set;
            Some(a.store.save_unless_accepted_since(ft_prefs_core::groups::Value::Preferences(p.clone()), seen).map(|()| Some(p)))
        })
        .flatten();
        match saved {
            None => return Some(NOT_SAVED.to_string()),
            Some(Ok(None)) => return None,
            Some(Ok(Some(p))) => {
                let disabled = disabled_set(&p);
                with(|a| a.prefs = p);
                dispatch(Event::DisabledEntries(disabled));
                return None;
            }
            Some(Err(crate::storage::SaveRefusal::Stale { now })) if attempt == 0 => {
                log("settings: preferences.json changed under the 指令 edit; merged again");
                seen = now;
                drain_mailboxes();
            }
            Some(Err(crate::storage::SaveRefusal::Stale { .. })) => {
                drain_mailboxes();
                return Some(FILE_CHANGED.to_string());
            }
            Some(Err(crate::storage::SaveRefusal::Refused(e))) => {
                log(&format!("settings: preferences not saved ({e:?})"));
                return Some(NOT_SAVED.to_string());
            }
        }
    }
    Some(FILE_CHANGED.to_string())
}

/// Switches a built-in action off or on in 03's `actions.json` (REQ-425: the same setting as 03's switches), under its
/// generation as [`disable_entries`]; then applied as a hand edit of the file would be. 设置 never reaches here.
fn disable_action(b: ft_actions_core::registry::Builtin, off: bool) -> Option<String> {
    use settings::general::text::{FILE_CHANGED, NOT_SAVED};
    let Some(mut seen) = with(|a| a.store.accepted(Group::Actions)) else { return Some(NOT_SAVED.to_string()) };
    drain_mailboxes();
    for attempt in 0..2 {
        let saved = with(|a| {
            let mut s = a.session.action_settings().clone();
            if off {
                s.disabled.insert(b);
            } else {
                s.disabled.remove(&b);
            }
            // 设置 stays out of the file (SAFE-401).
            let s = s.with_settings_on();
            if s == *a.session.action_settings() {
                return Ok(None);
            }
            a.store.save_unless_accepted_since(ft_prefs_core::groups::Value::Actions(s.clone()), seen).map(|()| Some(s))
        });
        match saved {
            None => return Some(NOT_SAVED.to_string()),
            Some(Ok(None)) => return None,
            Some(Ok(Some(s))) => {
                apply_action_settings(s);
                return None;
            }
            Some(Err(crate::storage::SaveRefusal::Stale { now })) if attempt == 0 => {
                log("settings: actions.json changed under the 指令 edit; merged again");
                seen = now;
                drain_mailboxes();
            }
            Some(Err(crate::storage::SaveRefusal::Stale { .. })) => {
                drain_mailboxes();
                return Some(FILE_CHANGED.to_string());
            }
            Some(Err(crate::storage::SaveRefusal::Refused(e))) => {
                log(&format!("settings: actions not saved ({e:?})"));
                return Some(NOT_SAVED.to_string());
            }
        }
    }
    Some(FILE_CHANGED.to_string())
}

// -------------------------------------------------------------------------------------------- 04's tray

/// The tray icon as 托盘图标 says, through the tray module's one rule (which logs every change), then the retry timer.
fn tray_sync() {
    let wanted = with(|a| a.prefs.tray).unwrap_or(true);
    tray::sync(wanted);
    settle_tray_timer();
}

/// While the shell has not taken a wanted icon, a timer tries again every 5 s (sketch 1.3); it stops once the icon is
/// there or unwanted. Run after every call into the tray; only the outermost one decides, once whatever its shell call
/// let in has run, from the tray as it is then (`tray::retry`); nothing is decided once a close has started.
fn settle_tray_timer() {
    let h = handles();
    // SAFETY: a timer on our own window.
    unsafe {
        match tray::retry() {
            Some(true) => {
                SetTimer(Some(h.hwnd), TRAY_RETRY_TIMER, TRAY_RETRY_MS, None);
            }
            Some(false) => {
                let _ = KillTimer(Some(h.hwnd), TRAY_RETRY_TIMER);
            }
            None => {}
        }
    }
}

/// The two checks every tray event and every seam command passes first, in this order: 2 while a nested loop of ours
/// runs (logged), 0 while the icon may not act (not shown, not wanted, or a close started: `tray::may_act`); `None`
/// lets it through.
fn tray_gate(hwnd: HWND, what: &dyn std::fmt::Debug) -> Option<isize> {
    if nested_loop_running(hwnd) {
        log(&format!("tray: {what:?} ignored, a menu, prompt or dialog of ours is open"));
        return Some(2);
    }
    if !tray::may_act() {
        return Some(0);
    }
    None
}

/// Whether a nested message loop of ours runs: a tracked menu, the file picker, a prompt, 02's clear dialog, or the
/// settings window's own menu, move or size loop, which the system runs on this thread. Read at the tray's first
/// line and the quit's, nowhere else.
fn nested_loop_running(hwnd: HWND) -> bool {
    modal_open() || gui_thread_in_loop(hwnd)
}

/// The UI thread is in a menu, a pop-up menu, the system menu or a move-size loop, as the system reports it.
fn gui_thread_in_loop(hwnd: HWND) -> bool {
    let mut info = GUITHREADINFO { cbSize: std::mem::size_of::<GUITHREADINFO>() as u32, ..Default::default() };
    // SAFETY: the structure is sized as the page requires and outlives the call.
    let ok = unsafe { GetGUIThreadInfo(GetWindowThreadProcessId(hwnd, None), &mut info) }.is_ok();
    ok && (info.flags & (GUI_INMENUMODE | GUI_INMOVESIZE | GUI_POPUPMENUMODE | GUI_SYSTEMMENUMODE)).0 != 0
}

/// A hide asked from outside the window (the tray): the path a deactivation runs, so a shown surface hides with its
/// text kept and its retention stamp moved, and nothing happens when nothing is shown.
fn hide_from_outside() {
    match with(|a| a.surface.shown()).flatten() {
        Some(Mode::Launcher) => dispatch(Event::Deactivated),
        Some(Mode::History) => history_dispatch(clip::Event::Deactivated),
        None => {}
    }
}

/// A summon from the tray (REQ-411): the second start's path, at the pointer's monitor, asking no gate and never a
/// focused hotkey; the history through the same summon with its mode.
fn summon_from_tray(mode: Mode) {
    gui::message_taken();
    refresh_monitors();
    let pointer = Monitors::pointer_now();
    match with(|a| (!a.monitors.infos.is_empty()).then(|| a.monitors.place_input(pointer))).flatten() {
        Some(at) => {
            let ending = (picker::take_for_summon(), info::take_for_summon());
            surface_step(surface::Event::Summon { mode }, Some(at));
            surface_step(surface::Event::StepEnded, Some(at));
            drop(ending);
        }
        None => log("tray: no monitor is known; the window is not shown"),
    }
}

/// What the tray does with an event: 1 handled, 2 refused because a nested loop of ours runs, 0 when the tray is not
/// shown. `menu` shows the menu and runs the chosen command; the test seam passes `false` and only records the labels.
fn on_tray(ev: TrayEvent, menu: bool) -> isize {
    let h = handles();
    if let Some(answer) = tray_gate(h.hwnd, &ev) {
        return answer;
    }
    let shown_now = with(|a| a.surface.shown()).flatten();
    tray::note(ev, shown_now);
    match ev {
        TrayEvent::Hover | TrayEvent::Press | TrayEvent::Other(_) => {}
        TrayEvent::Select { keyboard, .. } => {
            let mark = tray::take_mark();
            let action = tray::on_select(mark, keyboard, shown_now);
            trace(|| format!("tray: select (keyboard {keyboard}), mark {mark:?}, shown {shown_now:?}: {action:?}"));
            match action {
                SelectAction::Hide(_) => hide_from_outside(),
                SelectAction::Summon => summon_from_tray(Mode::Launcher),
                SelectAction::Nothing => {}
            }
        }
        TrayEvent::ContextMenu { .. } => {
            let entries = tray::menu_items();
            #[cfg(feature = "desktop-tests")]
            TRAY_MENU.with(|m| {
                *m.borrow_mut() = Some(entries.iter().filter_map(|e| e.label().map(str::to_string)).collect());
            });
            if !menu {
                return 1;
            }
            let at = tray::anchor();
            settle_tray_timer();
            let Some(at) = at else {
                log("tray: menu not shown, the program is closing or the icon went");
                return 1;
            };
            match track_menu_entries(h.hwnd, &entries, at) {
                MenuResult::Chosen(i) => {
                    if let Some(c) = tray::command_of(i) {
                        run_tray_command(c);
                    }
                }
                MenuResult::Dismissed | MenuResult::ForegroundRefused => {}
            }
        }
    }
    write_test_state();
    1
}

/// A command chosen in the tray menu, run on the UI thread once the menu's loop has ended.
fn run_tray_command(c: TrayCommand) {
    log(&format!("tray: {c:?}"));
    match c {
        TrayCommand::ShowInput => summon_from_tray(Mode::Launcher),
        TrayCommand::ClipboardHistory => summon_from_tray(Mode::History),
        TrayCommand::Settings => open_settings_at(|h| settings::Entry::Tray { launcher: h }, None),
        TrayCommand::Quit => request_quit(),
    }
}

/// 退出 (REQ-407): posts `WM_CLOSE` to the launcher window, whose arm is the one close path. While a nested loop of
/// ours runs nothing is posted; a failed post closes nothing, and the program keeps running.
fn request_quit() {
    let h = handles();
    if nested_loop_running(h.hwnd) {
        log("quit: ignored, a menu, prompt or dialog of ours is open");
        return;
    }
    // SAFETY: posting to our own window.
    match unsafe { PostMessageW(Some(h.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) } {
        Ok(()) => log("quit: asked"),
        Err(e) => log(&format!("quit: the close could not be posted ({}); the program keeps running", e.code().0)),
    }
}

/// `WM_CLOSE`'s body (REQ-407): the icon goes and its remakes are destroyed, then [`finish_close`]. A close asked
/// while a shell call is in flight runs whole once the call has returned, so the icon is deleted from a window that
/// still exists. The close is terminal in the tray: a second close, before or during [`finish_close`], is ignored, so
/// [`finish_close`] runs once.
fn close_all() {
    tray::close(finish_close);
}

/// The rest of the close, after the icon: the retry timer stopped, the hot keys freed, then the notice and the launcher
/// window destroyed; the loop then ends.
fn finish_close() {
    let h = handles();
    // PR 6: the guard first, so no event or posted evaluation changes a row after the release (N8); its hooks go
    // before the windows. WM_DESTROY closes it again, which does nothing more.
    crate::guard::close();
    // The keyboard hook goes with it.
    drop(with(|a| a.key_hook.take()));
    with(|a| a.plugins.end_all());
    // PR B: the person's 退出 installs a downloaded update as FinalTools exits (decision 20); then a download under
    // way is stopped and its partial file removed before the windows go.
    // Not when a note is not saved, though the person has said that the program may end (11-notes' SAFE-1107).
    if notes::stop() {
        update::at_exit();
    }
    update::stop();
    plugins::stop();
    if let Some((_, unresolved)) = crate::guard::hooks() {
        log(&format!("guard: closed; {unresolved} hooks unresolved"));
    }
    let (failed, held) = with(|a| {
        a.table.release_all(&mut crate::hotkeys::System { hwnd: h.hwnd });
        (a.table.take_failed(), a.table.aside().len())
    })
    .unwrap_or_default();
    log_failed(&failed);
    log(&format!("hotkeys: closed; {held} ids still held"));
    // SAFETY: destroying our own windows.
    unsafe {
        let _ = KillTimer(Some(h.hwnd), TRAY_RETRY_TIMER);
        // GPUI destroys the input window as it ends; hidden here, it never outlives the program's other windows.
        let _ = ShowWindow(h.input, SW_HIDE);
        let _ = DestroyWindow(h.notice);
        let _ = DestroyWindow(h.hwnd);
    }
}

// ------------------------------------------------------------------------------------- 04's 常规 page

/// The values the 常规 page shows: 托盘图标 from the preferences, the startup entry read now through the seam.
fn general_current() -> Option<settings::GeneralNow> {
    let (tray, language, startup) = with(|a| (a.prefs.tray, a.prefs.language, a.startup))?;
    Some(settings::GeneralNow { tray, language, startup: read_startup(startup) })
}

/// The startup entry as the system holds it, classified against this executable; approval bytes off the observed
/// rule are logged in hex once per distinct value (the settings window reads at every activation).
fn read_startup(seam: Option<&'static dyn StartupEntry>) -> Result<ft_prefs_core::startup::StartupState, StartupError> {
    let Some(seam) = seam else { return Err(StartupError::NotProvided) };
    let raw = seam.read()?;
    let exe = std::env::current_exe().map_err(|e| {
        log(&format!("startup: the program's own path is unknown ({e})"));
        StartupError::Unavailable
    })?;
    let state = ft_prefs_core::startup::classify(&raw, &exe);
    if let Some(ft_prefs_core::startup::Entry { approval: ft_prefs_core::startup::Approval::Unknown(bytes), .. }) = &state.entry {
        let first_time = UNKNOWN_APPROVAL_LOGGED.with(|seen| {
            let mut seen = seen.borrow_mut();
            let new = !seen.contains(bytes);
            if new {
                seen.push(bytes.clone());
            }
            new
        });
        if first_time {
            log(&format!("startup: approval bytes not recognised: {}", ft_prefs_core::startup::hex(bytes)));
        }
    }
    Ok(state)
}

/// Whether the entry starts this program at sign-in, as the 常规 page's switch shows it.
fn entry_on(s: &ft_prefs_core::startup::StartupState) -> bool {
    matches!(&s.entry, Some(e) if e.approval != ft_prefs_core::startup::Approval::Disabled)
}

/// The startup seam as an import or a restore reaches it (J5a): the raw values, unclassified.
struct StartupSeam(&'static dyn StartupEntry);

impl ft_prefs_core::backup::StartupIo for StartupSeam {
    fn read(&self) -> Result<ft_prefs_core::startup::RawEntry, String> {
        self.0.read().map_err(|e| format!("{e:?}"))
    }
    fn write(&self, command: &str) -> Result<(), String> {
        self.0.write(command).map_err(|e| format!("{e:?}"))
    }
    fn remove(&self) -> Result<(), String> {
        self.0.remove().map_err(|e| format!("{e:?}"))
    }
}

/// Applies the startup entry once for an import or a restore: [`ft_prefs_core::backup::apply_startup`] through the
/// seam this build hands over; none is not applied.
fn apply_startup(seam: Option<&'static dyn StartupEntry>, on: bool) -> Result<(), ft_prefs_core::backup::StartupNotApplied> {
    let Some(seam) = seam else {
        log("startup (import or restore): this build provides no startup entry; not applied");
        return Err(ft_prefs_core::backup::StartupNotApplied::Failed);
    };
    let exe = std::env::current_exe().ok();
    ft_prefs_core::backup::apply_startup(&StartupSeam(seam), exe.as_deref(), on, &mut |line| log(&line))
}

/// What a backup holds now (REQ-433): the values in effect, the startup entry as the 常规 page shows it (D2), and the
/// command data. A startup entry that cannot be read, or a build with no startup entry, refuses the export rather
/// than writing it as off.
fn backup_now() -> Result<ft_prefs_core::backup::Backup, String> {
    use ft_prefs_core::backup;
    let seam = with(|a| a.startup).ok_or_else(|| backup::text::NOT_WRITTEN.to_string())?;
    let autostart = match read_startup(seam) {
        Ok(s) => entry_on(&s),
        Err(e) => {
            log(&format!("backup: the startup entry cannot be read ({e:?}); not exported"));
            return Err(backup::text::EXPORT_STARTUP_UNREAD.to_string());
        }
    };
    with(|a| backup::Backup {
        launcher: a.session.settings().clone(),
        clipboard: a.clip,
        actions: a.session.action_settings().clone(),
        prefs: a.prefs.clone(),
        autostart,
        commands: backup::CommandData::of(a.session.user()),
    })
    .ok_or_else(|| backup::text::NOT_WRITTEN.to_string())
}

/// Writes the backup to `path` (REQ-433). `warn` is asked first when what it would write breaks a rule import holds
/// it to, with the reason (PR 1's Q2), and the export stops unless it answers true. A file import would refuse as too
/// large is not written. The answer is the notice to show.
fn export_backup(path: &std::path::Path, warn: impl FnOnce(&str) -> bool) -> Result<String, String> {
    use ft_prefs_core::backup;
    let b = backup_now()?;
    let dir = with(|a| a.store.dir().to_path_buf()).ok_or_else(|| backup::text::NOT_WRITTEN.to_string())?;
    if let Err(e) = backup::check(&b) {
        log(&format!("backup: what it would write breaks a rule: {e:?}"));
        if !warn(&backup::text::export_warning(&e, &crate::hotkeys::layout_names())) {
            return Err(String::new());
        }
    }
    let screenshot = with(|a| a.screenshot.values.backup().ok()).flatten().ok_or_else(|| backup::text::NOT_WRITTEN.to_string())?;
    let Some(text) = backup::export_with_screenshot(&b, &screenshot) else {
        log("backup: larger than import takes; not exported");
        return Err(backup::text::EXPORT_TOO_LARGE.to_string());
    };
    match crate::backup_disk::write_backup(path, &dir, text.as_bytes()) {
        Ok(()) => {
            log("backup: exported");
            Ok(backup::text::exported(&path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()))
        }
        Err(crate::backup_disk::WriteRefused::InDataFolder) => {
            log("backup: the chosen file is in the data folder; not exported");
            Err(backup::text::EXPORT_IN_DATA_FOLDER.to_string())
        }
        Err(crate::backup_disk::WriteRefused::Unresolved(e)) => {
            log(&format!("backup: the folders could not be resolved ({e}); not exported"));
            Err(backup::text::EXPORT_PLACE_UNKNOWN.to_string())
        }
        Err(crate::backup_disk::WriteRefused::Failed(e)) => {
            log(&format!("backup: export failed: {e}"));
            Err(backup::text::export_failed(&e.to_string()))
        }
    }
}

/// The clipboard history's three limits in an import or a restore (04's integration with PR 9, the owner's item 26):
/// the journal writes `clipboard.json` with the limits as stored ([`replace_settings`]); the run that finished the
/// files then applies the wanted ones once through [`pr9::apply_agreed`]. A start never applies them: its notice says
/// they may not have been applied (J5c's rule, a second time). The wanted triple is kept for every run (fix round 3,
/// L2); what the confirm step said of it is `asked`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct LimitsStep {
    wanted: ft_prefs_core::cliphold::Limits,
    asked: LimitsAsked,
    /// The stored limits the question was asked on (fix round 4, M1): changed since, its answer is not used.
    seen: ft_prefs_core::cliphold::Limits,
}

/// What the confirm step said of the clipboard history's limits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LimitsAsked {
    /// The wanted limits were the stored ones: nothing.
    Nothing,
    /// This many items go (0: none); the person's yes agreed to it.
    Count(usize),
    /// The count could not be had (L3, a raise too): the limits were said to stay.
    Unknown,
}

/// How many times the count may move before the step gives up, as PR 9's own step (cliphold's rounds).
const LIMITS_ROUNDS: usize = 4;

/// What the limits step needs from the app; [`AppLimits`] in the program, a fake in the tests.
trait LimitsHost {
    /// The clipboard settings in effect now, after the links were drained.
    fn clip(&mut self) -> Option<ClipSettings>;
    /// How many items `new` would remove now; `None` when that cannot be had.
    fn count(&mut self, new: ClipSettings) -> Option<usize>;
    /// PR 9's step with the count the person agreed to.
    fn apply(&mut self, new: ClipSettings, count: usize) -> pr9::Agreed;
}

struct AppLimits;

impl LimitsHost for AppLimits {
    fn clip(&mut self) -> Option<ClipSettings> {
        drain_mailboxes();
        with(|a| a.clip)
    }
    fn count(&mut self, new: ClipSettings) -> Option<usize> {
        pr9::removal_count(new)
    }
    fn apply(&mut self, new: ClipSettings, count: usize) -> pr9::Agreed {
        pr9::apply_agreed(new, count)
    }
}

impl LimitsStep {
    /// For the clipboard settings an import or a restore brings, against the stored ones.
    fn of(wanted: &ClipSettings) -> Option<LimitsStep> {
        LimitsStep::with_host(wanted, &mut AppLimits)
    }

    fn with_host(wanted: &ClipSettings, host: &mut impl LimitsHost) -> Option<LimitsStep> {
        use ft_prefs_core::cliphold::Limits;
        let stored = host.clip()?;
        let want = Limits::of(wanted);
        let asked = if want == Limits::of(&stored) {
            LimitsAsked::Nothing
        } else {
            match host.count(want.on(stored)) {
                Some(n) => LimitsAsked::Count(n),
                None => LimitsAsked::Unknown,
            }
        };
        Some(LimitsStep { wanted: want, asked, seen: Limits::of(&stored) })
    }

    /// Whether the question says that items of the clipboard history go (G2 2): then it does not also say the history
    /// is unaffected.
    fn removes(self) -> bool {
        matches!(self.asked, LimitsAsked::Count(n) if n > 0)
    }

    /// What the confirm step adds to its question.
    fn ask_line(self) -> String {
        match self.asked {
            LimitsAsked::Count(n) if n > 0 => pr9::text::remove(n),
            LimitsAsked::Unknown => ft_prefs_core::backup::text::LIMITS_UNKNOWN.to_string(),
            _ => String::new(),
        }
    }

    /// After the files: the line for the notice when the limits did not become the wanted ones.
    fn apply(self, ask: &mut dyn FnMut(&str) -> bool) -> String {
        self.apply_with(&mut AppLimits, ask)
    }

    /// L2: decided here, on the settings in effect now (PR 9's step guards them by their generation): equal to the
    /// wanted limits, nothing to do; otherwise the count first. Unknown keeps the limits and says so, a raise too
    /// (L3); zero applies; a positive count the person has not agreed to is asked first. A count that moved is asked
    /// again only while another attempt remains (G2 3).
    ///
    /// Fix round 4. M2: a question that said the count is unknown promised the limits stay; they stay for the run,
    /// also when a count can be had by now. M1: the value handed to PR 9 is built on the settings read after the last
    /// question, so a field changed from outside meanwhile (recording switched off) is carried, not overwritten; an
    /// answer given on limits that changed from outside since is not used: asked again on the new count while a round
    /// remains, else the limits are kept.
    fn apply_with(self, host: &mut impl LimitsHost, ask: &mut dyn FnMut(&str) -> bool) -> String {
        use ft_prefs_core::backup::text;
        use ft_prefs_core::cliphold::Limits;
        let not_saved = || lang::sentences([pr9::text::NOT_SAVED.s(), text::LIMITS_KEPT.s()]);
        if self.asked == LimitsAsked::Unknown {
            let Some(base) = host.clip() else { return not_saved() };
            if Limits::of(&base) == self.wanted {
                return String::new();
            }
            log("settings replace: the question said the count is unknown; the clipboard limits stay as stored");
            return text::LIMITS_UNKNOWN_KEPT.to_string();
        }
        let mut agreed = match self.asked {
            LimitsAsked::Count(n) => Some(n),
            LimitsAsked::Nothing | LimitsAsked::Unknown => None,
        };
        let mut seen = self.seen;
        for _ in 0..LIMITS_ROUNDS {
            let Some(base) = host.clip() else { return not_saved() };
            if Limits::of(&base) != seen {
                // The limits the last answer was given on changed from outside: that answer is not used.
                agreed = None;
                seen = Limits::of(&base);
            }
            let mut new = self.wanted.on(base);
            if Limits::of(&new) == Limits::of(&base) {
                return String::new();
            }
            let Some(n) = host.count(new) else {
                log("settings replace: the clipboard limits differ and the count is unknown; kept as stored");
                return text::LIMITS_UNKNOWN_KEPT.to_string();
            };
            if n > 0 && agreed != Some(n) {
                log(&format!("settings replace: the clipboard limits would remove {n} items; asked"));
                if !ask(&pr9::text::remove(n)) {
                    return text::LIMITS_KEPT.to_string();
                }
                agreed = Some(n);
                // M1: the settings again after the question; the value is built on them.
                let Some(now) = host.clip() else { return not_saved() };
                if Limits::of(&now) != seen {
                    log("settings replace: the clipboard limits changed from outside while asked; not applied on that answer");
                    continue;
                }
                new = self.wanted.on(now);
            }
            match host.apply(new, n) {
                pr9::Agreed::Applied => {
                    log(&format!("settings replace: the clipboard limits applied ({n} items removed at most)"));
                    return String::new();
                }
                pr9::Agreed::Recount(m) => log(&format!("settings replace: the clipboard count moved to {m}")),
                // PR 9's own reason: the new limits stayed stored, held (G2 2).
                pr9::Agreed::NotDone(why) if why == pr9::text::WAITING => {
                    log("settings replace: the clipboard limits stored and held");
                    return why.to_string();
                }
                pr9::Agreed::NotDone(why) => {
                    log(&format!("settings replace: the clipboard limits not applied: {why}"));
                    return lang::sentences([why, text::LIMITS_KEPT.s()]);
                }
            }
        }
        if host.clip().is_some_and(|c| Limits::of(&c) == self.wanted) {
            return String::new();
        }
        lang::sentences([pr9::text::BUSY.s(), text::LIMITS_KEPT.s()])
    }
}

/// The settings groups replaced together through the store's journal, then applied at once through their links
/// (REQ-434, REQ-435, SAFE-405). `expect`: the generations the values were taken at (a group accepted since refuses
/// with [`backup::text::STALE`]). `committed` runs right after the files are in place, before anything is applied, so
/// the session takes the command data before any of its effects could save the old. The summon and history hotkeys
/// reach the program in the order that works; exchanged, both keep the values in effect (`backup::HotkeyOrder`). The
/// answer is the lines to add to the notice.
fn replace_settings(
    mut values: Vec<ft_prefs_core::groups::Value>,
    user: Option<&ft_launcher_core::user::UserData>,
    autostart: Option<bool>,
    mut expect: Vec<(Group, u64)>,
    screenshot: Option<ft_shot_core::settings::Settings>,
    committed: impl FnOnce(),
) -> Result<String, String> {
    use crate::storage::{Replacement, ReplaceError};
    use ft_prefs_core::backup::{self, HotkeyOrder};
    use ft_prefs_core::groups::Value;
    let not_written = || backup::text::NOT_WRITTEN.to_string();
    // PR 9's hold (04's integration): the journal writes `clipboard.json` with the three limits as stored now; the
    // run applies the wanted ones afterwards, once, through the engine's confirmed step ([`LimitsStep`]). Fix round 4,
    // M1: the clipboard file is guarded by the generation taken before the drain, so a value accepted from outside
    // after the copy below refuses the replacement (STALE) instead of being written over.
    let Some(clip_seen) = with(|a| a.store.accepted(Group::Clipboard)) else { return Err(not_written()) };
    expect.push((Group::Clipboard, clip_seen));
    drain_mailboxes();
    let Some(stored) = with(|a| a.clip) else { return Err(not_written()) };
    for v in &mut values {
        if let Value::Clipboard(c) = v {
            *c = ft_prefs_core::cliphold::Limits::of(&stored).on(*c);
        }
    }
    let Some((seam, summon_now, history_now)) = with(|a| (a.startup, a.table.row(HotkeySlot::Summon).stored, a.table.row(HotkeySlot::History).stored)) else {
        return Err(not_written());
    };
    let new_of = |values: &[Value]| {
        let summon = values.iter().find_map(|v| if let Value::Launcher(s) = v { Some(s.hotkey) } else { None }).unwrap_or(summon_now);
        let history = values.iter().find_map(|v| if let Value::Clipboard(c) = v { Some(c.hotkey) } else { None }).unwrap_or(history_now);
        (summon, history)
    };
    let (summon_new, history_new) = new_of(&values);
    let order = backup::hotkey_order(summon_now, history_now, summon_new, history_new);
    if order == HotkeyOrder::Swapped {
        log("settings replace: the summon and history hotkeys are exchanged; both keep the values in effect");
        for v in &mut values {
            match v {
                Value::Launcher(s) => s.hotkey = summon_now,
                Value::Clipboard(c) => c.hotkey = history_now,
                _ => {}
            }
        }
    }
    // J5a: applied once by the run, after its files; why it was not is told (J5b).
    let intent = autostart.map(|on| ft_prefs_core::journal::Intent { on });
    let mut why = None;
    let mut apply = |i: ft_prefs_core::journal::Intent| match apply_startup(seam, i.on) {
        Ok(()) => true,
        Err(w) => {
            why = Some(w);
            false
        }
    };
    let done = with(|a| {
        let replacement = Replacement { values, user, autostart: intent, expect };
        if let Some(next) = &screenshot {
            let text = a.screenshot.merge(a.store.dir(), next).map_err(ReplaceError::NotWritten)?;
            a.store.replace_with_shot(replacement, text, &mut apply)
        } else {
            a.store.replace(replacement, &mut apply)
        }
    });
    let result = match done {
        Some(Ok(c)) => {
            // L4: this flow wrote the record; it closes it after its result is reported ([`with_notices_held`]).
            FLOW.with(|f| f.set(Flow { wrote: true, ..f.get() }));
            c
        }
        Some(Err(e)) => {
            log(&format!("settings replace: {e:?}"));
            return Err(match e {
                ReplaceError::Refused(_) | ReplaceError::NotWritten(_) => not_written(),
                ReplaceError::InTheWay(name) => backup::text::in_the_way(&name),
                ReplaceError::Stale => backup::text::STALE.to_string(),
                ReplaceError::Unfinished => backup::text::UNFINISHED.to_string(),
                ReplaceError::Pending => backup::text::PENDING.to_string(),
                ReplaceError::Earlier(on) => backup::text::earlier_startup(on),
            });
        }
        None => return Err(not_written()),
    };
    let has_shot = screenshot.is_some();
    if let Some(next) = screenshot {
        shot_settings::imported(next);
    }
    committed();
    if order == HotkeyOrder::HistoryFirst {
        if let Some(c) = with(|a| a.clip_link.take()).flatten() {
            apply_clip_settings(c);
        }
    }
    // The links were posted to: applied now, so what follows sees the new values.
    drain_mailboxes();
    if has_shot {
        shot_settings::register();
    }
    // Review 13: a value the replacement left as it was is not adopted again (the table answers Same), so a row the
    // system refused earlier, such as a default another program held, is tried again here.
    retry_unavailable("settings replaced");
    if let Some(now) = general_current() {
        settings::general_changed(&now);
    }
    // Only now: what was replaced may have changed the language.
    let mut lines = String::new();
    if order == HotkeyOrder::Swapped {
        lines = backup::text::swapped(&hotkey_text(summon_new), &hotkey_text(history_new));
    }
    if let (Some(on), Some(false)) = (autostart, result.autostart) {
        lines = lang::sentences([lines, backup::text::autostart_not_applied(on, why == Some(backup::StartupNotApplied::Disabled))]);
    }
    Ok(lines)
}

/// What a button of the 数据 page asks for (REQ-433 to REQ-435).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BackupAsk {
    Export,
    Import,
    Restore,
}

/// One backup flow's state (fix round 3, L1 and L4).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Flow {
    /// A flow is open, from its first dialog to its last result.
    open: bool,
    /// The open flow's journal finished: the record is this flow's to close.
    wrote: bool,
    /// A record an earlier flow of this run left: what it saved was not confirmed on disk then.
    left_open: bool,
}

thread_local! {
    static FLOW: Cell<Flow> = const { Cell::new(Flow { open: false, wrote: false, left_open: false }) };
}

/// The open flow (L4); dropping it ends it.
struct FlowOpen;

impl FlowOpen {
    /// `None` while another flow is open: the caller does nothing, no dialog and no text.
    fn begin() -> Option<FlowOpen> {
        let f = FLOW.with(|c| c.get());
        if f.open {
            log("backup: another backup flow is open; this one does not start");
            return None;
        }
        FLOW.with(|c| c.set(Flow { open: true, wrote: false, ..f }));
        Some(FlowOpen)
    }
}

impl Drop for FlowOpen {
    fn drop(&mut self) {
        FLOW.with(|c| c.set(Flow { open: false, wrote: false, ..c.get() }));
    }
}

/// L1: a record an earlier flow of this run left open is closed once what that flow saved is on disk (the store's
/// flush asked again, at the start of the next flow; no timer). While it still is not, an import or a restore
/// (`replaces`) is refused as after an earlier run that is not finished; an export goes on.
fn earlier_record(replaces: bool) -> Result<(), String> {
    if !FLOW.with(|c| c.get().left_open) {
        return Ok(());
    }
    if with(|a| a.store.close_journal_on_disk(FLUSH_WITHIN)).unwrap_or(false) {
        log("backup: a record an earlier flow or the start of this run left is closed now");
        FLOW.with(|c| c.set(Flow { left_open: false, ..c.get() }));
        return Ok(());
    }
    if replaces {
        return Err(ft_prefs_core::backup::text::PENDING.to_string());
    }
    Ok(())
}

/// Runs one backup flow with the notices held (G2-2): whatever is announced meanwhile (a hotkey that is unavailable,
/// a file kept under another name) is joined with the flow's own line and placed once. The answer is the line;
/// empty when the user cancelled.
fn with_notices_held(flow: impl FnOnce() -> Result<String, String>) -> Result<String, String> {
    let held = hold_notices();
    let r = guarded("backup", flow).unwrap_or_else(|| Err(ft_prefs_core::backup::text::NOT_WRITTEN.to_string()));
    let line = match &r {
        Ok(t) | Err(t) => t.as_str(),
    };
    if held {
        release_notices((!line.is_empty()).then_some(line));
    } else if !line.is_empty() {
        show_notice(line);
    }
    // J5, L1, L4: what became of the startup entry is placed in the notice; only now does the journal this flow
    // finished go, and only once what the flow saved (the clipboard limits among it) is on disk. Not confirmed, it
    // stays: the next flow asks again ([`earlier_record`]), and a start before then says the limits may not have been
    // applied. A flow that wrote no record (a refusal, an export, a cancellation) closes nothing.
    if FLOW.with(|c| c.get().wrote) {
        let closed = with(|a| a.store.close_journal_on_disk(FLUSH_WITHIN)).unwrap_or(false);
        FLOW.with(|c| c.set(Flow { wrote: false, left_open: !closed, ..c.get() }));
    }
    r
}

/// A button of the 数据 page: the dialog for the file over `owner`, the confirm step through `confirm` (title, question,
/// confirming button; default 取消), then the flow. The answer is the line for the page and the notice; nothing at all
/// while another flow is open (L4).
pub fn backup_ui(ask: BackupAsk, owner: HWND, confirm: fn(&str, &str, &str) -> bool) -> settings::more::BackupLine {
    let Some(_open) = FlowOpen::begin() else { return settings::more::BackupLine::Busy };
    settings::more::BackupLine::Done(backup_ui_open(ask, owner, confirm))
}

fn backup_ui_open(ask: BackupAsk, owner: HWND, confirm: fn(&str, &str, &str) -> bool) -> Option<String> {
    use ft_prefs_core::backup::text;
    let dir = with(|a| a.store.dir().to_path_buf())?;
    if let Err(t) = earlier_record(ask != BackupAsk::Export) {
        let _ = with_notices_held(|| Err(t.clone()));
        return Some(t);
    }
    let confirm = |title: &'static str, ok: &'static str| move |q: &str| confirm(title, q, ok);
    let path = match ask {
        BackupAsk::Export => Some(crate::backup_dialogs::save_path(owner, &dir)?),
        BackupAsk::Import => Some(crate::backup_dialogs::open_path(owner, &dir)?),
        BackupAsk::Restore => None,
    };
    let r = with_notices_held(|| match (ask, &path) {
        (BackupAsk::Export, Some(p)) => export_backup(p, confirm(tr!("导出备份", "Export backup"), text::EXPORT_ANYWAY.s())),
        (BackupAsk::Import, Some(p)) => import_backup(p, confirm(tr!("导入备份", "Import backup"), text::IMPORT_YES.s())),
        _ => restore_defaults(confirm(tr!("恢复默认设置", "Restore default settings"), text::RESTORE_YES.s())),
    });
    let line = match r {
        Ok(t) | Err(t) => t,
    };
    (!line.is_empty()).then_some(line)
}

/// A command's name in a notice: a named action's display text, an entry's name, else its key.
fn command_name(key: &ft_launcher_core::catalog::EntryKey) -> String {
    if let Some(n) = key.named() {
        return n.row().display.to_string();
    }
    with(|a| a.session.entries().get(key).map(|i| i.entry.name.display.to_string())).flatten().unwrap_or_else(|| key.as_str().to_string())
}

/// Test builds only: [`WM_TEST_BACKUP`]. The low byte is the flow (1 export, 2 import, 3 restore); bit 8 answers the
/// confirm step with 取消 instead of the confirming button; 5 answers that another flow is open and nothing was done
/// (L4). An import changes the current directory to the backup's folder first, as the system's Open dialog may
/// (finding 6).
#[cfg(feature = "desktop-tests")]
fn test_backup(wp: usize) -> isize {
    // L4: another flow open, nothing at all; no result file is written.
    let Some(_open) = FlowOpen::begin() else { return 5 };
    let Some(dir) = with(|a| a.store.dir().to_path_buf()) else { return 0 };
    let path = std::fs::read_to_string(dir.join(crate::backup_dialogs::PATH_FILE)).map(|p| std::path::PathBuf::from(p.trim())).unwrap_or_else(|_| dir.join("backup.json"));
    let answer = wp & 0x100 == 0;
    let asked = std::cell::RefCell::new(String::new());
    let confirm = |q: &str| {
        *asked.borrow_mut() = q.to_string();
        answer
    };
    let r = match earlier_record(matches!(wp & 0xFF, 2 | 3)) {
        Err(t) => with_notices_held(|| Err(t)),
        Ok(()) => match wp & 0xFF {
            1 => with_notices_held(|| export_backup(&path, confirm)),
            2 => {
                // The change must happen for the test to say anything: one that fails is answered as such.
                if path.parent().is_none_or(|folder| std::env::set_current_dir(folder).is_err()) {
                    let _ = std::fs::write(dir.join("backup-result.txt"), "no-directory-change		");
                    return 4;
                }
                with_notices_held(|| import_backup(&path, confirm))
            }
            3 => with_notices_held(|| restore_defaults(confirm)),
            _ => return 0,
        },
    };
    let (code, word, text) = match &r {
        Ok(t) => (1, "ok", t.as_str()),
        Err(t) if t.is_empty() => (3, "cancelled", ""),
        Err(t) => (2, "refused", t.as_str()),
    };
    let _ = std::fs::write(dir.join("backup-result.txt"), format!("{word}	{text}	{}", asked.borrow()));
    code
}

/// The session takes the command data of an import, keeping recents and usage history (D3); then the user items'
/// paths are checked again, so one missing on this machine shows as invalid (01's REQ-32).
fn session_takes_command_data(c: ft_prefs_core::backup::CommandData) {
    dispatch(Event::Command(ft_launcher_core::session::Command::ReplaceCommandData { user_items: c.user_items, aliases: c.aliases, pinned: c.pinned }));
    let user_items = user_item_paths();
    with(|a| a.indexer.send(ToIndexer::Summoned { user_items }));
}

/// 导入备份 (REQ-434): the file read (at most the size cap and one byte) and checked whole, then `confirm` asked with
/// the question (default 取消), then replaced through the journal. The answer is the notice; an empty refusal means
/// the user cancelled.
fn import_backup(path: &std::path::Path, mut confirm: impl FnMut(&str) -> bool) -> Result<String, String> {
    use ft_prefs_core::backup::{self, ImportError};
    use ft_prefs_core::groups::Value;
    use std::io::Read;
    let oem = crate::hotkeys::layout_names();
    let refused = |e: ImportError| {
        log(&format!("backup: import refused: {e:?}"));
        backup::text::refused(&e, &oem)
    };
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .and_then(|f| f.take(backup::SIZE_CAP + 1).read_to_end(&mut bytes))
        .map_err(|e| refused(ImportError::Unread(e.to_string())))?;
    let (b, section) = backup::decode_with_screenshot(&bytes).map_err(refused)?;
    let screenshot = section.as_deref().map(|s| shot_settings::validate_import(&b, s)).transpose().map_err(refused)?;
    let Some(limits) = LimitsStep::of(&b.clipboard) else { return Err(backup::text::NOT_WRITTEN.to_string()) };
    let base = if limits.removes() { backup::text::IMPORT_ASK_REMOVING } else { backup::text::IMPORT_ASK };
    if !confirm(&lang::sentences([base.s(), &limits.ask_line()])) {
        return Err(String::new());
    }
    let Some(live) = with(|a| a.session.user().clone()) else { return Err(backup::text::NOT_WRITTEN.to_string()) };
    let user = b.commands.apply_to(&live);
    let values = vec![Value::Launcher(b.launcher.clone()), Value::Clipboard(b.clipboard), Value::Actions(b.actions.clone()), Value::Preferences(b.prefs.clone())];
    let commands = b.commands.clone();
    // M1: refused when the clipboard settings were accepted from outside after the replacement read them.
    let lines = replace_settings(values, Some(&user), Some(b.autostart), Vec::new(), screenshot, move || session_takes_command_data(commands))
        .map_err(|t| if t == backup::text::STALE { backup::text::IMPORT_STALE.to_string() } else { t })?;
    let kept = limits.apply(&mut confirm);
    log("backup: imported");
    Ok(lang::sentences([backup::text::IMPORTED.s(), &lines, &kept]))
}

/// 恢复默认设置 (REQ-435): every setting to its default and the startup entry off (D2); kept: the disabled set,
/// command hotkeys, search engines and the do-not-summon list (D11). `confirm` is asked first (default 取消). The kept
/// values are taken after it, from the values in effect, with the generations they were accepted at, and the
/// replacement is refused if one was accepted since (finding 11): then they are taken again, once. The D11 lines come
/// from the hotkey table after the replacement (review 13). The clipboard history's limits go to their defaults through PR 9's confirmed step after the
/// files, with the count the confirm step names ([`LimitsStep`]). The answer is the notice; an empty refusal means
/// the user cancelled.
fn restore_defaults(mut confirm: impl FnMut(&str) -> bool) -> Result<String, String> {
    use ft_prefs_core::backup;
    use ft_prefs_core::groups::Value;
    // The defaults' clipboard limits, for the count the confirm step names.
    let Some((actions, prefs)) = with(|a| (a.session.action_settings().clone(), a.prefs.clone())) else { return Err(backup::text::NOT_WRITTEN.to_string()) };
    let defaults = backup::restore_defaults(&actions, &prefs, settings::hotkeys::default_of(HotkeySlot::Summon), settings::hotkeys::default_of(HotkeySlot::History));
    let Some(limits) = LimitsStep::of(&defaults.clipboard) else { return Err(backup::text::NOT_WRITTEN.to_string()) };
    let base = if limits.removes() { backup::text::RESTORE_ASK_REMOVING } else { backup::text::RESTORE_ASK };
    if !confirm(&lang::sentences([base.s(), &limits.ask_line()])) {
        return Err(String::new());
    }
    for attempt in 0..2 {
        // The generations first, then the values: a value accepted after the generations were read refuses.
        let Some(expect) = with(|a| vec![(Group::Actions, a.store.accepted(Group::Actions)), (Group::Preferences, a.store.accepted(Group::Preferences))]) else {
            return Err(backup::text::NOT_WRITTEN.to_string());
        };
        drain_mailboxes();
        let Some((actions, prefs)) = with(|a| (a.session.action_settings().clone(), a.prefs.clone())) else { return Err(backup::text::NOT_WRITTEN.to_string()) };
        let r = backup::restore_defaults(&actions, &prefs, settings::hotkeys::default_of(HotkeySlot::Summon), settings::hotkeys::default_of(HotkeySlot::History));
        let values = vec![Value::Launcher(r.launcher), Value::Clipboard(r.clipboard), Value::Actions(r.actions), Value::Preferences(r.prefs)];
        match replace_settings(values, None, Some(r.autostart), expect, None, || {}) {
            Err(t) if t == backup::text::STALE && attempt == 0 => log("restore defaults: a kept value changed meanwhile; taken again"),
            Err(t) => return Err(t),
            Ok(lines) => {
                // D11 (the owner's main plan, review 13): the restored summon and history were adopted before the
                // command list, each taking its value from a command row that held it; that row stays in the list,
                // unregistered and shown unavailable. The notice names the rows the table holds so, read from it.
                let clashes: Vec<String> = with(|a| {
                    backup::taken_by_globals(&a.table)
                        .into_iter()
                        .filter_map(|(i, of_history)| a.table.commands().get(i).map(|c| (i, c.row.stored, c.target.key().clone(), of_history)))
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default()
                .into_iter()
                .map(|(i, hk, key, of_history)| backup::text::restore_clash(i, &hotkey_text(hk), &command_name(&key), of_history))
                .collect();
                let kept = limits.apply(&mut confirm);
                log(&format!("restore defaults: done; {} command hotkeys clash", clashes.len()));
                return Ok(lang::sentences([backup::text::RESTORED.s(), &lines, &lang::sentences(&clashes), &kept]));
            }
        }
    }
    Err(backup::text::STALE.to_string())
}

/// The hub of the 常规 page (04's PR 3, 8.2): one click, applied against the values the page showed, under the
/// store's generation so an outside edit of `preferences.json` is never overwritten; the answer is what the page
/// shows next.
fn general_apply(edit: settings::GeneralEdit, shown: &settings::GeneralNow) -> settings::GeneralDone {
    use settings::{GeneralDone, GeneralEdit};
    let refused = |reason: String| GeneralDone::Refused { reason, now: general_current().unwrap_or_else(|| shown.clone()) };
    let Some(seen) = with(|a| a.store.accepted(Group::Preferences)) else { return refused(settings::general::text::NOT_SAVED.to_string()) };
    drain_mailboxes();
    let Some(now) = general_current() else { return refused(settings::general::text::NOT_SAVED.to_string()) };
    if now != *shown {
        log("settings: a 常规 click was made on values that had changed; nothing written");
        return GeneralDone::Stale(now);
    }
    // Q6 a, against the entry as read now: an entry the system switched off is not switched on from here.
    if edit == GeneralEdit::Autostart(true) && settings::general::system_disabled(&now) {
        log("settings: 开机启动 is switched off by the system; the click does nothing");
        return GeneralDone::Refused { reason: settings::general::note(&now).1.to_string(), now };
    }
    match edit {
        GeneralEdit::Tray(_) | GeneralEdit::Language(_) => {
            let mut seen = seen;
            for attempt in 0..2 {
                let Some(saved) = with(|a| {
                    let mut p = a.prefs.clone();
                    if let GeneralEdit::Tray(on) = edit {
                        p.tray = on;
                    }
                    if let GeneralEdit::Language(l) = edit {
                        p.language = l;
                    }
                    a.store.save_unless_accepted_since(ft_prefs_core::groups::Value::Preferences(p.clone()), seen).map(|()| p)
                }) else {
                    return refused(settings::general::text::NOT_SAVED.to_string());
                };
                match saved {
                    Ok(p) => {
                        with(|a| a.prefs = p);
                        tray_sync();
                        language_sync();
                        break;
                    }
                    Err(crate::storage::SaveRefusal::Stale { now: fresh }) if attempt == 0 => {
                        // An outside edit was accepted after the generation was read: it is applied first, then the
                        // click is merged onto it once more, unless the edit changed what the page showed.
                        log("settings: preferences.json changed under the 常规 click; looked at again");
                        seen = fresh;
                        drain_mailboxes();
                        let Some(now) = general_current() else { return refused(settings::general::text::NOT_SAVED.to_string()) };
                        if now != *shown {
                            return GeneralDone::Stale(now);
                        }
                    }
                    Err(crate::storage::SaveRefusal::Stale { .. }) => {
                        drain_mailboxes();
                        return GeneralDone::Stale(general_current().unwrap_or_else(|| shown.clone()));
                    }
                    Err(crate::storage::SaveRefusal::Refused(e)) => {
                        log(&format!("settings: preferences not saved ({e:?})"));
                        return refused(settings::general::text::NOT_SAVED.to_string());
                    }
                }
            }
        }
        GeneralEdit::Autostart(on) => {
            let Some(seam) = with(|a| a.startup).flatten() else { return refused(settings::general::text::NOT_PROVIDED.to_string()) };
            let result = if on {
                match std::env::current_exe() {
                    Err(e) => {
                        log(&format!("startup: the program's own path is unknown ({e})"));
                        Err(StartupError::Unavailable)
                    }
                    Ok(exe) => match ft_prefs_core::startup::command_line(&exe) {
                        Err(ft_prefs_core::startup::TooLong) => return refused(settings::general::text::TOO_LONG.to_string()),
                        Ok(command) => seam.write(&command),
                    },
                }
            } else {
                seam.remove()
            };
            log(&format!("startup: {} -> {result:?}", if on { "write" } else { "remove" }));
            if let Err(e) = result {
                let reason = match e {
                    StartupError::Refused(code) => settings::general::text::write_refused(code),
                    StartupError::DevelopmentBuild => settings::general::text::DEVELOPMENT_BUILD.to_string(),
                    StartupError::Unavailable => settings::general::text::write_refused(0),
                    StartupError::NotProvided => settings::general::text::NOT_PROVIDED.to_string(),
                };
                return refused(reason);
            }
        }
    }
    let now = general_current().unwrap_or_else(|| shown.clone());
    settings::general_changed(&now);
    write_test_state();
    GeneralDone::Applied(now)
}

/// At the end of the Windows session: only what the save needs, and nothing whose wait has no bound, until `until`.
/// Launch and action outcomes (recent entries, learning) and new launcher settings go through the session, which only
/// computes; of what it asks for, only the saves are applied ([`drain_effects`]): nothing is painted, no step is
/// reported shown, no window is shown, hidden or moved, no notice, no hotkey registration, and no focus is handed
/// back. Clipboard settings and the history's answers go through the clipboard engine, whose calls wait without a
/// limit, and action settings save nothing of the launcher's: they are left. Once `until` passes, what is left waits
/// and the flush gets what time remains, which may be none.
fn drain_for_save(until: Instant) {
    let Some((outcomes, acted, settings)) = with(|a| (a.launched.drain(), a.acted.drain(), a.settings_link.take())) else { return };
    let mut events: Vec<Event> = outcomes.into_iter().map(|(ticket, outcome)| Event::LaunchFinished { ticket, outcome }).collect();
    events.extend(acted.into_iter().map(|(ticket, outcome)| Event::ActionFinished { ticket, outcome }));
    if let Some(mut s) = settings {
        // A hotkey equal to the history's keeps the earlier one, as when the settings are applied (02's REQ-249).
        if with(|a| a.table.refuses(HotkeySlot::Summon, s.hotkey).is_some()).unwrap_or(false) {
            s.hotkey = with(|a| a.table.row(HotkeySlot::Summon).stored).unwrap_or(s.hotkey);
        }
        events.push(Event::SettingsChanged(s));
    }
    with(|a| {
        let now = a.start.elapsed().as_millis() as u64;
        let (saves, stopped) = drain_effects(&mut a.session, now, events, || Instant::now() >= until);
        if stopped {
            log("the Windows session ends; outcomes left unapplied at the deadline");
        }
        for e in saves {
            match e {
                Effect::SaveSettings => a.store.save_settings(a.session.settings()),
                Effect::SaveUserData => a.store.save_user_data(a.session.user()),
                _ => {}
            }
        }
    });
}

/// What the end-of-session drain does with `events`: each goes to `session` in turn, `past` is asked before each,
/// and once it says the deadline has passed the rest are left. Settings equal to the session's are not handed on.
/// Of the effects, only `SaveSettings` and `SaveUserData` are kept, each once; nothing else, a paint among them, is
/// applied. Returns the saves and whether the deadline stopped the drain. A panic in the session costs its event only.
fn drain_effects(session: &mut Session, now: u64, events: Vec<Event>, mut past: impl FnMut() -> bool) -> (Vec<Effect>, bool) {
    let mut saves = Vec::new();
    for event in events {
        if past() {
            return (saves, true);
        }
        if matches!(&event, Event::SettingsChanged(s) if s == session.settings()) {
            continue;
        }
        for e in guarded("session event", || session.handle(now, event)).unwrap_or_default() {
            if matches!(e, Effect::SaveSettings | Effect::SaveUserData) && !saves.contains(&e) {
                saves.push(e);
            }
        }
    }
    (saves, false)
}

/// An action's outcome. A failed one opened nothing, so the window in front at its summon gets the focus back
/// (REQ-306) when [`gives_focus_back`] says so. The log has the ticket and the outcome only: an address, a search
/// text or a path is the user's.
fn action_finished(ticket: u64, outcome: ActionOutcome) {
    log(&format!("action {ticket}: {outcome:?}"));
    let found = with(|a| a.running.remove(&ticket).map(|s| (s, a.showings, a.surface.shown().is_none()))).flatten();
    if let (ActionOutcome::Failed(_), Some((s, showings, hidden))) = (outcome, found) {
        // SAFETY: a plain query on a window handle.
        let exists = unsafe { IsWindow(Some(s.window)).as_bool() };
        // SAFETY: a plain query.
        let fg = unsafe { GetForegroundWindow() };
        if gives_focus_back(s.showings, showings, hidden, exists) && !user_moved_to_settings(fg, s.window) {
            // SAFETY: handing the foreground to a window that exists.
            let back = unsafe { SetForegroundWindow(s.window).as_bool() };
            trace(|| format!("action {ticket} failed: {} given the foreground {back}", describe(s.window)));
        }
    }
    dispatch(Event::ActionFinished { ticket, outcome });
}

/// Whether a failed action gives the focus back to the window in front at its summon (amendment 4): only when the
/// surface has not been shown since the action started (`started` against `now`, counted by [`is_showing`]), it is
/// hidden, and the window still exists. Any showing since, of the launcher or the history, means the user has moved
/// on.
fn gives_focus_back(started: u64, now: u64, hidden: bool, window_exists: bool) -> bool {
    started == now && hidden && window_exists
}

/// Whether a late failure keeps the foreground where it is (04-preferences' D9): the settings window is in front and
/// it is not the window in front at the summon, so the user went there after the action started.
fn keeps_front(settings_in_front: bool, front_is_origin: bool) -> bool {
    settings_in_front && !front_is_origin
}

fn user_moved_to_settings(fg: HWND, origin: HWND) -> bool {
    keeps_front(crate::dialogs::works_like_another(fg), fg == origin)
}

/// Whether a surface event is a showing; each one cancels the focus restore of the actions started before it.
fn is_showing(event: &surface::Event<HWND>) -> bool {
    matches!(event, surface::Event::Shown { .. })
}

/// 03's settings, from the link or `actions.json`, applied without a restart (spec 2.8).
fn apply_action_settings(s: ActionSettings) {
    // The tap follows the bring-in time at once: off drops what it keeps, a shorter time drops what is now too old.
    with(|a| a.tap.want(s.bring_in.limit()));
    if with(|a| *a.session.action_settings() != s).unwrap_or(false) {
        dispatch(Event::ActionSettingsChanged(s));
        settings::more::refresh();
    }
}

/// New settings, from the link or the settings file, applied without a restart (REQ-60). A hotkey equal to the
/// history's is refused with a notice and the earlier one stays (02's REQ-249).
fn apply_settings(mut s: ft_launcher_core::settings::Settings) {
    let Some((refused, stored)) = with(|a| (a.table.refuses(HotkeySlot::Summon, s.hotkey), a.table.row(HotkeySlot::Summon).stored)) else { return };
    if refused.is_some() {
        show_notice(&equal_hotkeys_text(s.hotkey, false));
        s.hotkey = stored;
    }
    let changed = with(|a| *a.session.settings() != s).unwrap_or(false);
    if changed {
        dispatch(Event::SettingsChanged(s.clone()));
        // The settings window shows the values in effect, in every field with nothing typed or waiting (REQ-406).
        if let Some(now) = with(|a| a.session.settings().clone()) {
            settings::changed(&settings::Current { launcher: now });
        }
    }
    // The history follows the launcher's 呼出位置 (REQ-257).
    let history = with(|a| {
        let mut h = *a.history.session.settings();
        h.position = s.summon_position;
        (h != *a.history.session.settings()).then_some(h)
    })
    .flatten();
    if let Some(h) = history {
        history_dispatch(clip::Event::SettingsChanged(h));
    }
}

/// A window was dragged: 呼出位置 is the remembered one from now on (01's REQ-11), saved, shown and followed as a change made on
/// the page; nothing is saved when it was that already.
fn remember_from_now() {
    let Some(s) = with(|a| after_drag(a.settings_link.take(), a.session.settings())) else { return };
    apply_settings(s);
}

/// The settings once a window was dragged. Those that still wait to be applied come with it, or they would undo it later.
fn after_drag(
    waiting: Option<ft_launcher_core::settings::Settings>,
    now: &ft_launcher_core::settings::Settings,
) -> ft_launcher_core::settings::Settings {
    ft_launcher_core::settings::Settings {
        summon_position: ft_launcher_core::settings::SummonPosition::Remembered,
        ..waiting.unwrap_or_else(|| now.clone())
    }
}

/// Destroys what a partial setup created, unless disarmed.
struct SetupGuard {
    instance: HINSTANCE,
    classes: Vec<HSTRING>,
    windows: Vec<HWND>,
    armed: bool,
}

impl Drop for SetupGuard {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        // SAFETY: destroying windows and unregistering classes this setup made, in reverse order.
        unsafe {
            for w in self.windows.iter().rev() {
                let _ = DestroyWindow(*w);
            }
            for c in &self.classes {
                let _ = UnregisterClassW(c, Some(self.instance));
            }
        }
    }
}

fn create_windows() -> Option<Handles> {
    // SAFETY: class registration and window creation for this thread; strings outlive the calls; a failure
    // part way is undone by the guard.
    unsafe {
        let instance: HINSTANCE = GetModuleHandleW(None).ok()?.into();
        let mut guard = SetupGuard { instance, classes: Vec::new(), windows: Vec::new(), armed: true };
        let cursor = LoadCursorW(None, IDC_ARROW).unwrap_or_default();
        let class = HSTRING::from(instance::CLASS);
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(window_proc),
            hInstance: instance,
            hCursor: cursor,
            lpszClassName: PCWSTR(class.as_ptr()),
            ..Default::default()
        };
        if RegisterClassExW(&wc) == 0 {
            return None;
        }
        guard.classes.push(class.clone());
        let notice_class = HSTRING::from(NOTICE_CLASS);
        let nc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(notice_proc),
            hInstance: instance,
            hCursor: cursor,
            lpszClassName: PCWSTR(notice_class.as_ptr()),
            ..Default::default()
        };
        if RegisterClassExW(&nc) == 0 {
            return None;
        }
        guard.classes.push(notice_class.clone());
        // A tool window has no taskbar button and no Alt+Tab entry (REQ-09). It is created without its name;
        // `run` names it once the hotkey is registered, so nothing finds it before it can be summoned.
        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            &class,
            w!(""),
            WS_POPUP | WS_CLIPCHILDREN,
            0,
            0,
            640,
            56,
            None,
            None,
            Some(instance),
            None,
        )
        .ok()?;
        guard.windows.push(hwnd);
        let notice = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
            &notice_class,
            w!("FinalTools"),
            WS_POPUP | WS_BORDER,
            0,
            0,
            100,
            40,
            None,
            None,
            Some(instance),
            None,
        )
        .ok()?;
        guard.windows.push(notice);
        // Rounded as the other borderless windows are, where the system does it.
        let round = DWMWCP_ROUND;
        let _ = DwmSetWindowAttribute(notice, DWMWA_WINDOW_CORNER_PREFERENCE, std::ptr::from_ref(&round).cast(), std::mem::size_of_val(&round) as u32);
        guard.armed = false;
        Some(Handles { hwnd, notice, input: HWND::default(), history: HWND::default() })
    }
}

/// Paths of the user items, for the existence check the indexer makes (REQ-32).
fn user_item_paths() -> Vec<(EntryKey, String)> {
    with(|a| a.session.user().user_items.iter().map(|u| (EntryKey::for_user_item(&u.path), u.path.clone())).collect())
        .unwrap_or_default()
}

/// One event through the session, then its effects, in order. A panic while the session handles the event,
/// or while an effect is applied, is caught and logged.
fn dispatch(event: Event) {
    dispatch_counted(event);
}

/// For an add or removal, count the change in the same step, before any effect can re-enter the app.
/// A dropped or panicking session event has no count.
fn dispatch_counted(event: Event) -> Option<usize> {
    // 04's 指令 page shows what these change: the catalog, the user items, the user data, the actions and the
    // disabled set; it is read again after them, if it is shown.
    let commands = matches!(
        event,
        Event::CatalogReady(_) | Event::UserItemsChecked(_) | Event::Command(_) | Event::ActionSettingsChanged(_) | Event::DisabledEntries(_)
    );
    let mut changed = None;
    let effects = with(|a| {
        let now = a.start.elapsed().as_millis() as u64;
        let marks = changes_marks(a, &event);
        let before = a.session.user().user_items.len();
        let mut effects = guarded("session event", || a.session.handle(now, event));
        changed = effects.as_ref().map(|_| before.abs_diff(a.session.user().user_items.len()));
        // In the same step as the change: nothing runs between the session's change and the revision's advance.
        advance_revision(marks, effects.as_deref());
        // 11-notes' REQ-1131: before a frame can show the results without the notes.
        if let Some(effects) = &mut effects {
            effects.extend(guarded("notes found", || find_notes(&mut a.session, now)).unwrap_or_default());
        }
        // 08-plugins: the plug-in rows for the text as it is now take their lines from the session's.
        let rows = plugin_lines(a);
        a.session.set_reserved_lines(rows);
        effects
    })
    .flatten()
    .unwrap_or_default();
    cover_with_step();
    for e in effects {
        if guarded("effect", || apply(e)).is_none() {
            break;
        }
    }
    gui::refresh();
    show_step();
    // A target that went or came back (a scan, a removed user item, a disabled entry): the marks on 快捷键 (REQ-419).
    if settings::shows_hotkeys() {
        cmd_hotkeys_publish();
    }
    if commands {
        let _ = guarded("commands page", settings::commands_changed);
    }
    write_test_state();
    changed
}

/// Gives the session the notes that match its text, when it needs them.
fn find_notes(session: &mut Session, now: u64) -> Vec<Effect> {
    let Some(text) = session.notes_wanted().map(str::to_owned) else { return Vec::new() };
    let notes = notes::find(&text);
    session.handle(now, Event::NotesFound { text, notes })
}

/// The chip's label for what is attached.
fn chip_label(a: &App) -> Option<String> {
    a.session.attachment().map(chip::label)
}

/// A confirm step that opened and has not been reported shown is drawn with the next frame, and the window reports
/// it once that frame is on the screen ([`gui`]'s `presented`); until then a frame is asked for again every
/// [`STEP_PAINT_MS`], and a step never drawn can never be chosen (03's REQ-311).
fn show_step() {
    if with(|a| a.session.confirm_unshown().filter(|s| a.reported_step != Some(*s))).flatten().is_none() {
        return;
    }
    gui::refresh();
    // SAFETY: a timer on our own window.
    unsafe {
        SetTimer(Some(handles().hwnd), STEP_PAINT_TIMER, STEP_PAINT_MS, None);
    }
}

/// Which step a frame reports shown: the unshown step it drew, once the whole frame was drawn and composed on the
/// screen, and only once.
fn step_to_report(drew: Option<u64>, frame_drawn: bool, composed: bool, reported: Option<u64>) -> Option<u64> {
    drew.filter(|s| frame_drawn && composed && reported != Some(*s))
}

/// Which front rows a frame reports shown: the unmarked ones it drew, once the whole frame was drawn and composed on
/// the screen, each `(generation, rows)` pair once.
fn front_to_report(drew: Option<(u64, u8)>, frame_drawn: bool, composed: bool, reported: Option<(u64, u8)>) -> Option<(u64, u8)> {
    drew.filter(|f| frame_drawn && composed && reported != Some(*f))
}

/// The window in front for this showing (03's 1.2, 02's original-window rule): from hidden or from the history, the
/// window the focus goes back to; in a summon while the launcher shows, the foreground window when it is another
/// program's, else none.
fn front_of(was: Option<Mode>, fg: Foreground<HWND>, origin: Option<HWND>) -> Option<HWND> {
    match (was, fg) {
        (Some(Mode::Launcher), Foreground::Other(w)) => Some(w),
        (Some(Mode::Launcher), _) => None,
        _ => origin,
    }
}

/// The window in front at this summon: any other window is known at once; a File Explorer window's folder is read
/// on a helper thread, one read at a time ([`Reads`]).
fn front_at_summon(w: HWND) {
    let key = match classify(w) {
        Classified::Other(window) => {
            dispatch(Event::Front(Some(window)));
            return;
        }
        Classified::FileManager { key, .. } => key,
    };
    let Some(decided) = with(|a| {
        let finished = a.front_answer.lock().ok().and_then(|mut s| s.take());
        a.reads.summon(a.showings, key, Instant::now(), finished.as_ref())
    }) else {
        return;
    };
    match decided {
        OnSummon::Start => start_read(key),
        OnSummon::Wait => {}
        OnSummon::NoAnswer => dispatch(Event::Front(Some(file_manager(Err(Unread::NoAnswer))))),
    }
}

fn file_manager(folder: Result<String, Unread>) -> FrontWindow {
    FrontWindow { program: "explorer.exe".into(), kind: WindowKind::FileManager { folder } }
}

/// Starts the read of window `key`'s folder and the timer for its deadline. A read that cannot be started ends at
/// once as not answering.
fn start_read(key: crate::front::Key) {
    let hwnd = handles().hwnd;
    let Some((answer, Some(read))) = with(|a| (a.front_answer.clone(), a.reads.read_id())) else { return };
    let window = hwnd.0 as isize;
    let slot = answer.clone();
    let spawned = std::thread::Builder::new().name("front-read".into()).spawn(move || {
        let (h, pid, tid) = key;
        let folder = guarded("front read", || ft_actions_win::folder_of(h, pid, tid)).unwrap_or(Err(Unread::NoPath));
        if !crate::front::leave(&slot, read, folder, Instant::now(), || post_to(window, WM_FRONT_READ)) {
            log("front read: its message could not be posted; the answer is dropped");
        }
    });
    if spawned.is_err() {
        if let Ok(mut s) = answer.lock() {
            *s = Some(crate::front::Done { read, folder: Some(Err(Unread::NoAnswer)), at: Instant::now() });
        }
        front_read();
        return;
    }
    arm_read_timer();
}

/// The timer of the running read, armed while one runs: at its deadline, then every [`crate::front::LOOK_EVERY`], so a
/// read that ended without its message is noticed and a showing waiting behind it starts its own.
fn arm_read_timer() {
    let hwnd = handles().hwnd;
    let now = Instant::now();
    let left = with(|a| a.reads.next_look(now)).flatten().map(|d| d.saturating_duration_since(now));
    // SAFETY: a timer on our own window.
    unsafe {
        match left {
            Some(left) => {
                SetTimer(Some(hwnd), FRONT_READ_TIMER, (left.as_millis() as u32).max(1), None);
            }
            None => {
                let _ = KillTimer(Some(hwnd), FRONT_READ_TIMER);
            }
        }
    }
}

/// A read ended: its answer goes to its showing when that showing still shows and has none, and the showing waiting
/// for it starts its own read. With no finished read left (its answer was taken at a summon or a deadline), a late
/// message does nothing.
fn front_read() {
    let Some((done, ended)) = with(|a| {
        let done = a.front_answer.lock().ok().and_then(|mut s| s.take())?;
        let shown = a.surface.shown() == Some(Mode::Launcher) && a.session.visible();
        let ended = a.reads.ended(&done, a.showings, shown, Instant::now());
        Some((done, ended))
    })
    .flatten() else {
        return;
    };
    match (ended.give, done.folder) {
        (Give::Folder, Some(folder)) => dispatch(Event::Front(Some(file_manager(folder)))),
        (Give::Folder | Give::NoAnswer, _) => dispatch(Event::Front(Some(file_manager(Err(Unread::NoAnswer))))),
        (Give::Nothing, _) => {}
    }
    match ended.next {
        Some(key) => start_read(key),
        None => arm_read_timer(),
    }
}

/// The running read's timer: at its deadline its showing is told File Explorer did not answer, unless the read
/// finished and its message is still queued or lost; then it ends now, judged by the time it finished. A read that
/// took its finish time in time but had not published it yet is answered no answer here: it fails safe.
fn front_read_late() {
    if with(|a| a.front_answer.lock().is_ok_and(|s| s.is_some())).unwrap_or(false) {
        front_read();
        return;
    }
    let late = with(|a| {
        let shown = a.surface.shown() == Some(Mode::Launcher) && a.session.visible();
        a.reads.timeout(a.showings, shown, Instant::now())
    })
    .flatten();
    if late.is_some() {
        dispatch(Event::Front(Some(file_manager(Err(Unread::NoAnswer)))));
    }
    arm_read_timer();
}

/// One event through the surface, then its effects, in order. `at` is where a summon it hands to a session
/// places the window; only `Hotkey` and `Summon` hand one on.
fn surface_step(event: surface::Event<HWND>, at: Option<PlaceInput>) {
    surface_step_for(event, at, false);
}

fn surface_step_for(event: surface::Event<HWND>, at: Option<PlaceInput>, extension: bool) {
    let effects = with(|a| {
        if is_showing(&event) {
            a.showings += 1;
            SHOWINGS.store(a.showings, std::sync::atomic::Ordering::SeqCst);
        }
        a.surface.handle(event)
    })
    .unwrap_or_default();
    for e in effects {
        apply_surface(e, at, extension);
    }
}

fn apply_surface(effect: surface::Effect<HWND>, at: Option<PlaceInput>, extension: bool) {
    match effect {
        surface::Effect::Deliver { mode: Mode::Launcher, input } => {
            let event = match (input, at) {
                (Input::Hotkey { focused }, Some(at)) => Event::Hotkey { focused, at },
                // A second start summons at `at` whatever the window shows, which is what `Summon` asks.
                (Input::Summon, Some(at)) => Event::SecondInstance { at },
                // The session hides without giving the focus back.
                (Input::Replaced, _) => Event::Deactivated,
                (_, None) => {
                    log("surface: a summon without a place; nothing summoned");
                    return;
                }
            };
            bring_in_then(event);
        }
        surface::Effect::Deliver { mode: Mode::History, input } => {
            let hidden = !with(|a| a.history.session.visible()).unwrap_or(false);
            let event = match (input, at) {
                (Input::Hotkey { focused }, Some(at)) => clip::Event::Hotkey { focused, at },
                // The other half of a switch (REQ-255): the history is hidden, so its hotkey summons it.
                (Input::Summon, Some(at)) => clip::Event::Hotkey { focused: false, at },
                (Input::Replaced, _) => clip::Event::Replaced,
                (_, None) => {
                    log("surface: a summon without a place; nothing summoned");
                    return;
                }
            };
            if hidden && !matches!(event, clip::Event::Replaced) {
                // A summon: what the clipboard holds now is collected first (plan 1.4), then the list is read.
                if let Some(e) = with(|a| a.history.engine.clone()).flatten() {
                    e.catch_up();
                }
                if let Some(items) = with(|a| a.history.load()) {
                    history_dispatch(clip::Event::HistoryChanged(items));
                }
            }
            history_dispatch(event);
        }
        surface::Effect::Refused { .. } => log("hotkey: the summon gate refused"),
        surface::Effect::Hide(how) => hide_window(how, extension),
    }
}

/// 03's REQ-325: for a summon that may bring the last copy in, the copy is taken from the tap and handed to the
/// session right before the summon. The summon's moment is the time of the message being handled (`WM_HOTKEY` or
/// `WM_SECOND_INSTANCE`, both posted), on the clock the copy's update message carries.
fn bring_in_then(event: Event) {
    let summons = matches!(event, Event::Hotkey { .. } | Event::SecondInstance { .. });
    let tap = with(|a| (summons && a.session.may_bring_in()).then(|| a.tap.clone())).flatten();
    let summon = gui::message_time();
    if let Some(offered) = tap.and_then(|t| t.take(summon)) {
        let content = match offered.content {
            Brought::Text(t) => Attachment::text(t),
            Brought::Files(p) => Attachment::Files(p),
        };
        #[cfg(feature = "desktop-tests")]
        with(|a| a.brought_age = Some(offered.age_ms));
        dispatch(Event::LastCopy(Copied { age_ms: offered.age_ms, content }));
    }
    dispatch(event);
}

/// A paste key with files on the clipboard (03's REQ-328): the request for the clipboard number seen now. When no
/// reader is out, one starts and reads through 02's stages ② to ④; its answer comes back as `WM_PASTED`. A reader
/// already out serves this request, under the settings in force at this key, when its read ends. The window never
/// waits.
fn start_paste() {
    let number = tap::clipboard_number();
    let Some((slot, settings)) = with(|a| (a.paste.clone(), a.clip)) else { return };
    let Some(first) = slot.want(number, settings) else { return };
    let hwnd = handles().hwnd.0 as isize;
    let reader = slot.clone();
    let spawned = std::thread::Builder::new().name("paste".into()).spawn(move || {
        if reader.serve(first, tap::read_files_for_paste) && !post_to(hwnd, WM_PASTED) {
            log("paste: answer kept; its message could not be posted");
        }
    });
    if spawned.is_err() {
        slot.abandon();
        log("paste: the reader could not be started");
    }
}

fn post_to(hwnd: isize, msg: u32) -> bool {
    // SAFETY: posting to a window of this process.
    unsafe { PostMessageW(Some(HWND(hwnd as *mut _)), msg, WPARAM(0), LPARAM(0)) }.is_ok()
}

/// The paste reader's answer: it attaches only while the launcher shows; taking it ends the request either way.
/// Nothing of the paths is logged.
fn pasted() {
    let files = with(|a| {
        let shows = a.surface.shown() == Some(Mode::Launcher) && a.session.visible();
        a.paste.take().filter(|_| shows)
    })
    .flatten();
    if let Some(paths) = files {
        #[cfg(feature = "desktop-tests")]
        with(|a| a.brought_age = None);
        dispatch(Event::Pasted(PastedPaths(paths)));
    }
}

/// Hands the foreground on as the surface says, then hides the window.
fn hide_window(how: surface::Hide<HWND>, extension: bool) {
    let h = handles();
    // SAFETY: handing the foreground on and hiding our own window; no borrow is held.
    unsafe {
        match how {
            surface::Hide::Restore(origin) => {
                let back = origin.is_some_and(|w| IsWindow(Some(w)).as_bool() && SetForegroundWindow(w).as_bool());
                trace(|| format!("hide: previous window {} given the foreground {back}", describe(origin.unwrap_or_default())));
            }
            // The supervisor grants permission only to its own child before sending Run.
            surface::Hide::Release if extension => {}
            surface::Hide::Release => {
                // The entry about to be opened may take the foreground (REQ-77).
                let _ = AllowSetForegroundWindow(ASFW_ANY);
                trace(|| "hide: for a launch or a click elsewhere".into());
            }
        }
        let _ = ShowWindow(h.input, SW_HIDE);
        let _ = ShowWindow(h.history, SW_HIDE);
    }
}

/// The foreground window now, as the surface sees it.
fn foreground() -> Foreground<HWND> {
    // SAFETY: plain query.
    let fg = unsafe { GetForegroundWindow() };
    if fg.is_invalid() {
        Foreground::None
    } else if counts_as_ours(fg) {
        Foreground::Ours(fg)
    } else {
        Foreground::Other(fg)
    }
}

fn apply(effect: Effect) {
    let h = handles();
    let panel_open = matches!(effect, Effect::Show { .. } | Effect::SetText(_)) && with(|a| a.plugins.is_open()).unwrap_or(false);
    let boxed = box_text_for(&effect, panel_open).map(str::to_string);
    match effect {
        Effect::Show { placement, .. } => {
            // 08-plugins: the rows' selection follows the text the window shows with; with a panel open the box keeps
            // the plug-in's input.
            if let Some(text) = &boxed {
                with(|a| a.plugins.text_changed(text));
            }
            let was = with(|a| a.surface.shown()).flatten();
            let fg = foreground();
            surface_step(surface::Event::Shown { mode: Mode::Launcher, foreground: fg }, None);
            let origin = with(|a| a.surface.origin()).flatten();
            // The caret at the end of the text and nothing selected, at every showing, as the input box always was.
            if let Some(text) = &boxed {
                gui::set_text_at_show(text);
            }
            if was != Some(Mode::Launcher) {
                with(|a| a.strip_at_summon = a.plugins.strip().map(|s| s.strip.height()));
            }
            place(placement);
            if let Some(w) = front_of(was, fg, origin) {
                front_at_summon(w);
            }
            gui::show();
            ask_icons();
            let user_items = user_item_paths();
            with(|a| {
                a.indexer.send(ToIndexer::Shown(true));
                a.indexer.send(ToIndexer::Summoned { user_items });
            });
        }
        Effect::Hide { .. } | Effect::HideForExtension => {
            glide::let_go();
            glide::stop();
            let restore = matches!(effect, Effect::Hide { restore_previous: true });
            let extension = matches!(effect, Effect::HideForExtension);
            // 08-plugins: an open panel stays open under the hidden window, its plug-in at work; the next showing shows
            // it again.
            with(|a| {
                // A paste key's answer that comes after the hide is dropped unread, and none waits.
                a.paste.end();
                // A showing waiting for File Explorer's folder never gets a read.
                a.reads.hide();
                a.indexer.send(ToIndexer::Shown(false));
                // The hide forgets the origin; an action run right after keeps it (REQ-306).
                a.hidden_origin = a.surface.origin();
            });
            surface_step_for(surface::Event::Hidden { mode: Mode::Launcher, restore }, None, extension);
        }
        Effect::SetText(_) => {
            if let Some(text) = &boxed {
                set_text(text);
            }
        }
        Effect::Redraw => {
            // Only while the launcher shows the window: the history's size is its own.
            if let Some(p) = with(|a| a.session.placement().copied().filter(|_| a.surface.shown() != Some(Mode::History))).flatten() {
                resize(p);
            }
            ask_icons();
            gui::refresh();
        }
        Effect::Move(p) => {
            place(p);
            gui::refresh();
        }
        Effect::Launch { ticket, request } => {
            let hwnd = h.hwnd.0 as isize;
            let Some(mailbox) = with(|a| a.launched.clone()) else { return };
            let spawned = std::thread::Builder::new().name("launch".into()).spawn(move || {
                let _apartment = Apartment::enter();
                let outcome = guarded("launch", || launch(&request)).unwrap_or(LaunchOutcome::Failed);
                // Queued first, then announced; a lost announcement is made up by the next message.
                if !mailbox.deliver(hwnd, WM_LAUNCHED, ticket, outcome) {
                    log("launch outcome queued; its message could not be posted");
                }
            });
            if spawned.is_err() {
                dispatch(Event::LaunchFinished { ticket, outcome: LaunchOutcome::Failed });
            }
        }
        Effect::RunExtension { ticket, key } => {
            // Hide has already detached the launcher without restoring the origin.
            let origin = with(|a| a.hidden_origin.take()).flatten().map_or(0, |w| w.0 as u64);
            if !shot::launcher::invoke(ticket, &key, origin) {
                action_finished(ticket, ActionOutcome::Cancelled);
            }
        }
        // 08-plugins: the pin of a plug-in, opened as its row is.
        Effect::OpenPlugin(key) => {
            if let Some(id) = plugins::id_of(&key) {
                match key.as_str().strip_prefix(PIN_PLACE) {
                    Some("") => hold_or_show(plugins::HOW_TO_PIN.s()),
                    Some(waits) => plugins::fetch(waits),
                    None => gui::open_plugin(id),
                }
            }
        }
        Effect::Run { ticket, action } => {
            let hwnd = h.hwnd.0 as isize;
            // One deadline from here, and the showing this run belongs to: a file action starts or hands over nothing
            // once either has passed (03's 5.4).
            let deadline = Instant::now() + RUN_WITHIN;
            let Some((mailbox, system, flusher, engine, started)) = with(|a| {
                if let Some(window) = a.hidden_origin.take() {
                    a.running.insert(ticket, Summoner { window, showings: a.showings });
                }
                (a.acted.clone(), a.system.clone(), a.store.flusher(), a.engine_slot.clone(), a.showings)
            }) else {
                return;
            };
            // 11-notes' REQ-1104: the notes are this thread's. They answer when the note is on the disk.
            if let Action::Content(ContentAction::SaveAsNote(s)) = &action {
                return notes::save_text(ticket, s.text());
            }
            let seen = seen_reporter(hwnd);
            // The notes are this thread's. What was typed is on the disk within a second anyhow, so there is hardly ever
            // anything to wait for here.
            if ends_session(&action) && !notes::may_end_session() {
                action_finished(ticket, ActionOutcome::Failed(Failure::Unsaved));
                return;
            }
            let spawned = std::thread::Builder::new().name("action".into()).spawn(move || {
                let _apartment = Apartment::enter();
                let run = ThisRun { base: &*system, engine: &engine, deadline, started, seen: &*seen };
                // Sign out, restart and shut down wait for the data on this thread; the window thread never waits.
                let outcome = run_action(&action, &run, || flusher.flush(FLUSH_WITHIN));
                // Queued first, then announced; a lost announcement is made up by the next message.
                if !mailbox.deliver(hwnd, WM_ACTED, ticket, outcome) {
                    log("action outcome queued; its message could not be posted");
                }
            });
            if spawned.is_err() {
                action_finished(ticket, ActionOutcome::Failed(Failure::Refused));
            }
        }
        Effect::ShowMenu { key, items } => {
            let at = menu_point();
            if let Some(item) = show_menu(items, item_look, at) {
                dispatch(Event::MenuChosen { key, item });
            }
            after_modal();
        }
        Effect::ShowWindowMenu(items) => {
            if let Some(item) = show_menu(items, window_look, pointer()) {
                dispatch(Event::WindowMenuChosen(item));
            }
            after_modal();
        }
        Effect::AskAlias { key, name } => {
            let (dpi, font, detach) = with(|a| (a.font_dpi, a.font, a.detach_input_method)).unwrap_or((96, HFONT::default(), false));
            if let Some(alias) = ask_alias(h.input, &name, dpi, font, detach) {
                dispatch(Event::Command(Command::AddAlias { key, alias }));
            }
            after_modal();
        }
        Effect::PickPath { folder } => {
            if let Some(path) = pick_path(h.input, folder) {
                dispatch(Event::Command(Command::AddUserItem { path, is_dir: folder }));
            }
            after_modal();
        }
        Effect::Tool { ticket, tool } => run_tool(ticket, tool),
        Effect::OpenNote { note, text } => open_note(note, &text),
        Effect::ShowNoteMenu { note } => {
            let at = menu_point();
            let open = show_menu(vec![()], |()| (0, '\u{E8E5}', tr!("打开", "Open").into()), at);
            // The menu's owner is another window of ours, and a note opens only from the input window in front.
            after_modal();
            if open.is_some() {
                dispatch(Event::NoteMenuChosen(note));
            }
        }
        // An action's notice names its target, which the log never holds.
        Effect::Notify(n @ Notice::ActionFailed { .. }) => {
            log("notice: an action failed");
            place_notice(&notice_text(&n));
        }
        // A picked colour is read from the user's screen: the log never holds it.
        Effect::Notify(n @ Notice::ColorCopied(_)) => {
            log("notice: a colour copied");
            place_notice(&notice_text(&n));
        }
        // REQ-401 ③: the summon-taken notice carries the 快捷键 entry, matched by name, not by its text (S4).
        Effect::Notify(n @ (Notice::HotkeyUnavailable(_) | Notice::CommandTarget { .. })) => show_linked_notice(&notice_text(&n)),
        Effect::Notify(n) => show_notice(&notice_text(&n)),
        // The session asks for the hotkey the settings now hold; the table adopts it, and does nothing when a page
        // change already holds it.
        Effect::RegisterHotkey(hk) => adopt(HotkeySlot::Summon, hk),
        Effect::SaveSettings => {
            with(|a| a.store.save_settings(a.session.settings()));
        }
        Effect::SaveUserData => {
            with(|a| a.store.save_user_data(a.session.user()));
        }
        Effect::RememberFromNow => remember_from_now(),
        // 04's REQ-407: the program ends through the one close path.
        Effect::Quit => request_quit(),
    }
}

/// What a direct clipboard write saw, for a test build's state file; a normal build drops it.
fn seen_reporter(hwnd: isize) -> Box<dyn Fn(ft_actions_win::Seen) + Send + Sync> {
    #[cfg(feature = "desktop-tests")]
    {
        let direct = with(|a| a.direct_seen.clone());
        Box::new(move |s: ft_actions_win::Seen| {
            use std::sync::atomic::Ordering;
            if let Some(d) = &direct {
                match s {
                    ft_actions_win::Seen::OpenFailed => {
                        d.opens_failed.fetch_add(1, Ordering::SeqCst);
                    }
                    ft_actions_win::Seen::Owner(ok) => d.owner.store(if ok { 2 } else { 1 }, Ordering::SeqCst),
                }
            }
            let _ = post_to(hwnd, WM_TEST_SEEN);
        })
    }
    #[cfg(not(feature = "desktop-tests"))]
    {
        let _ = hwnd;
        Box::new(|_| {})
    }
}

// ------------------------------------------------------------------------------------------------- tools

/// 03's tools that are windows of the launcher (REQ-334, REQ-335, REQ-337). Each opens inside the run's own message,
/// while the launcher still shows, and lets it hide only once its own window has the foreground.
fn run_tool(ticket: u64, tool: Tool) {
    let h = handles();
    // A command hotkey run with the launcher hidden: the window in front at its press (04's REQ-418).
    // C1: a command hotkey's tool acts on what was in front at its press; only an ordinary Enter uses the surface's
    // origin.
    let (press, surface_origin, showing) = with(|a| (a.press.take(), a.surface.origin(), a.showings)).unwrap_or((None, None, 0));
    let ToolTarget { origin, front } = tool_target(press, surface_origin, h.input);
    match tool {
        // REQ-335: the history hotkey's switch. A refusal by the summon gate is silent (02's CW-14).
        Tool::ClipboardHistory => {
            summon_by(HotkeySlot::History);
            let shown = with(|a| a.surface.shown() == Some(Mode::History)).unwrap_or(false);
            action_finished(ticket, if shown { ActionOutcome::Done } else { ActionOutcome::Cancelled });
        }
        // REQ-334: the facts are read before anything shows; the start's answer completes the ticket.
        Tool::WindowInfo => {
            let look = with(info_look).flatten();
            let started = match (info::read(origin), look) {
                (Err(f), _) => Started::Failed(f),
                (Ok(_), None) => Started::Failed(Failure::Refused),
                (Ok(facts), Some(look)) => info::start(&facts, origin, front, look, || tool_opened(showing, false)),
            };
            log(&format!("window info: {started:?}"));
            match started {
                Started::Up => action_finished(ticket, ActionOutcome::Done),
                other => tool_not_started(ticket, other),
            }
        }
        // REQ-337: once up, the pick owns its ticket until it ends.
        Tool::ColorPicker => {
            // SAFETY: a plain query: the system's double-click time, added to the time of the run's own input.
            let guard_until = gui::message_time().wrapping_add(unsafe { GetDoubleClickTime() });
            let started = picker::start(ticket, origin, front, guard_until, picker_done, || tool_opened(showing, true));
            log(&format!("picker: {started:?}"));
            if started != Started::Up {
                tool_not_started(ticket, started);
            }
        }
        // 04-preferences' REQ-422: the origin window's program goes on the list; one notice says what happened.
        Tool::NoSummon => {
            // 03's REQ-306 for a tool with no window (B6): the input window hides at once and the focus goes back to
            // the origin, on every path, before anything is read or said; then the one notice.
            dispatch(Event::ToolOpened { hand_back: true });
            let outcome = no_summon_add(origin);
            action_finished(ticket, outcome);
        }
        // 04-preferences' REQ-401 way 1: the window opens, or the open one comes forward; the start's answer
        // completes the ticket, as window info's does. A command hotkey pressed with another window in front opens it
        // through the entry with no foreground precondition, the tray's (C2).
        Tool::Settings => {
            retry_unavailable("settings opened");
            let entry = if front == h.input { settings::Entry::Action { launcher: h.input } } else { settings::Entry::Tray { launcher: h.input } };
            let started = match settings_look() {
                None => Started::Failed(Failure::Refused),
                Some(look) => settings::open(
                    entry,
                    None,
                    look,
                    SETTINGS_HOOKS,
                    || tool_opened(showing, false),
                ),
            };
            log(&format!("settings: {started:?}"));
            match started {
                Started::Up => action_finished(ticket, ActionOutcome::Done),
                other => tool_not_started(ticket, other),
            }
        }
        // 11-notes' REQ-1101 and REQ-1102, in the way of the settings window.
        Tool::Notes | Tool::NewNote => {
            let from = (front == h.input).then_some(h.input);
            let what = if tool == Tool::NewNote { notes::Show::New } else { notes::Show::Last };
            let started = notes::open(what, from, || tool_opened(showing, false));
            log(&format!("notes: {started:?}"));
            match started {
                Started::Up => action_finished(ticket, ActionOutcome::Done),
                other => tool_not_started(ticket, other),
            }
        }
    }
}

/// 11-notes' REQ-1131: a note among the results, opened as the tools are. Only the input window shows such a row, so it is in
/// front.
fn open_note(note: [u8; 16], text: &str) {
    let showing = with(|a| a.showings).unwrap_or(0);
    let started = notes::open(notes::Show::Found { note, text }, Some(handles().input), || tool_opened(showing, false));
    log(&format!("notes: a result, {started:?}"));
    match started {
        Started::Up => {}
        Started::WentElsewhere => dispatch(Event::ToolOpened { hand_back: false }),
        Started::Failed(failure) => {
            dispatch(Event::ToolOpened { hand_back: true });
            show_notice(&named_failed_text(Named::Notes, failure));
        }
    }
}

/// The hub of the settings window (04-preferences' 5.1): its waiting changes in order, each over the values in
/// effect when its turn comes. The link's value is taken before each; a value passes the store's own check before
/// anything changes; the session's `SaveSettings` is its one save.
fn settings_run() {
    settings::run_queue(drain_mailboxes, || with(|a| a.session.settings().clone()), apply_settings);
}

const SETTINGS_HOOKS: settings::Hooks = settings::Hooks { run: settings_run, current: settings_current, back: settings_back, row: settings_row };

/// The values the settings window shows.
fn settings_current() -> Option<settings::Current> {
    with(|a| settings::Current { launcher: a.session.settings().clone() })
}

/// How the management centre looks and where it goes: over the launcher's place.
fn settings_look() -> Option<settings::Look> {
    let (palette, over) = with(|a| (a.palette, a.session.placement().map(|p| launcher_at(a, *p, a.strip_at_summon)).map(|p| POINT { x: p.x + p.width / 2, y: p.y })))?;
    settings::Look::at(handles().input, palette, over)
}

/// The way back from the management centre: the input window comes up, as from the tray.
fn settings_back() {
    log("settings: back to the input window");
    summon_from_tray(Mode::Launcher);
}

/// Where a summon from the tray would put the input window now ([`settings_back`]), as high as it was when it went: it
/// keeps what it showed.
fn settings_row() -> Option<RECT> {
    with(|a| {
        let p = launcher_at(a, *a.session.placement()?, a.plugins.strip().map(|s| s.strip.height()));
        let row = (ft_ui::input_window::INPUT_HEIGHT * p.dpi.0 as f32 / 96.0).round() as i32;
        let mut last = RECT::default();
        // SAFETY: a plain query of our own window into a local.
        let height = unsafe { GetWindowRect(handles().input, &mut last) }.map_or(row, |()| (last.bottom - last.top).clamp(row, p.max_height.max(row)));
        Some(RECT { left: p.x, top: p.y, right: p.x + p.width, bottom: p.y + height })
    })
    .flatten()
}

/// Where window info goes: on the launcher's place, at its width, in its palette.
fn info_look(a: &mut App) -> Option<info::Look> {
    let p = launcher_at(a, *a.session.placement()?, a.strip_at_summon);
    Some(info::Look { palette: a.palette, dpi: p.dpi.0, x: p.x, y: p.y, width: p.width, bottom: p.y + p.max_height })
}

/// A tool's window has the foreground and the focus: the launcher hides without handing the foreground on, unless
/// a new showing began since the run (it cannot, inside the run's message; the check says so). For the pick, a
/// notice showing now ends first, as its own timeout ends it.
fn tool_opened(showing: u64, end_notice: bool) {
    if with(|a| a.showings == showing) != Some(true) {
        return;
    }
    let notice = handles().notice;
    // SAFETY: a plain query on our own window.
    if end_notice && unsafe { IsWindowVisible(notice).as_bool() } {
        hide_notice(notice);
    }
    dispatch(Event::ToolOpened { hand_back: false });
}

/// A tool that did not open: a failure hands the foreground back with the launcher's hide, if it still shows, and
/// gives its notice; a user who went elsewhere keeps the foreground where they put it, and nothing is said.
fn tool_not_started(ticket: u64, started: Started) {
    match started {
        Started::Up => {}
        Started::Failed(f) => {
            dispatch(Event::ToolOpened { hand_back: true });
            action_finished(ticket, ActionOutcome::Failed(f));
        }
        Started::WentElsewhere => {
            dispatch(Event::ToolOpened { hand_back: false });
            action_finished(ticket, ActionOutcome::Cancelled);
        }
    }
}

/// How a pick ended, from its window procedure. A picked colour is copied on an action thread; every cancel
/// completes the ticket through the mailbox; exit completes nothing.
fn picker_done(ticket: u64, origin: Option<HWND>, why: picker::Why) {
    match why {
        picker::Why::Picked(c) => copy_colour(ticket, origin, c),
        picker::Why::Exit => {}
        _ => {
            let hwnd = handles().hwnd.0 as isize;
            if let Some(mailbox) = with(|a| a.acted.clone()) {
                if !mailbox.deliver(hwnd, WM_ACTED, ticket, ActionOutcome::Cancelled) {
                    log("pick outcome queued; its message could not be posted");
                }
            }
        }
    }
}

/// The picked colour onto the clipboard, as copy path writes (03's REQ-331, SAFE-305): one deadline from the pick,
/// in the showing it ended in. A failure gives the foreground to the window in front at summon when nothing was
/// shown since, as for every failed action.
fn copy_colour(ticket: u64, origin: Option<HWND>, c: Rgb) {
    let hwnd = handles().hwnd.0 as isize;
    let deadline = Instant::now() + RUN_WITHIN;
    let Some((mailbox, system, engine, started)) = with(|a| {
        if let Some(window) = origin {
            a.running.insert(ticket, Summoner { window, showings: a.showings });
        }
        (a.acted.clone(), a.system.clone(), a.engine_slot.clone(), a.showings)
    }) else {
        return;
    };
    let seen = seen_reporter(hwnd);
    let spawned = std::thread::Builder::new().name("action".into()).spawn(move || {
        let _apartment = Apartment::enter();
        let run = ThisRun { base: &*system, engine: &engine, deadline, started, seen: &*seen };
        let outcome = match guarded("colour copy", || run.copy_text(&c.hex())).unwrap_or(ActionOutcome::Failed(Failure::Refused)) {
            ActionOutcome::Done => ActionOutcome::Picked(c),
            other => other,
        };
        if !mailbox.deliver(hwnd, WM_ACTED, ticket, outcome) {
            log("pick outcome queued; its message could not be posted");
        }
    });
    if spawned.is_err() {
        action_finished(ticket, ActionOutcome::Failed(Failure::Refused));
    }
}

// ------------------------------------------------------------------------------------------------ history

/// Test builds only: every monitor's work area cut to this size (CM-05).
#[cfg(feature = "desktop-tests")]
static WORK_AREA: std::sync::OnceLock<(i32, i32)> = std::sync::OnceLock::new();

/// The monitors now; in test builds with their work areas cut when the tests ask for it.
fn enumerate_monitors() -> Monitors {
    #[cfg_attr(not(feature = "desktop-tests"), allow(unused_mut))]
    let mut m = monitors::enumerate();
    #[cfg(feature = "desktop-tests")]
    if let Some((w, h)) = WORK_AREA.get() {
        for i in &mut m.infos {
            i.work.right = i.work.right.min(i.work.left + w);
            i.work.bottom = i.work.bottom.min(i.work.top + h);
        }
    }
    m
}

/// The history window's settings: its own hotkey and take, and the launcher's 呼出位置 (REQ-257).
fn history_settings(launcher: &ft_launcher_core::settings::Settings, clip: &ClipSettings) -> clip::Settings {
    clip::Settings { take: clip.default_take, position: launcher.summon_position, hotkey: clip.hotkey }
}

/// The history's session. Its gate always allows: the surface asks the program's gate for every press (WIN-204).
fn history_session(
    launcher: &ft_launcher_core::settings::Settings,
    clip: &ClipSettings,
    monitors: &Monitors,
    remembered: Option<PointPx>,
) -> clip::Session {
    clip::Session::new(history_settings(launcher, clip), monitors.infos.clone(), remembered, Box::new(AllowAll))
}

/// The clipboard history's engine while it starts: the store is opened and the clipboard thread started on a
/// thread of their own, so neither the launcher's start nor a summon right after it waits for them.
struct EngineStart {
    thread: std::thread::JoinHandle<()>,
    answer: Receiver<Result<Arc<Engine>, String>>,
    /// The settings it was started with.
    settings: ClipSettings,
    /// Its answer has arrived.
    ready: bool,
}

/// Starts the clipboard history's engine and clipboard threads (plan 1.1) on a thread of their own; the window is
/// told when they are ready. Copy path's slot learns the outcome before the window can attach the engine.
fn start_engine(data_dir: &std::path::Path, settings: ClipSettings, hwnd: HWND) {
    let Some(slot) = with(|a| a.engine_slot.clone()) else { return };
    // Test builds only: the engine never starts, as when its start thread cannot be made (K-18's direct write).
    #[cfg(feature = "desktop-tests")]
    if std::env::var_os("FT_TEST_ENGINE_FAIL").is_some() {
        slot.publish(Slot::Failed);
        log("clipboard history: the engine could not be started (test switch); the history stays empty");
        return;
    }
    let started = slot.clone();
    let dir = data_dir.to_path_buf();
    let window = hwnd.0 as isize;
    let (tx, answer) = std::sync::mpsc::channel();
    #[cfg(feature = "desktop-tests")]
    let fault = with(|a| a.write_fault.clone());
    // 03's tap: the clipboard thread hands it each copy it reads, with recording on or off (03's REQ-327).
    let tap = with(|a| a.tap.clone());
    let thread = std::thread::Builder::new().name("clip-start".into()).spawn(move || {
        #[cfg_attr(not(feature = "desktop-tests"), allow(unused_mut))]
        let mut options = EngineOptions { settings, tap, ..EngineOptions::default() };
        #[cfg(feature = "desktop-tests")]
        {
            options.io.write_fault = fault;
        }
        let answer = Engine::start(&dir, options).map(Arc::new);
        started.publish(match &answer {
            Ok(e) => Slot::Ready(e.clone()),
            Err(_) => Slot::Failed,
        });
        let _ = tx.send(answer);
        // SAFETY: posting a message with no pointers in it; a window that is gone makes the call fail.
        unsafe {
            let _ = PostMessageW(Some(HWND(window as *mut _)), WM_ENGINE_STARTED, WPARAM(0), LPARAM(0));
        }
    });
    match thread {
        Ok(thread) => {
            with(|a| a.engine_start = Some(EngineStart { thread, answer, settings, ready: false }));
        }
        Err(e) => {
            slot.publish(Slot::Failed);
            log(&format!("clipboard history: the engine could not be started ({e}); the history stays empty"));
        }
    }
}

/// Takes the started engine into the history mode: when its answer has arrived and the history is not shown (a
/// shown history takes it at its next hide).
fn attach_engine() {
    if history_shown() {
        return;
    }
    let Some(start) = with(|a| if a.engine_start.as_ref().is_some_and(|s| s.ready) { a.engine_start.take() } else { None }).flatten() else {
        return;
    };
    let _ = start.thread.join();
    let engine = match start.answer.try_recv() {
        Ok(Ok(e)) => e,
        Ok(Err(e)) => {
            log(&format!("clipboard history: the engine could not start ({e}); the history stays empty"));
            return;
        }
        Err(_) => {
            log("clipboard history: the engine's start gave no answer; the history stays empty");
            return;
        }
    };
    // 04's PR 9: the stored settings reach it through the hold, as at any arrival; the pages refresh after.
    pr9::attached(&engine, start.settings);
    engine.notify(handles().hwnd.0 as isize, WM_HISTORY_CHANGED);
    let remembered = engine.remembered();
    let ops = Ops::start(engine.clone(), (handles().hwnd.0 as isize, WM_HISTORY_OPS));
    if ops.is_none() {
        log("clipboard history: the command thread could not be started; takes and changes are refused");
    }
    with(|a| {
        a.history.session = history_session(a.session.settings(), &a.clip, &a.monitors, remembered);
        a.history.engine = Some(engine);
        a.ops = ops;
    });
}

/// What came of the start's registrations, said as today (REQ-05, REQ-249, REQ-416 ③): the summon's row through the
/// launcher's session, then the history's through its own.
fn announce_hotkeys() {
    let Some(now) = hotkeys_current() else { return };
    announce(HotkeySlot::Summon, now.summon);
    announce(HotkeySlot::History, now.history);
    for (b, row) in with(|a| a.table.commands().iter().map(|c| (c.binding, c.row)).collect::<Vec<_>>()).unwrap_or_default() {
        announce(HotkeySlot::Command(b), row);
    }
    let _ = with(|a| a.table.take_retried());
}

/// Each first failure to release an id, with the system's code (S10): after `adopt`, after `change` whatever its
/// outcome, and at close.
fn log_failed(failed: &[table::Failed]) {
    for f in failed {
        log(&format!("hotkeys: id {} could not be released ({}); kept aside", f.id.get(), f.error.code));
    }
}

/// One row's state after the table changed it outside the page: the notices and session events of today's
/// `RegisterHotkey` arm and `register_history_hotkey`.
fn announce(slot: HotkeySlot, row: table::Row) {
    let name = hotkey_text(row.stored);
    match (slot, row.status) {
        (HotkeySlot::Summon, RowStatus::Unavailable(Why::Form(e))) => {
            log(&format!("hotkey {name} cannot be registered ({e:?}); not registered"));
            hold_or_show_linked(&launcher_bad_form_text(row.stored));
        }
        (HotkeySlot::Summon, status) => {
            // The summon always wins an equal pair, so its row is held or taken.
            let ok = matches!(status, RowStatus::Registered(_));
            log(&format!("hotkey {name} registered: {ok}"));
            key_hook_follow();
            // Taken back from the program that holds it: it works, so nothing is said.
            dispatch(Event::HotkeyRegistered { ok: ok || with(|a| taking(a)).unwrap_or(false) });
        }
        (HotkeySlot::History, RowStatus::Unavailable(Why::Form(e))) => {
            log(&format!("history hotkey {name} cannot be registered ({e:?}); not registered"));
            hold_or_show_linked(&history_bad_form_text(row.stored));
        }
        (HotkeySlot::History, RowStatus::Unavailable(Why::SameAs(_))) => {
            log(&format!("history hotkey {name} equals the launcher's; not registered"));
            show_linked_notice(&equal_at_start_text(row.stored));
        }
        (HotkeySlot::History, status) => {
            let ok = matches!(status, RowStatus::Registered(_));
            log(&format!("history hotkey {name} registered: {ok}"));
            history_dispatch(clip::Event::HotkeyRegistered { ok });
        }
        // A command row has no notice of its own (REQ-416 ③ asks for the summon's and the history's); its line on the
        // 快捷键 page says it.
        (HotkeySlot::Plugin(_), status) => log(&format!("screenshot hotkey {name}: {status:?}")),
        (HotkeySlot::Command(b), status) => log(&format!("command hotkey {} {name}: {status:?}", b.get())),
    }
}

/// A value the settings file now holds for `slot` (the file wins, REQ-416 ③), and any row that waited on it. Only
/// `Adopted::Held` counts in `HOTKEY_EDITS` and reaches `settings::hotkeys_edited`, which ends a recording first (V2);
/// `Same` and `RefusedSameAs`, an unrelated edit of `clipboard.json` included, reach neither.
fn adopt(slot: HotkeySlot, hk: Hotkey) {
    let h = handles();
    let Some((adopted, failed)) = with(|a| {
        let adopted = a.table.adopt(slot, hk, &mut crate::hotkeys::System { hwnd: h.hwnd });
        (adopted, a.table.take_failed())
    }) else {
        return;
    };
    log_failed(&failed);
    // PR 6: the table changed (a row adopted, or one that waited retried): rows are judged against the foreground
    // again before anything else reads them (A1).
    guard_evaluate("adopt");
    let table::Adopted::Held { now, retried, .. } = adopted else { return };
    HOTKEY_EDITS.with(|c| c.set(c.get().wrapping_add(1)));
    announce(slot, table::Row { stored: hk, status: now });
    announce_retried(retried);
    // D11: a summon or history now equal to a command row took it from that row.
    announce_all_retried();
    cmd_hotkeys_publish();
    if let Some(now) = hotkeys_current() {
        settings::hotkeys_edited(&now);
    }
}

/// The command rows a change tried again or took from (D11), each said in the log; the fixed slots among them were
/// said by [`announce_retried`].
fn announce_all_retried() {
    for r in with(|a| a.table.take_retried()).unwrap_or_default() {
        if let HotkeySlot::Command(b) = r.slot {
            log(&format!("hotkeys: command {} tried again: {:?}", b.get(), r.status));
        }
    }
}

/// The command list was saved by the page: the app's copy of `preferences.json` takes it, so a later save of another
/// preference writes it as it is, and the page shows it.
fn command_list_saved() {
    with(|a| a.prefs.command_hotkeys = a.table.command_list());
    cmd_hotkeys_publish();
    // Each hotkey shows beside its command on the 指令 page too.
    settings::commands_changed();
}

/// The command rows the 快捷键 page shows: each row's hotkey and state, its target's name and kind, and whether the
/// target is gone or disabled now (REQ-419). A target the session no longer knows is named from its key.
fn cmd_hotkeys_current() -> Option<Vec<settings::command_hotkeys::CommandLine>> {
    with(|a| {
        a.table
            .commands()
            .iter()
            .map(|c| {
                let key = c.target.key();
                let (target, kind) = match a.session.target_label(key) {
                    Some((name, kind)) => (name, Some(kind)),
                    None => (ft_launcher_core::session::key_name(key), None),
                };
                settings::command_hotkeys::CommandLine { binding: c.binding, row: c.row, target_key: key.clone(), target, kind, state: a.session.target_state(key) }
            })
            .collect()
    })
}

/// The page shows the command rows as they stand now.
fn cmd_hotkeys_publish() {
    if let Some(lines) = cmd_hotkeys_current() {
        settings::command_hotkeys_changed(lines);
    }
}

/// The rows the 快捷键 page shows.
fn hotkeys_current() -> Option<settings::HotkeysNow> {
    let now = with(|a| settings::HotkeysNow {
        summon: a.table.row(HotkeySlot::Summon),
        history: a.table.row(HotkeySlot::History),
        take_back: a.prefs.take_back_summon,
        taking: taking(a),
        failed: KEY_HOOK_FAILED.get(),
        win_tap: a.prefs.win_tap_summon,
        fullscreen_win_tap: a.prefs.fullscreen_win_tap,
        fullscreen_dnd: a.prefs.fullscreen_dnd,
    })?;
    LAST_HOTKEYS.with(|l| l.set(Some(now)));
    Some(now)
}

/// The rows as they stand, or, while the app state is in use, as last read; before any read, both rows as `base`
/// with nothing held, which only a page that never read the rows could see.
fn hotkeys_or_last(base: Hotkey) -> settings::HotkeysNow {
    hotkeys_current().or_else(|| LAST_HOTKEYS.with(|l| l.get())).unwrap_or_else(|| {
        let row = table::Row { stored: base, status: RowStatus::Unavailable(Why::Taken) };
        settings::HotkeysNow::plain(row, row)
    })
}

/// The table's slot as the log lines name it.
fn slot_name(slot: HotkeySlot) -> &'static str {
    match slot {
        HotkeySlot::Summon => "summon",
        HotkeySlot::History => "history",
        HotkeySlot::Plugin(_) => "screenshot",
        HotkeySlot::Command(_) => "command",
    }
}

/// A row that waited on another slot and was tried again by the table (`Retried`): said as at start, so an
/// equal-at-start history that is now held says `history hotkey <name> registered: true` (section 4, step 6).
fn announce_retried(retried: Option<table::Retried>) {
    if let Some(r) = retried {
        if let Some(stored) = with(|a| a.table.row(r.slot).stored) {
            announce(r.slot, table::Row { stored, status: r.status });
        }
    }
}

/// The history's settings after the page's guarded save: in force at once, as `apply_clip_settings` puts a hand
/// edit's (the clipboard session pushes no save).
fn history_settings_saved(c: ClipSettings) {
    with(|a| a.clip = c);
    let engine = with(|a| a.history.engine.clone()).flatten();
    if engine.is_some() {
        // 04's PR 9: through the hold (H2); limits that would remove items are held.
        pr9::arrive(c);
    }
    let Some(settings) = with(|a| history_settings(a.session.settings(), &c)) else { return };
    history_dispatch(clip::Event::SettingsChanged(settings));
}

/// The log line of a change the table made. A release that failed was logged once as kept aside (`log_failed`), so
/// it is not said to be released (fix 1, R6).
fn changed_line(slot: HotkeySlot, name: &str, id: HotkeyId, released: Option<HotkeyId>, failed: &[table::Failed]) -> String {
    let old = match released {
        None => ", nothing released".to_string(),
        Some(r) if failed.iter().any(|f| f.id == r) => String::new(),
        Some(r) => format!(", id {} released", r.get()),
    };
    format!("hotkeys: {} {name} held as id {}{old}", slot_name(slot), id.get())
}

/// How the hub's apply ended before its outcome is said (section 4).
#[derive(Debug, PartialEq, Eq)]
enum HubEnd {
    /// A row changed by hand in a drain of a Record's apply (V2): nothing saved, registered or armed.
    Dropped,
    Outcome(table::Outcome),
}

/// What the hub's order needs from the app, so the order runs without a window in the unit tests (N2), as
/// `without_save` does: the count of rows `adopt` changed, the mailbox drain, the slot's stored value and the
/// table's `change` under a generation. `None` from a step: the app state was in use.
trait HubSide {
    fn edits(&self) -> u64;
    fn drain(&mut self);
    fn stored(&self) -> Option<Hotkey>;
    fn change(&mut self, seen: u64) -> Option<table::Outcome>;
}

/// The hub's order (section 4, steps 2 to 4): drain, so a hand edit lands first; a Record is dropped when a row
/// changed through `adopt` in this or a later drain of the apply (V2, W3), and a 恢复默认 is not; then `change` under
/// `seen`; on a first Stale, drain again, and retry once under the fresh generation if the slot still stores `base`;
/// a second Stale is the answer.
fn hub_run(side: &mut impl HubSide, record: bool, base: Hotkey, seen: u64) -> Option<HubEnd> {
    let start = side.edits();
    side.drain();
    if record && side.edits() != start {
        return Some(HubEnd::Dropped);
    }
    let first = side.change(seen)?;
    let table::Outcome::Refused(table::Refusal::NotSaved(table::SaveRefused::Stale { now })) = first else {
        return Some(HubEnd::Outcome(first));
    };
    side.drain();
    if record && side.edits() != start {
        return Some(HubEnd::Dropped);
    }
    if side.stored()? != base {
        return Some(HubEnd::Outcome(table::Outcome::Refused(table::Refusal::FileChanged)));
    }
    side.change(now).map(HubEnd::Outcome)
}

/// The hub's side in the program: `HOTKEY_EDITS`, `drain_mailboxes`, the table, and the store's guarded save of
/// the slot's group with only the hotkey changed.
struct AppHub {
    slot: HotkeySlot,
    new: Hotkey,
    /// The stored value the page showed for the slot.
    base: Hotkey,
    /// The store's refusal of the last save, logged by the hub once the table is free.
    refused: Option<ft_prefs_core::groups::Refused>,
}

impl HubSide for AppHub {
    fn edits(&self) -> u64 {
        HOTKEY_EDITS.with(|c| c.get())
    }

    fn drain(&mut self) {
        drain_mailboxes();
    }

    fn stored(&self) -> Option<Hotkey> {
        with(|a| a.table.row(self.slot).stored)
    }

    fn change(&mut self, seen: u64) -> Option<table::Outcome> {
        let h = handles();
        let (slot, new, base) = (self.slot, self.new, self.base);
        let mut refused = None;
        let outcome = with(|a| {
            let App { table, store, session, clip, prefs, .. } = a;
            // A command row's save: `preferences.json` with that row's hotkey changed and the rest as it stands.
            let commands: Vec<ft_prefs_core::prefs::CommandHotkey> = table.command_list().iter().cloned().collect();
            let row_at = match slot {
                HotkeySlot::Command(b) => table.commands().iter().position(|c| c.binding == b),
                HotkeySlot::Summon | HotkeySlot::History | HotkeySlot::Plugin(_) => None,
            };
            let save = |hk: Hotkey| {
                let value = match slot {
                    HotkeySlot::Plugin(_) => return Err(table::SaveRefused::Refused),
                    HotkeySlot::Command(_) => {
                        let mut list = commands;
                        if let Some(i) = row_at {
                            list[i].hotkey = hk;
                        }
                        let mut p = prefs.clone();
                        p.command_hotkeys = ft_prefs_core::prefs::CommandHotkeys::new(list).map_err(|_| table::SaveRefused::Refused)?;
                        ft_prefs_core::groups::Value::Preferences(p)
                    }
                    HotkeySlot::Summon => {
                        let mut s = session.settings().clone();
                        s.hotkey = hk;
                        ft_prefs_core::groups::Value::Launcher(s)
                    }
                    HotkeySlot::History => {
                        let mut c = *clip;
                        c.hotkey = hk;
                        ft_prefs_core::groups::Value::Clipboard(c)
                    }
                };
                store.save_unless_accepted_since(value, seen).map_err(|e| match e {
                    crate::storage::SaveRefusal::Stale { now } => table::SaveRefused::Stale { now },
                    crate::storage::SaveRefusal::Refused(e) => {
                        refused = Some(e);
                        table::SaveRefused::Refused
                    }
                })
            };
            table.change(slot, new, base, &mut crate::hotkeys::System { hwnd: h.hwnd }, save)
        });
        if refused.is_some() {
            self.refused = refused;
        }
        outcome
    }
}

/// The 快捷键 page's hub: the table's `change` against the store's generation (section 4). `base` is the value the
/// page showed for the slot. A Stale answer carries the fresh generation into the one retry, as `appearance_apply`.
/// When `HOTKEY_EDITS` moved during the apply's drains, a row changed by hand under the Record: it is dropped, and
/// nothing is saved, registered or armed (V2). The answer is `HotkeysDone::Dropped`, never `Refused` (W3).
fn hotkeys_apply(edit: settings::HotkeysEdit, base: Hotkey) -> settings::HotkeysDone {
    use settings::{HotkeysDone, HotkeysEdit};
    let (slot, new, record) = match edit {
        // A command row has no 恢复默认; the page never asks for one.
        HotkeysEdit::Default(HotkeySlot::Command(_)) => return HotkeysDone::Same(hotkeys_or_last(base)),
        HotkeysEdit::Record(slot, hk) => (slot, hk, true),
        HotkeysEdit::Default(slot) => (slot, settings::hotkeys::default_of(slot), false),
    };
    let group = match slot {
        HotkeySlot::Summon => Group::Launcher,
        HotkeySlot::History => Group::Clipboard,
        HotkeySlot::Plugin(_) => return HotkeysDone::Same(hotkeys_or_last(base)),
        HotkeySlot::Command(_) => Group::Preferences,
    };
    let not_saved = || HotkeysDone::Refused { reason: settings::general::text::NOT_SAVED.to_string(), now: hotkeys_or_last(base) };
    let Some(seen) = with(|a| a.store.accepted(group)) else { return not_saved() };
    let mut side = AppHub { slot, new, base, refused: None };
    let end = hub_run(&mut side, record, base, seen);
    if let Some(e) = side.refused {
        log(&format!("settings: 快捷键 not saved ({e:?})"));
    }
    let failed = with(|a| a.table.take_failed()).unwrap_or_default();
    log_failed(&failed);
    // PR 6: `change` may have registered a row over a blocking foreground; it is judged again before the page reads
    // the rows (A1). Every path out of the hub passes here.
    guard_evaluate("hotkeys apply");
    let Some(end) = end else { return not_saved() };
    let outcome = match end {
        HubEnd::Dropped => {
            log("settings: a 快捷键 recording was dropped; a row changed by hand during it");
            return HotkeysDone::Dropped(hotkeys_or_last(base));
        }
        HubEnd::Outcome(o) => o,
    };
    let name = hotkey_text(new);
    match outcome {
        table::Outcome::Changed { released, id, retried } => {
            log(&changed_line(slot, &name, id, released, &failed));
            match slot {
                HotkeySlot::Summon => {
                    if let Some(mut s) = with(|a| a.session.settings().clone()) {
                        s.hotkey = new;
                        dispatch_saved(Event::SettingsChanged(s));
                    }
                }
                HotkeySlot::History => {
                    if let Some(mut c) = with(|a| a.clip) {
                        c.hotkey = new;
                        history_settings_saved(c);
                    }
                }
                HotkeySlot::Plugin(_) => {}
                HotkeySlot::Command(_) => command_list_saved(),
            }
            announce_retried(retried);
            announce_all_retried();
        }
        table::Outcome::Recovered { id } => log(&format!("hotkeys: {} {name} held again as id {}", slot_name(slot), id.get())),
        table::Outcome::Unchanged | table::Outcome::Closed | table::Outcome::Refused(_) => {}
    }
    let Some(now) = hotkeys_current() else { return not_saved() };
    settings::hotkeys_changed(&now);
    match outcome {
        table::Outcome::Changed { .. } | table::Outcome::Recovered { .. } => HotkeysDone::Applied(now),
        table::Outcome::Unchanged => HotkeysDone::Same(now),
        table::Outcome::Closed => HotkeysDone::Refused { reason: settings::general::text::NOT_SAVED.to_string(), now },
        table::Outcome::Refused(r) => {
            let reason = settings::hotkeys::refusal_text(r, &name);
            HotkeysDone::Refused { reason, now }
        }
    }
}

/// The 快捷键 page's command list edits (REQ-417): 新增, 更改目标 and 删除, each saved in `preferences.json` under the
/// store's generation, as [`hotkeys_apply`]: the mailboxes drain first, so a hand edit lands before; a Stale answer
/// drains again and the edit is made once more under the fresh generation, if the row it names is still there. A
/// 新增 recorded while a row changed by hand is dropped (V2).
fn cmd_hotkeys_apply(edit: settings::command_hotkeys::CommandEdit) -> settings::command_hotkeys::CommandDone {
    use settings::command_hotkeys::{text, CommandDone, CommandEdit};
    let not_saved = || CommandDone::Refused(settings::general::text::NOT_SAVED.to_string());
    let Some(mut seen) = with(|a| a.store.accepted(Group::Preferences)) else { return not_saved() };
    let start = HOTKEY_EDITS.with(|c| c.get());
    let h = handles();
    // G2-3: a removed row's combination, read before it goes.
    let removed = match &edit {
        CommandEdit::Remove(b) => with(|a| a.table.command(*b).map(|c| hotkey_text(c.row.stored))).flatten(),
        _ => None,
    };
    for attempt in 0..2 {
        drain_mailboxes();
        if matches!(edit, CommandEdit::Add(..)) && HOTKEY_EDITS.with(|c| c.get()) != start {
            log("settings: a 指令快捷键 recording was dropped; a row changed by hand during it");
            return CommandDone::Dropped(settings::general::text::FILE_CHANGED.to_string());
        }
        let mut refused = None;
        let done = with(|a| {
            let App { table, store, prefs, .. } = a;
            let save = |list: ft_prefs_core::prefs::CommandHotkeys| {
                let mut p = prefs.clone();
                p.command_hotkeys = list;
                store.save_unless_accepted_since(ft_prefs_core::groups::Value::Preferences(p), seen).map_err(|e| match e {
                    crate::storage::SaveRefusal::Stale { now } => table::SaveRefused::Stale { now },
                    crate::storage::SaveRefusal::Refused(e) => {
                        refused = Some(e);
                        table::SaveRefused::Refused
                    }
                })
            };
            let mut reg = crate::hotkeys::System { hwnd: h.hwnd };
            match &edit {
                CommandEdit::Add(key, hk) => match ft_prefs_core::prefs::CommandTarget::new(key.clone()) {
                    Ok(target) => match table.add(target, *hk, &mut reg, save) {
                        table::Added::Added { binding, .. } => Ok(Some(binding)),
                        table::Added::Refused(r) => Err(Some(r)),
                        table::Added::Closed => Err(None),
                    },
                    Err(_) => Err(None),
                },
                CommandEdit::Retarget(b, key) => match ft_prefs_core::prefs::CommandTarget::new(key.clone()) {
                    Ok(target) => edited(table.retarget(*b, target, save)),
                    Err(_) => Err(None),
                },
                CommandEdit::Remove(b) => edited(table.remove(*b, &mut reg, save)),
            }
        });
        if let Some(e) = refused {
            log(&format!("settings: 指令快捷键 not saved ({e:?})"));
        }
        let failed = with(|a| a.table.take_failed()).unwrap_or_default();
        log_failed(&failed);
        let Some(done) = done else { return not_saved() };
        match done {
            Err(Some(table::Refusal::NotSaved(table::SaveRefused::Stale { now }))) if attempt == 0 => {
                seen = now;
                continue;
            }
            Err(r) => {
                cmd_hotkeys_publish();
                let name = match &edit {
                    CommandEdit::Add(_, hk) => hotkey_text(*hk),
                    CommandEdit::Retarget(b, _) | CommandEdit::Remove(b) => {
                        with(|a| a.table.command(*b).map(|c| hotkey_text(c.row.stored))).flatten().unwrap_or_default()
                    }
                };
                let reason = match r {
                    Some(r) => settings::hotkeys::refusal_text(r, &name),
                    None => settings::general::text::NOT_SAVED.to_string(),
                };
                log(&format!("settings: 指令快捷键 change not made: {reason}"));
                return CommandDone::Refused(reason);
            }
            Ok(added) => {
                command_list_saved();
                announce_all_retried();
                // Every row the edit tried again, the fixed slots included (a removed row's value is free again).
                if let Some(now) = hotkeys_current() {
                    settings::hotkeys_changed(&now);
                }
                let said = match &edit {
                    CommandEdit::Add(key, hk) => {
                        log(&format!("hotkeys: command {} added", hotkey_text(*hk)));
                        text::added(&target_name(key), &hotkey_text(*hk))
                    }
                    CommandEdit::Retarget(b, key) => {
                        let hk = with(|a| a.table.command(*b).map(|c| c.row.stored)).flatten();
                        log(&format!("hotkeys: command {} retargeted", b.get()));
                        text::retargeted(&hk.map(hotkey_text).unwrap_or_default(), &target_name(key))
                    }
                    CommandEdit::Remove(b) => {
                        log(&format!("hotkeys: command {} removed", b.get()));
                        text::removed(removed.as_deref().unwrap_or_default())
                    }
                };
                write_test_state();
                return CommandDone::Done { said, added };
            }
        }
    }
    not_saved()
}

/// A retarget or remove's answer as the hub reads it: done, or the refusal (`None` after 退出).
fn edited(e: table::Edited) -> Result<Option<table::Binding>, Option<table::Refusal>> {
    match e {
        table::Edited::Done => Ok(None),
        table::Edited::Refused(r) => Err(Some(r)),
        table::Edited::Closed => Err(None),
    }
}

/// A target's name as the page and the status line say it.
fn target_name(key: &EntryKey) -> String {
    with(|a| a.session.target_label(key).map(|(n, _)| n)).flatten().unwrap_or_else(|| ft_launcher_core::session::key_name(key))
}

/// The picker's matches for `text` (REQ-417: 01's own search, entries and named actions; no content action). With no text,
/// every one: the entries by name, then the actions.
fn cmd_hotkeys_find(text: &str) -> Vec<settings::command_hotkeys::Pick> {
    with(|a| {
        let mut keys = a.session.targets(text);
        if text.trim().is_empty() {
            let mut entries: Vec<_> = a.session.entries().items.iter().map(|i| (i.entry.name.display.to_string(), i.entry.key.clone())).collect();
            entries.sort();
            keys.splice(0..0, entries.into_iter().map(|(_, key)| key));
        }
        keys.into_iter()
            .filter_map(|key| {
                let (name, kind) = a.session.target_label(&key)?;
                Some(settings::command_hotkeys::Pick { key, name, kind })
            })
            .collect()
    })
    .unwrap_or_default()
}

/// The session's `SettingsChanged` after the page's guarded save, with its `SaveSettings` dropped and every other
/// effect applied (R15): the value is already queued by `save_unless_accepted_since`, and a second, unguarded save
/// would write it over an edit accepted in between. `ft-launcher-core` is untouched.
fn dispatch_saved(event: Event) {
    let effects = with(|a| {
        let now = a.start.elapsed().as_millis() as u64;
        let marks = changes_marks(a, &event);
        let effects = guarded("session event", || a.session.handle(now, event));
        advance_revision(marks, effects.as_deref());
        effects
    })
    .flatten()
    .unwrap_or_default();
    for e in without_save(effects) {
        if guarded("effect", || apply(e)).is_none() {
            break;
        }
    }
    gui::refresh();
    show_step();
    write_test_state();
}

/// The echo's effects without its `SaveSettings` (R15). Local to `dispatch_saved`: `dispatch` applies every effect.
fn without_save(effects: Vec<Effect>) -> impl Iterator<Item = Effect> {
    effects.into_iter().filter(|e| !matches!(e, Effect::SaveSettings))
}

/// PR 6: one evaluation after a change of the table or of the two settings (not posted).
fn guard_evaluate(why: &str) -> Option<ft_prefs_core::dnd::Block> {
    guard_run(why)
}

/// PR 6: one evaluation, its log line, and one notice for each row lost while it was handed over: a posted WM_GUARD,
/// or the evaluation that follows a change. What the program in front asks for; `None`: that could not be told.
fn guard_run(why: &str) -> Option<ft_prefs_core::dnd::Block> {
    let h = handles();
    let Some(done) = with(|a| crate::guard::evaluate(&a.prefs, &mut a.table, &mut crate::hotkeys::System { hwnd: h.hwnd })).flatten() else {
        // The app state or the guard is in use (this runs inside a nested loop of a `with`): nothing was evaluated.
        // Only noted, without a borrow; the next borrow of the guard asks again once (sketch v4 section 3.5). No post
        // here: it would run in the same loop (R4).
        crate::guard::not_evaluated();
        log(&format!("guard: {why}: not evaluated (state in use)"));
        return None;
    };
    // Test builds only (finding 15): every evaluation that ran counts, changed or not, so a desktop test sees a
    // trigger even when no row changed (no log line is written then).
    #[cfg(feature = "desktop-tests")]
    GUARD_RUNS.with(|c| c.set(c.get() + 1));
    let mut blocks = None;
    if let ft_prefs_core::dnd::Evaluated::Done { block, reconciled } = &done {
        blocks = Some(*block);
        // Every change of the summon's row is followed by an evaluation.
        key_hook_follow();
        key_hook_aim(*block);
        for (slot, e) in &reconciled.lost {
            log(&format!("hotkeys: {} lost on return ({why}): error {}", slot_name(*slot), e.code));
            // Cause-neutral (B12): the refusal says nothing about who holds the combination. Not through
            // `announce`, whose HotkeyRegistered notices say another program took it.
            let back = *slot == HotkeySlot::Summon && with(|a| taking(a)).unwrap_or(false);
            if let Some(row) = with(|a| a.table.row(*slot)).filter(|_| !back) {
                hold_or_show_linked(&lost_text(row.stored));
            }
        }
        let quiet = reconciled.yielded.is_empty()
            && reconciled.returned.is_empty()
            && reconciled.recovered.is_empty()
            && reconciled.lost.is_empty()
            && reconciled.yield_failed.is_empty();
        if quiet {
            // Cost: an evaluation that changed nothing writes nothing (no log line while typing or dragging).
            return blocks;
        }
        if let Some(now) = hotkeys_current() {
            settings::hotkeys_changed(&now);
        }
    }
    log(&format!("guard: {why}: {done:?}"));
    write_test_state();
    blocks
}

/// The hook takes the summon's combination back now: it works although another program holds it.
fn taking(a: &App) -> bool {
    a.key_hook.as_ref().is_some_and(|h| h.takes)
}

/// 抢回呼出快捷键: the hook takes the summon's combination while the program in front leaves it to us (REQ-420, REQ-422);
/// while it does not, the key is that program's, as for a yielded row.
fn key_hook_aim(block: ft_prefs_core::dnd::Block) {
    with(|a| {
        let hk = a.table.row(HotkeySlot::Summon).stored;
        if let Some(h) = &mut a.key_hook {
            h.want(Some(hk).filter(|hk| h.takes && !block.blocks(HotkeySlot::Summon.class()) && ft_prefs_core::hotkey::form(*hk).is_ok()));
        }
    });
}

/// The hook in or out. It takes the summon back while that switch is on and the summon's combination is ours or another
/// program's. Ours too: a program that takes it by a hook of its own leaves the registration here as it is. It is in for the Win
/// key as well, while that switch is on or a hotkey field records. When it is to take the combination is the next evaluation's
/// to say, that it is not to any more is settled here at once; a tap of the Win key is kept over every program, and [`win_tapped`] asks which it is, so that is settled here as well.
fn key_hook_follow() {
    key_hook_in_or_out();
    with(|a| {
        if let Some(h) = &mut a.key_hook {
            if !h.takes {
                // In for the Win key alone: the combination is its holder's again.
                h.want(None);
            }
            h.keep_taps(crate::takeback::Taps::when(RECORDS.get(), a.prefs.win_tap_summon));
        }
    });
}

fn key_hook_in_or_out() {
    let Some((takes, on, has)) = with(|a| {
        // Refused for any other cause, the row keeps its notice and is not taken back.
        let taken = a.table.refusal(HotkeySlot::Summon).is_some_and(|e| e.code == windows::Win32::Foundation::ERROR_HOTKEY_ALREADY_REGISTERED.0);
        let ours = matches!(a.table.row(HotkeySlot::Summon).status, RowStatus::Registered(_));
        let takes = a.prefs.take_back_summon && (ours || taken);
        if let Some(h) = &mut a.key_hook {
            h.takes = takes;
        }
        (takes, takes || a.prefs.win_tap_summon || RECORDS.get(), a.key_hook.is_some())
    }) else {
        return;
    };
    if !on {
        KEY_HOOK_FAILED.set(false);
    }
    // One that could not be put in is not tried at every evaluation.
    if on == has || KEY_HOOK_FAILED.get() {
        return;
    }
    let hook = if on {
        match crate::takeback::KeyHook::start(handles().hwnd) {
            Ok(mut h) => {
                h.takes = takes;
                Some(h)
            }
            Err(e) => {
                log(&format!("hotkeys: the keyboard hook could not be put in ({e})"));
                KEY_HOOK_FAILED.set(true);
                return;
            }
        }
    } else {
        None
    };
    log(&format!("hotkeys: the keyboard hook is {}", if on { "in" } else { "out" }));
    // The old hook's thread ends outside the borrow.
    let old = with(|a| std::mem::replace(&mut a.key_hook, hook));
    drop(old);
}

/// A hotkey field begins to record, or is done, its last key-ups included: meanwhile a tap of Win does not open Start, which
/// would take the foreground and end the recording before the field could answer (REQ-414).
fn key_hook_recording(on: bool) {
    if RECORDS.replace(on) == on {
        return;
    }
    key_hook_follow();
    if !on {
        guard_evaluate("recording ended");
    }
}

/// A switch or choice of the 快捷键 page: saved on the preferences as accepted, once more on newer ones after a stale save, as
/// 详细日志 is; then the hook follows.
fn hotkeys_switch(edit: settings::HotkeysSwitch) -> Result<settings::HotkeysNow, String> {
    let not_saved = || settings::general::text::NOT_SAVED.to_string();
    let mut seen = with(|a| a.store.accepted(Group::Preferences)).ok_or_else(not_saved)?;
    drain_mailboxes();
    for attempt in 0..2 {
        let saved = with(|a| {
            let p = edit.on(&a.prefs);
            a.store.save_unless_accepted_since(ft_prefs_core::groups::Value::Preferences(p.clone()), seen).map(|()| a.prefs = p)
        })
        .ok_or_else(not_saved)?;
        match saved {
            Ok(()) => break,
            Err(crate::storage::SaveRefusal::Stale { now }) if attempt == 0 => {
                seen = now;
                drain_mailboxes();
            }
            Err(crate::storage::SaveRefusal::Stale { .. }) => {
                drain_mailboxes();
                return Err(settings::general::text::FILE_CHANGED.to_string());
            }
            Err(crate::storage::SaveRefusal::Refused(e)) => {
                log(&format!("settings: preferences not saved ({e:?})"));
                return Err(not_saved());
            }
        }
    }
    // The person asks again: a hook that could not be put in is tried once more.
    KEY_HOOK_FAILED.set(false);
    // At once, also when the program in front cannot be told now.
    key_hook_follow();
    guard_evaluate("hotkey switch changed");
    write_test_state();
    hotkeys_current().ok_or_else(not_saved)
}

/// [`crate::takeback::WM_TAKEN`]: the hook kept a press. A key of ours goes round through the system first, so that the
/// window may take the foreground (`takeback.rs`). `tap`: it was a tap of the Win key, kept then.
fn relay_taken(tap: Option<Instant>) {
    use crate::takeback::{press, Relay};
    let relay = with(|a| {
        a.key_hook.as_mut().map_or(Relay::None, |t| t.relay(tap))
    });
    match relay {
        // Outside the borrow: the system asks the hooks before this returns.
        Some(Relay::Press(vk)) if !press(vk) => relayed(),
        Some(Relay::None) => on_taken(),
        _ => {}
    }
}

/// The key came round, or did not: the modifiers were up already, or the time ran out.
fn relayed() {
    if with(|a| a.key_hook.as_mut().is_some_and(|t| t.relayed())) == Some(true) {
        on_taken();
    }
}

/// The hook kept a press of the summon's combination from the program in front, or a tap of the Win key from the system. From here
/// it is what the summon's WM_HOTKEY is: the same refusals, the recorder first, then the summon.
fn on_taken() {
    if summon_refused_by_dialog("the summon hotkey") {
        return;
    }
    let Some((kept, wanted)) = with(|a| {
        let kept = a.key_hook.as_mut().map(|h| h.take_kept()).unwrap_or_default();
        (kept, kept.wanted(taking(a), a.prefs.win_tap_summon))
    }) else {
        return;
    };
    // The hook may still be in though the switch a press was kept for went off on the way. A tap goes back to the system, before
    // the combination that came after it.
    if let Some(at) = kept.tap.filter(|_| wanted.tap.is_none()) {
        win_tapped(at);
    }
    if wanted == crate::wintap::Kept::default() {
        log("hotkeys: a kept press dropped: switched off on its way");
        return;
    }
    let Some((pressed, checked)) = with(|a| {
        let checked = a.key_hook.is_some().then(|| crate::guard::taken(&a.prefs, HotkeySlot::Summon));
        (a.table.row(HotkeySlot::Summon).stored, checked)
    }) else {
        return;
    };
    if !matches!(checked, Some(ft_prefs_core::dnd::Press::Deliver(_))) {
        log(&format!("hotkeys: {} dropped ({checked:?})", if wanted.tap.is_some() { "a tap of the Win key".to_string() } else { format!("taken back {}", hotkey_text(pressed)) }));
        if let Some(at) = wanted.tap.filter(|_| checked == Some(ft_prefs_core::dnd::Press::Blocked)) {
            // Another program came to the front on the way.
            win_tapped(at);
        }
        return;
    }
    let to = press_goes_to(settings::recording(), nested_loop_running(handles().hwnd));
    if to == PressTo::Recorder && settings::hotkey_pressed(pressed) {
        return;
    }
    summon_by(HotkeySlot::Summon);
}

/// The hook kept a tap of the Win key from the system. What becomes of it is asked now, not taken from the last evaluation: a
/// program may have come to the front, or changed its size, with none since (REQ-440, REQ-441). `at`: when the hook kept it.
fn win_tapped(at: Instant) {
    use crate::wintap::Tap;
    if settings::swallowing() {
        // The field's (REQ-414), which knows a tap by the keys it gets.
        return;
    }
    let Some(block) = guard_evaluate("a tap of the Win key") else {
        log("hotkeys: a tap of the Win key dropped: the program in front could not be told");
        return;
    };
    // Switched off, or on its way out, since the hook kept it: the system's again. `KeyHook` may be gone by now, but its thread
    // keeps the hook in for longer than a tap may be given back, and so still minds the Win key the person may hold.
    let tap = with(|a| crate::wintap::becomes(a.prefs.win_tap_summon && a.key_hook.is_some(), a.prefs.fullscreen_win_tap, block));
    match tap {
        Some(Tap::Start) => crate::takeback::give_tap(at),
        Some(Tap::Summon) => relay_taken(Some(at)),
        Some(Tap::Nothing) | None => {}
    }
}

/// PR 6: a row that could not be registered again when the foreground let it go (`Why::Lost`).
fn lost_text(hk: Hotkey) -> String {
    trf!("FinalTools：快捷键 {} 暂时无法重新启用。打开快捷键页时会重试，也可以在那里录制其他快捷键。{HOTKEY_LINK}。", "FinalTools: {} can't be turned on again for now. It is retried when the Shortcuts page opens, and you can record another shortcut there. {HOTKEY_LINK}.", hotkey_text(hk))
}

/// PR 6: 加入不呼出名单's two success notices; its failures go through [`tool_failed_text`] (03's REQ-307).
pub mod no_summon_text {
    use ft_common::lang::Text;
    use ft_common::trf;

    /// `已把 X 加入不呼出名单。`
    pub fn added(name: &str) -> String {
        trf!("已把 {name} 加入不呼出名单。", "Added {name} to the do-not-summon list.")
    }
    /// `X 已在不呼出名单中。`
    pub fn already(name: &str) -> String {
        trf!("{name} 已在不呼出名单中。", "{name} is already in the do-not-summon list.")
    }
    /// Another copy of FinalTools in front (the origin is never a window of this process).
    pub const OURS: Text = Text::new("不能把 FinalTools 加入不呼出名单。", "FinalTools can't be added to the do-not-summon list.");
}

/// PR 6 (REQ-422 way ①): the origin window's program on the list. A closed origin is `NoWindow`; a live one whose
/// program cannot be read is `Refused`; a frame host whose app is not found, or whose app's file cannot be read, is
/// `Unsupported` (D12, finding 8 of review round 3): three notices (B6). The save is the page's own hub,
/// [`quiet_apply`] (B7).
fn no_summon_add(origin: Option<HWND>) -> ActionOutcome {
    use ft_prefs_core::prefs::{NameError, ProgramName};
    let Some(w) = origin.filter(|w| crate::guard::alive(*w)) else { return ActionOutcome::Failed(Failure::NoWindow) };
    // A window of FinalTools is never the origin (02's REQ-287, 03). D9 lets an open settings window be the origin the
    // input window hands back to; the action's target is checked by process, whatever the file is called (finding 13).
    if crate::dialogs::ours(w) {
        return ActionOutcome::Failed(Failure::NoWindow);
    }
    let file_name = match lookup_outcome(ft_prefs_core::dnd::listed(&crate::guard::hosted(w)), || !crate::guard::alive(w)) {
        Ok(n) => n,
        Err(f) => return ActionOutcome::Failed(f),
    };
    let name = match ProgramName::new(&file_name) {
        Ok(n) => n,
        Err(NameError::Ours) => {
            show_notice(no_summon_text::OURS.s());
            return ActionOutcome::Cancelled;
        }
        Err(_) => return ActionOutcome::Failed(Failure::Refused),
    };
    let Some(base) = quiet_current() else { return ActionOutcome::Failed(Failure::Unsaved) };
    match quiet_apply(settings::QuietEdit::Add(name.clone()), &base) {
        settings::QuietDone::Applied(_) => {
            show_notice(&no_summon_text::added(&name.short()));
            ActionOutcome::Done
        }
        settings::QuietDone::Already(_) => {
            show_notice(&no_summon_text::already(&name.short()));
            ActionOutcome::Done
        }
        settings::QuietDone::Stale(_) | settings::QuietDone::Refused { .. } => ActionOutcome::Failed(Failure::Unsaved),
    }
}

/// 加入不呼出名单's lookup as an outcome: a name, or the failure whose notice it gets. `gone`: asked only for an
/// unreadable plain program (closed between the two reads, or live and unreadable).
fn lookup_outcome(listed: ft_prefs_core::dnd::Listed, gone: impl FnOnce() -> bool) -> Result<String, Failure> {
    use ft_prefs_core::dnd::Listed;
    match listed {
        Listed::Name(n) => Ok(n),
        Listed::Unsupported => Err(Failure::Unsupported),
        Listed::Unreadable => Err(if gone() { Failure::NoWindow } else { Failure::Refused }),
    }
}

/// What the 免打扰 page shows (its `QuietHooks::current`).
fn quiet_current() -> Option<settings::QuietNow> {
    with(|a| settings::QuietNow { fullscreen_dnd: a.prefs.fullscreen_dnd, list: a.prefs.no_summon.clone() })
}

/// The 免打扰 page's hub (its `QuietHooks::apply`), and 加入不呼出名单's save (B7): the generation is read before the
/// drain, the edit is merged against the drained preferences, and a Stale answer drains and merges again once. Each
/// of the three edits is a set operation (the switch to a value, a name in, a name out), so a merge over an outside
/// edit never undoes it, and `base` (the values the page showed) decides nothing; the page shows the answer. After
/// a save: the open page is told, and one evaluation runs in the same message.
fn quiet_apply(edit: settings::QuietEdit, base: &settings::QuietNow) -> settings::QuietDone {
    use settings::QuietDone;
    let refused = |now: Option<settings::QuietNow>| QuietDone::Refused {
        reason: settings::quiet::text::NOT_SAVED.to_string(),
        now: now.unwrap_or_else(|| base.clone()),
    };
    let end = quiet_run(&mut AppQuiet, &edit);
    let now = quiet_current();
    match end {
        QuietEnd::Applied => {
            let Some(now) = now else { return refused(None) };
            settings::quiet_changed(&now);
            guard_evaluate("quiet changed");
            write_test_state();
            QuietDone::Applied(now)
        }
        QuietEnd::Already => QuietDone::Already(now.unwrap_or_else(|| base.clone())),
        QuietEnd::Stale => QuietDone::Stale(now.unwrap_or_else(|| base.clone())),
        QuietEnd::Refused | QuietEnd::Busy => refused(now),
    }
}

/// What the 免打扰 hub's order needs from the app (finding 1 of review round 2), so the order runs over a real store
/// in a unit test, as `HubSide` does for the 快捷键 page: the store's generation, the mailbox drain, and one merge and
/// guarded save. `None` from a step: the app state was in use.
trait QuietSide {
    fn accepted(&mut self) -> Option<u64>;
    fn drain(&mut self);
    fn merge_save(&mut self, edit: &settings::QuietEdit, seen: u64) -> Option<QuietSaved>;
}

/// One merge and guarded save.
#[derive(Clone, Debug, PartialEq, Eq)]
enum QuietSaved {
    /// Saved, and the merged value is in force.
    Saved,
    /// The name is already on the list: nothing written.
    Already,
    /// The store accepted a newer file since the generation given; `now` is the generation as it stands.
    Stale(u64),
    /// The save boundary refused the value.
    Refused(String),
}

/// How the hub's order ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum QuietEnd {
    Applied,
    Already,
    Stale,
    Refused,
    /// The app state was in use.
    Busy,
}

/// The hub's order (B7): the generation is read first, then the mailboxes are drained (an outside edit the store
/// accepted lands in the preferences in force), then the edit is merged into them and saved unless the store
/// accepted a newer file since; on a first Stale, drained and merged once more under the fresh generation; a second
/// Stale is the answer.
fn quiet_run(side: &mut impl QuietSide, edit: &settings::QuietEdit) -> QuietEnd {
    let Some(mut seen) = side.accepted() else { return QuietEnd::Busy };
    side.drain();
    for attempt in 0..2 {
        match side.merge_save(edit, seen) {
            None => return QuietEnd::Busy,
            Some(QuietSaved::Saved) => return QuietEnd::Applied,
            Some(QuietSaved::Already) => return QuietEnd::Already,
            Some(QuietSaved::Stale(fresh)) if attempt == 0 => {
                seen = fresh;
                side.drain();
            }
            Some(QuietSaved::Stale(_)) => {
                side.drain();
                return QuietEnd::Stale;
            }
            Some(QuietSaved::Refused(_)) => return QuietEnd::Refused,
        }
    }
    QuietEnd::Stale
}

/// The merge and the guarded save, shared by the program's side and the unit test's: each of the three edits is a set
/// operation (the switch to a value, a name in, a name out), so a merge over an outside edit never undoes it.
fn quiet_save(store: &crate::storage::Store, prefs: &mut Prefs, edit: &settings::QuietEdit, seen: u64) -> QuietSaved {
    use ft_prefs_core::prefs::Listed;
    use settings::QuietEdit;
    let mut p = prefs.clone();
    match edit {
        QuietEdit::Fullscreen(on) => p.fullscreen_dnd = *on,
        QuietEdit::Add(name) => {
            let (list, listed) = p.no_summon.with(name.clone());
            if listed == Listed::Already {
                return QuietSaved::Already;
            }
            p.no_summon = list;
        }
        QuietEdit::Remove(name) => p.no_summon = p.no_summon.without(name.as_str()),
    }
    match store.save_unless_accepted_since(ft_prefs_core::groups::Value::Preferences(p.clone()), seen) {
        Ok(()) => {
            *prefs = p;
            QuietSaved::Saved
        }
        Err(crate::storage::SaveRefusal::Stale { now }) => QuietSaved::Stale(now),
        Err(crate::storage::SaveRefusal::Refused(e)) => QuietSaved::Refused(format!("{e:?}")),
    }
}

/// The hub's side in the program: the store, `drain_mailboxes`, and the preferences in force.
struct AppQuiet;

impl QuietSide for AppQuiet {
    fn accepted(&mut self) -> Option<u64> {
        with(|a| a.store.accepted(Group::Preferences))
    }

    fn drain(&mut self) {
        drain_mailboxes();
    }

    fn merge_save(&mut self, edit: &settings::QuietEdit, seen: u64) -> Option<QuietSaved> {
        let saved = with(|a| quiet_save(&a.store, &mut a.prefs, edit, seen));
        match &saved {
            Some(QuietSaved::Stale(_)) => log("settings: preferences.json changed under a 免打扰 edit"),
            Some(QuietSaved::Refused(e)) => log(&format!("settings: preferences not saved ({e})")),
            _ => {}
        }
        saved
    }
}

/// Each row the system refused, tried again outside the page (Q3 a): each opening of the settings window and a second
/// start. `why` goes in the log line. Changes nothing about the summon itself (SAFE-401).
fn retry_unavailable(why: &str) {
    retry_each(|slot, stored, status| {
        let result = match status {
            RowStatus::Registered(id) => format!("registered {}", id.get()),
            RowStatus::Unavailable(_) => "taken".to_string(),
            // PR 6: a retry never runs on a yielded row (retry tries Taken and Lost only).
            RowStatus::Yielded => "yielded".to_string(),
        };
        log(&format!("hotkeys: retry {} {} ({why}): {result}", slot_name(slot), hotkey_text(stored)));
    });
}

/// The 快速设置 page looks again, every few seconds while it shows: the hotkeys other programs hold, and the system's
/// screenshot program. Only a change is logged.
fn guide_watch() {
    retry_each(|slot, stored, status| {
        if matches!(status, RowStatus::Registered(_)) {
            log(&format!("hotkeys: {} {} is free again and registered", slot_name(slot), hotkey_text(stored)));
        }
    });
    shot_settings::follow_system();
}

fn retry_each(mut tell: impl FnMut(HotkeySlot, Hotkey, RowStatus)) {
    let h = handles();
    let mut changed = false;
    for slot in with(|a| a.table.slots()).unwrap_or_default() {
        let Some((tried, stored)) = with(|a| (a.table.retry(slot, &mut crate::hotkeys::System { hwnd: h.hwnd }), a.table.row(slot).stored)) else { break };
        let Some(status) = tried else { continue };
        changed |= matches!(status, RowStatus::Registered(_));
        tell(slot, stored, status);
    }
    // PR 6: a row registered by the retry is judged against the foreground before the page reads it (A1).
    guard_evaluate("retry");
    if changed {
        if let Some(now) = hotkeys_current() {
            settings::hotkeys_changed(&now);
        }
    }
    write_test_state();
}

/// Page entry, or the window active again on the page: each row the system refused is tried again.
fn hotkeys_retry() -> Option<settings::HotkeysNow> {
    retry_unavailable("page shown");
    hotkeys_current()
}

/// The settings window on `page`, from outside the input window (the tray's 设置, a notice's click). An open window on
/// a page whose typed field refuses the switch (REQ-404, REQ-405) comes forward and keeps its page, as for a click in
/// the page list; after a switch that succeeds the page's first control has the focus.
fn open_settings_at(entry: fn(HWND) -> settings::Entry, page: Option<settings::PageId>) {
    let h = handles();
    let look = settings_look();
    // The window grows out of an input window that shows, which goes once the window lies under it.
    let over = look.as_ref().is_some_and(|l| l.from.is_some());
    if !over {
        hide_from_outside();
    }
    retry_unavailable("settings opened");
    let entry = entry(h.input);
    let from = match entry {
        settings::Entry::Notice { .. } => "notice",
        _ => "tray",
    };
    let started = match look {
        None => Started::Failed(Failure::Refused),
        Some(look) => settings::open(entry, page, look, SETTINGS_HOOKS, || {}),
    };
    if over {
        hide_from_outside();
    }
    log(&format!("settings ({from}): {started:?}"));
}

/// The history's hotkey equal to the summon's at start: the summon keeps it, the history's is not registered (the
/// code owner's ruling of 2026-12-06); a click on the notice opens 快捷键 (REQ-401 ③).
fn equal_at_start_text(hk: Hotkey) -> String {
    trf!("FinalTools：剪贴板历史的快捷键 {} 与输入窗的呼出快捷键相同，暂时无法用它呼出剪贴板历史。{HOTKEY_LINK}把它换成另一个快捷键。", "FinalTools: the clipboard history shortcut {} is the same as the summon shortcut, so it can't open the clipboard history for now. {HOTKEY_LINK} and choose another shortcut.", hotkey_text(hk))
}

/// A stored launcher hotkey of a form that is not a hotkey (REQ-416 ③).
fn launcher_bad_form_text(hk: Hotkey) -> String {
    trf!(
        "FinalTools：保存的呼出快捷键 {} 不是可用的组合，没有启用。{HOTKEY_LINK}更换快捷键；在此之前，再次启动 FinalTools 即可呼出输入窗。",
        "FinalTools: the saved summon shortcut {} is not a usable combination and is not in use. {HOTKEY_LINK} and change the shortcut. Until then, start FinalTools again to open the launcher.",
        hotkey_text(hk)
    )
}

/// A stored history hotkey of a form that is not a hotkey (REQ-416 ③).
fn history_bad_form_text(hk: Hotkey) -> String {
    trf!("FinalTools：保存的剪贴板历史快捷键 {} 不是可用的组合，没有启用。{HOTKEY_LINK}更换剪贴板历史的快捷键。", "FinalTools: the saved clipboard history shortcut {} is not a usable combination and is not in use. {HOTKEY_LINK} and change the clipboard history shortcut.", hotkey_text(hk))
}

fn equal_hotkeys_text(hk: Hotkey, of_history: bool) -> String {
    let (mine, other) = if of_history { (tr!("剪贴板历史", "clipboard history"), tr!("输入窗的呼出", "summon")) } else { (tr!("输入窗的呼出", "summon"), tr!("剪贴板历史", "clipboard history")) };
    trf!("FinalTools：快捷键 {} 已用作{other}快捷键，{mine}快捷键的这次更改没有生效，仍使用原来的快捷键。", "FinalTools: {} is already the {other} shortcut, so this change to the {mine} shortcut did not take effect. The earlier shortcut is still used.", hotkey_text(hk))
}

/// New clipboard history settings, from the link or `clipboard.json`, applied without a restart (REQ-297). A
/// history hotkey equal to the launcher's is refused with a notice and the earlier one stays (REQ-249).
fn apply_clip_settings(mut s: ClipSettings) {
    let Some((refused, stored)) = with(|a| (a.table.refuses(HotkeySlot::History, s.hotkey), a.table.row(HotkeySlot::History).stored)) else { return };
    if refused.is_some() {
        show_notice(&equal_hotkeys_text(s.hotkey, true));
        s.hotkey = stored;
    }
    with(|a| a.clip = s);
    // 04's PR 9 (H2): an outside edit that would remove items is held and told; it removes only once confirmed.
    pr9::arrive(s);
    let Some(settings) = with(|a| history_settings(a.session.settings(), &s)) else { return };
    history_dispatch(clip::Event::SettingsChanged(settings));
    adopt(HotkeySlot::History, s.hotkey);
    settings::more::refresh();
}

/// One event through the history's session, then its effects, in order; then the preview follows the highlight.
fn history_dispatch(event: clip::Event) {
    let effects = with(|a| guarded("history event", || a.history.session.handle(event))).flatten().unwrap_or_default();
    for e in effects {
        if guarded("history effect", || apply_history(e)).is_none() {
            break;
        }
    }
    follow_highlight();
    write_test_state();
}

/// Asks the worker for the preview of the highlighted item when it changed (REQ-250, REQ-263).
fn follow_highlight() {
    with(|a| {
        if !a.history.session.visible() {
            return;
        }
        let pane = a.history.session.layout().as_ref().and_then(crate::history::preview_pane);
        if let Some((id, pane)) = a.history.preview_wanted(pane) {
            a.history.send(Job::Preview { id, pane });
        }
    });
}

fn apply_history(effect: clip::Effect) {
    let h = handles();
    match effect {
        clip::Effect::Show { placement, .. } => {
            // A take of an earlier showing that is still unanswered is no longer this window's (REQ-282).
            with(|a| a.pending_take = None);
            // A press before this showing was not in the history: its double-click takes nothing.
            with(|a| a.history_pressed = false);
            surface_step(surface::Event::Shown { mode: Mode::History, foreground: foreground() }, None);
            with(|a| a.history.start_worker(h.hwnd.0 as isize, WM_HISTORY_WORKER));
            hgui::clear_text();
            place_history(placement);
            hgui::show();
        }
        clip::Effect::Focus => {
            // Back to the front as it is; the origin becomes the window in front now (REQ-248, REQ-287).
            surface_step(surface::Event::Shown { mode: Mode::History, foreground: foreground() }, None);
            with(|a| a.history.hold = false);
            hgui::focus();
        }
        clip::Effect::Hide { restore_origin } => {
            // The surface forgets the origin as it hides; a paste that follows goes to it (REQ-280, REQ-287).
            with(|a| {
                a.handed = if restore_origin { a.surface.origin() } else { None };
                a.history.release();
            });
            surface_step(surface::Event::Hidden { mode: Mode::History, restore: restore_origin }, None);
            // Hidden, not switched: an engine that started while the history was shown is taken now.
            if with(|a| a.surface.shown().is_none()).unwrap_or(false) {
                attach_engine();
            }
        }
        clip::Effect::Move { placement, .. } => place_history(placement),
        clip::Effect::SetText(text) => hgui::set_text(&text),
        clip::Effect::Redraw => hgui::refresh(),
        clip::Effect::Search(r) => with(|a| a.history.send(Job::Search(r))).unwrap_or(()),
        clip::Effect::SaveRemembered(at) => {
            if let Some(e) = with(|a| a.history.engine.clone()).flatten() {
                e.remember(at);
            }
        }
        clip::Effect::RememberFromNow => remember_from_now(),
        // REQ-401 ③: the history-taken notice carries the entry too (S4).
        clip::Effect::Notify(n @ clip::Notice::HotkeyUnavailable(_)) => show_linked_notice(&history_notice_text(&n)),
        clip::Effect::Notify(n) => show_notice(&history_notice_text(&n)),
        clip::Effect::Take { id, mode } => {
            let queued = with(|a| {
                a.take_ticket += 1;
                let ticket = a.take_ticket;
                a.pending_take = Some(ticket);
                a.ops.as_ref().is_some_and(|o| o.send(Op::Take { ticket, id, mode }))
            })
            .unwrap_or(false);
            if !queued {
                with(|a| a.pending_take = None);
                history_dispatch(clip::Event::TakeDone(Err(Refusal::StoreFailed)));
            }
        }
        clip::Effect::Paste | clip::Effect::Settle => {
            let paste = matches!(effect, clip::Effect::Paste);
            let origin = with(|a| a.handed.take()).flatten().map(|w| w.0 as isize);
            trace(|| format!("take written: {} toward the origin {}", if paste { "paste" } else { "settle" }, origin.unwrap_or(0)));
            if !send_op(Op::Deliver { origin, paste }) && paste {
                history_dispatch(clip::Event::Pasted { sent: false });
            }
        }
        clip::Effect::Pin(id) => change(Op::Pin(id)),
        clip::Effect::Unpin(id) => change(Op::Unpin(id)),
        clip::Effect::Delete(id) => change(Op::Delete(id)),
        clip::Effect::Clear(c) => change(Op::Clear(c)),
        clip::Effect::ShowItemMenu { id, items } => {
            match show_menu(items, history_item_look, history_menu_point()) {
                Some(item) => history_dispatch(clip::Event::MenuChosen { id, item }),
                None => history_dispatch(clip::Event::MenuClosed),
            }
            after_history_modal();
        }
        clip::Effect::ShowWindowMenu(scopes) => {
            match show_menu(scopes, |k| (0, '\u{E74D}', clear_label(*k).to_string()), history_menu_point()) {
                Some(scope) => history_dispatch(clip::Event::WindowMenuChosen(scope)),
                None => history_dispatch(clip::Event::MenuClosed),
            }
            after_history_modal();
        }
        clip::Effect::AskClear(scope) => {
            let (dpi, font) = with(|a| (a.font_dpi, a.font)).unwrap_or((96, HFONT::default()));
            let what = clear_question(scope);
            #[cfg(feature = "desktop-tests")]
            {
                with(|a| a.dialog_open = Some(clear_label(scope).to_string()));
                write_test_state();
            }
            let answer = ask_clear(h.history, what, dpi, font);
            #[cfg(feature = "desktop-tests")]
            with(|a| a.dialog_open = None);
            history_dispatch(clip::Event::ClearAnswered(answer.map(|pinned_too| Clear { kind: scope, pinned_too })));
            after_history_modal();
        }
    }
}

/// Queues a command for the history's command thread; false when there is none.
fn send_op(op: Op) -> bool {
    with(|a| a.ops.as_ref().is_some_and(|o| o.send(op))).unwrap_or(false)
}

/// A pin, unpin, delete or clear; refused at once when it cannot be queued.
fn change(op: Op) {
    if !send_op(op) {
        history_dispatch(clip::Event::Refused(Refusal::StoreFailed));
    }
}

/// The command thread's answers: a take's outcome, a refused change, the paste's fate.
fn drain_history_ops() {
    let Some(answers) = with(|a| a.ops.as_ref().map(Ops::answers).unwrap_or_default()) else { return };
    for answer in answers {
        match answer {
            Done::Take { ticket, id, reply } => {
                let current = with(|a| {
                    if let Err(r) = reply.result {
                        a.history.take_refused(id, r);
                    }
                    let current = a.pending_take == Some(ticket);
                    if current {
                        a.pending_take = None;
                    }
                    current
                })
                .unwrap_or(false);
                trace(|| format!("take {ticket} answered: written {}, current {current}", reply.result.is_ok()));
                if current {
                    history_dispatch(clip::Event::TakeDone(reply.result));
                }
            }
            Done::Changed(Ok(())) => {}
            Done::Changed(Err(r)) => history_dispatch(clip::Event::Refused(r)),
            Done::Delivered { paste, outcome } => {
                trace(|| format!("delivered: paste {paste}, {outcome:?}"));
                if paste {
                    history_dispatch(clip::Event::Pasted { sent: outcome == Delivered::Sent });
                }
            }
        }
    }
}

/// After a menu or the clear dialog of the history: back to the search box, or hidden when the user went to
/// another application meanwhile (REQ-252).
fn after_history_modal() {
    let h = handles();
    if !history_shown() || !with(|a| a.history.session.visible()).unwrap_or(false) {
        return;
    }
    // SAFETY: plain queries and focusing our own control.
    unsafe {
        if counts_as_ours(GetForegroundWindow()) {
            let _ = SetFocus(Some(h.history));
        } else {
            history_dispatch(clip::Event::Deactivated);
        }
    }
}

/// An item menu entry with the key that does the same beside it (REQ-276, REQ-277).
fn history_item_look(item: &clip::MenuItem) -> (u8, char, String) {
    let (group, glyph, name) = match item {
        clip::MenuItem::Paste => (0, '\u{E77F}', tr!("粘贴", "Paste")),
        clip::MenuItem::CopyOnly => (0, '\u{E8C8}', tr!("仅复制", "Copy only")),
        clip::MenuItem::Pin => (1, '\u{E718}', tr!("置顶", "Pin")),
        clip::MenuItem::Unpin => (1, '\u{E77A}', tr!("取消置顶", "Unpin")),
        clip::MenuItem::Delete => (1, '\u{E74D}', tr!("删除", "Delete")),
    };
    (group, glyph, format!("{name}\t{}", item.key_label()))
}

/// The window menu's clear commands (REQ-292).
fn clear_label(scope: Option<Kind>) -> &'static str {
    match scope {
        None => tr!("清空全部", "Clear all"),
        Some(Kind::Text) => tr!("清空文本", "Clear text"),
        Some(Kind::Image) => tr!("清空图片", "Clear images"),
        Some(Kind::Files) => tr!("清空文件", "Clear files"),
    }
}

/// What the clear dialog asks (REQ-292, REQ-293).
fn clear_question(scope: Option<Kind>) -> &'static str {
    match scope {
        None => tr!("清空全部历史项", "Clear all history items"),
        Some(Kind::Text) => tr!("清空全部文本项", "Clear all text items"),
        Some(Kind::Image) => tr!("清空全部图片项", "Clear all image items"),
        Some(Kind::Files) => tr!("清空全部文件项", "Clear all file items"),
    }
}

/// Where a history menu opens: at the pointer after a right-click, else under the highlighted row, or under the
/// search box when no row is highlighted.
fn history_menu_point() -> POINT {
    let h = handles();
    let (at_pointer, spot) = with(|a| {
        let l = a.history.session.layout()?;
        let v = a.history.session.view();
        let spot = match v.selected.filter(|s| *s >= v.top && *s < v.top + l.rows as usize) {
            Some(s) => {
                let r = l.row((s - v.top) as u32);
                POINT { x: r.left + l.dpi.px(48), y: r.bottom }
            }
            None => POINT { x: l.search_box.left, y: l.search_box.bottom },
        };
        Some((a.menu_at == MenuAt::Pointer, spot))
    })
    .flatten()
    .unwrap_or((true, POINT::default()));
    if at_pointer {
        return pointer();
    }
    let mut pt = spot;
    // SAFETY: converting a point of our own window.
    unsafe {
        let _ = ClientToScreen(h.history, &mut pt);
    }
    pt
}

fn history_notice_text(n: &clip::Notice) -> String {
    match n {
        clip::Notice::HotkeyUnavailable(hk) => trf!(
            "FinalTools：快捷键 {} 已被其他程序占用，暂时无法用它呼出剪贴板历史。{HOTKEY_LINK}更换剪贴板历史的快捷键。",
            "FinalTools: {} is taken by another program, so it can't open the clipboard history for now. {HOTKEY_LINK} and change the clipboard history shortcut.",
            hotkey_text(*hk)
        ),
        clip::Notice::Refused(r) => refusal_text(r),
        clip::Notice::SkippedPaths(n) => trf!(zh: ("FinalTools：已复制，略过了 {n} 项已不存在的路径。"), en: ("FinalTools: copied, leaving out {}.", lang::count(*n, "path that no longer exists", "paths that no longer exist"))),
        clip::Notice::PasteByHand => tr!("FinalTools：内容已复制到剪贴板，但没能自动粘贴，请手动粘贴（Ctrl+V）。", "FinalTools: the content is on the clipboard but could not be pasted automatically. Paste it yourself (Ctrl+V).").to_owned(),
    }
}

/// The notice for a refused history command (REQ-236, REQ-243, REQ-245, REQ-286). The wording is the
/// implementation's choice; each says what failed and what was left unchanged.
fn refusal_text(r: &Refusal) -> String {
    let text = match r {
        Refusal::Gone => tr!("这一条已不在历史里。", "This item is no longer in the history."),
        Refusal::PinnedFull => tr!("置顶的条目已达上限，请先取消一些置顶。", "The limit of pinned items is reached. Unpin some first."),
        Refusal::ImageUnavailable => tr!("这张图片不可用，没有复制。可以删除这一条。", "This image is not available and was not copied. You can delete this item."),
        Refusal::TextDamaged => tr!("这一条的内容已损坏，无法使用，已从历史里移除。", "This item's content is damaged and can't be used. It was removed from the history."),
        Refusal::AllPathsGone => tr!("这一条里的文件都已不存在，没有复制。可以删除这一条。", "None of the files in this item exist any more, so nothing was copied. You can delete this item."),
        Refusal::ClipboardBusy => tr!("剪贴板正被其他程序占用，没有复制。请稍后再试。", "Another program is using the clipboard, so nothing was copied. Try again later."),
        Refusal::ClipboardEmptied => tr!("写入剪贴板失败：剪贴板已被清空，这一条没能写入。请再试一次。", "Could not write to the clipboard: it was emptied, and this item was not written. Try again."),
        Refusal::OutOfRange(_) => tr!("设置的值超出了允许的范围。", "The value is outside the allowed range."),
        Refusal::StoreFailed => tr!("没能保存这次更改，请稍后再试。", "This change could not be saved. Try again later."),
    };
    trf!("FinalTools：{text}", "FinalTools: {text}")
}

/// Moves the history window to its placement at its full size. The font of the dialogs it owns follows its scale.
fn place_history(p: ft_launcher_core::placement::Placement) {
    hgui::place_at(p.x, p.y, p.width, p.max_height);
    set_edit_font(p.dpi.0);
}

fn history_shown() -> bool {
    with(|a| a.surface.shown() == Some(Mode::History)).unwrap_or(false)
}

/// The engine says the history changed (REQ-258, CW-10): the list follows while the window is shown.
fn on_history_changed() {
    let Some(items) = with(|a| a.history.session.visible().then(|| a.history.load())).flatten() else { return };
    history_dispatch(clip::Event::HistoryChanged(items));
}

/// The worker's answers: search results and previews.
fn drain_history_worker() {
    let Some(answers) = with(|a| a.history.answers()) else { return };
    let mut redraw = false;
    for answer in answers {
        match answer {
            Answer::Found { generation, hits } => history_dispatch(clip::Event::Found { generation, hits }),
            Answer::Preview { id, pane, preview } => {
                if with(|a| a.history.preview_read(id, pane, preview)) == Some(true) {
                    history_dispatch(clip::Event::Refused(Refusal::TextDamaged));
                }
                redraw = true;
            }
        }
    }
    if redraw {
        write_test_state();
        hgui::refresh();
    }
}

/// A click in the history window: on a filter chip, at this pixel of the window, or on the row the window drew
/// under the pointer (REQ-269, REQ-273).
fn history_click(x: i32, y: i32, row: Option<u64>) {
    let chip = with(|a| a.history.session.layout().and_then(|l| l.chip_at(x, y))).flatten();
    if let Some(c) = chip {
        history_dispatch(clip::Event::FilterChosen(ft_clip_core::search::Filter::ORDER[c]));
    } else if let Some(r) = row.and_then(history_row_of) {
        history_dispatch(clip::Event::RowClicked(r));
    }
}

/// Where the item a row was drawn for is in the list now; `None` once it has left the list.
fn history_row_of(id: u64) -> Option<usize> {
    with(|a| crate::history::row_of(a.history.session.view(), ft_clip_core::model::ItemId(id))).flatten()
}

/// The window menu, as Ctrl+M opens it.
fn history_window_menu() {
    let composing = hgui::composing();
    history_dispatch(clip::Event::Key { key: clip::WINDOW_MENU_KEY.0, mods: clip::WINDOW_MENU_KEY.1, composing });
}

/// Where an item menu opens: under the selected row, at the pointer after a right-click, or over the bar at the bottom of the
/// window, whose 操作 it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MenuAt {
    Row,
    Pointer,
    Footer,
}

/// A point of the screen, and the corner of the menu that stands there.
#[derive(Clone, Copy)]
struct MenuPlace {
    at: POINT,
    corner: Corner,
}

impl From<POINT> for MenuPlace {
    fn from(at: POINT) -> MenuPlace {
        MenuPlace { at, corner: Corner::TopLeft }
    }
}

/// Over the bar at the bottom of the input window, at its left end or its `right` one.
fn footer_place(right: bool) -> MenuPlace {
    let input = handles().input;
    let mut r = RECT::default();
    // SAFETY: plain queries of our own window.
    let dpi = unsafe {
        let _ = GetWindowRect(input, &mut r);
        GetDpiForWindow(input).max(96)
    };
    let (side, y) = (px(dpi, 8), r.bottom - px(dpi, FOOTER_HEIGHT_DIP));
    match right {
        true => MenuPlace { at: POINT { x: r.right - side, y }, corner: Corner::BottomRight },
        false => MenuPlace { at: POINT { x: r.left + side, y }, corner: Corner::BottomLeft },
    }
}

/// A menu of `items` at `place`, and the one chosen. `look` gives each its group, its glyph and its label; a line parts the
/// groups.
fn show_menu<T>(items: Vec<T>, look: impl Fn(&T) -> (u8, char, String), place: impl Into<MenuPlace>) -> Option<T> {
    let MenuPlace { at, corner } = place.into();
    let (entries, mut items) = menu_entries(items, look);
    #[cfg(feature = "desktop-tests")]
    {
        // A label's key, after a tab, is written after two spaces: a tab separates the labels.
        with(|a| a.menu_open = Some(entries.iter().filter_map(|e| e.label()).map(|l| l.replace('\t', "  ")).collect()));
        write_test_state();
    }
    let chosen = track_menu_from(handles().hwnd, &entries, at, corner);
    #[cfg(feature = "desktop-tests")]
    with(|a| a.menu_open = None);
    chosen.and_then(|i| items.get_mut(i)?.take())
}

/// What a menu of `items` shows, and which item each entry stands for.
fn menu_entries<T>(items: Vec<T>, look: impl Fn(&T) -> (u8, char, String)) -> (Vec<MenuEntry>, Vec<Option<T>>) {
    let (mut entries, mut stands_for, mut last) = (Vec::new(), Vec::new(), None);
    for item in items {
        let (group, glyph, label) = look(&item);
        if last.replace(group).is_some_and(|g| g != group) {
            entries.push(MenuEntry::Separator);
            stands_for.push(None);
        }
        entries.push(MenuEntry::with_glyph(label, glyph));
        stands_for.push(Some(item));
    }
    (entries, stands_for)
}

/// After a menu, prompt or dialog: back to the input box, or hidden when the user went to another application
/// meanwhile (REQ-03).
fn after_modal() {
    let h = handles();
    if with(|a| a.surface.shown().is_none()).unwrap_or(true) {
        return;
    }
    // SAFETY: plain queries and focusing our own control.
    unsafe {
        if counts_as_ours(GetForegroundWindow()) {
            let _ = SetFocus(Some(if history_shown() { h.history } else { h.input }));
        } else if history_shown() {
            dispatch(Event::Deactivated);
        } else {
            launcher_deactivated();
        }
    }
}

pub fn hotkey_text(hk: Hotkey) -> String {
    crate::hotkeys::text(hk)
}

fn notice_text(n: &Notice) -> String {
    match n {
        Notice::HotkeyUnavailable(hk) => trf!(
            "FinalTools：快捷键 {} 已被其他程序占用，暂时无法用它呼出输入窗。{HOTKEY_LINK}更换快捷键；在此之前，再次启动 FinalTools 即可呼出输入窗。",
            "FinalTools: {} is taken by another program, so it can't open the launcher for now. {HOTKEY_LINK} and change the shortcut. Until then, start FinalTools again to open the launcher.",
            hotkey_text(*hk)
        ),
        Notice::LaunchFailed { name } => trf!("无法打开「{name}」：目标不存在、没有权限，或系统拒绝了启动。", "Could not open “{name}”: it does not exist, there is no permission, or Windows refused to start it."),
        Notice::ActionFailed { action, failure } => action_failed_text(action, *failure),
        Notice::NoRoomToConfirm(n) => trf!(
            "没有执行「{}」：这里放不下它的确认步骤。请把输入窗移到更高的屏幕上，或缩小显示比例，再试一次。",
            "“{}” was not run: there is no room here for its confirmation. Move the launcher to a taller screen or lower the display scale, then try again.",
            n.row().display
        ),
        Notice::AttachedFailed { kind, engine, failure } => attached_failed_text(*kind, engine.as_deref(), *failure),
        Notice::ColorCopied(c) => trf!("已复制颜色值 {}", "Copied the color {}", c.hex()),
        Notice::NoteSaved => tr!("已存为笔记。", "Saved as a note.").into(),
        Notice::CommandTarget { hotkey, name, why } => command_target_text(*hotkey, name, *why),
        Notice::PinnedPastLimit { name, limit } => {
            trf!("已固定「{name}」，但固定区最多显示 {limit} 个，所以暂时看不到它。可以在设置中心「输入窗」页调大「固定区显示数量」，或取消固定其他项目。", "“{name}” is pinned, but the pinned area shows at most {limit}, so you can't see it for now. Raise “Number of pinned items shown” on the “Launcher” page of Settings, or unpin something else.")
        }
    }
}

/// 04's REQ-419: a command hotkey whose target is gone or disabled, named by its hotkey; a click opens 快捷键.
fn command_target_text(hk: Hotkey, name: &str, why: TargetState) -> String {
    let state = match why {
        TargetState::Disabled => tr!("已停用", "is disabled"),
        TargetState::Gone | TargetState::Ready => tr!("已不存在", "no longer exists"),
    };
    trf!("{COMMAND_NOTICE} {} 的目标「{name}」{state}。{HOTKEY_LINK}修改或删除它。", "{COMMAND_NOTICE} {} is for “{name}”, which {state}. {HOTKEY_LINK} and change or delete it.", hotkey_text(hk))
}

/// 03's REQ-307 for an action run on what was attached: the kind, the engine, and why; never the attached text,
/// address or path, which the session no longer holds.
fn attached_failed_text(kind: ContentKind, engine: Option<&str>, failure: Failure) -> String {
    const NO_BROWSER: Text = Text::new("系统没有可用的默认浏览器，或拒绝了打开。", "Windows has no usable default browser, or refused to open it.");
    match (kind, failure) {
        (ContentKind::WebSearch, _) => trf!("无法用{}搜索附带的文字：{NO_BROWSER}", "Could not search for the attached text with {}. {NO_BROWSER}", engine.unwrap_or(tr!("网页", "a search engine"))),
        (ContentKind::OpenUrl, _) => trf!("无法打开附带的网址：{NO_BROWSER}", "Could not open the attached address. {NO_BROWSER}"),
        (ContentKind::GoToPath, Failure::Missing) => tr!("无法前往附带的路径：路径不存在，或没有访问权限。", "Could not go to the attached path: it does not exist, or there is no permission.").to_string(),
        (ContentKind::GoToPath, _) => tr!("无法前往附带的路径：系统拒绝了打开这个位置。", "Could not go to the attached path: Windows refused to open this place.").to_string(),
        (ContentKind::CopyPath | ContentKind::OpenInTerminal, _) => file_failed_text(kind, failure),
        // The note is there and is tried again: nothing is lost while the program runs (11's REQ-1136).
        (ContentKind::SaveAsNote, Failure::Unsaved) => tr!("「存为笔记」还没有写进磁盘：文字在笔记窗里，会自动重试。请检查磁盘空间，以及数据文件夹能不能写入。", "“Save as Note” has not reached the disk yet: the text is in the notes window and is tried again automatically. Check the disk space and whether the data folder can be written to.").to_string(),
        (ContentKind::SaveAsNote, _) => tr!("没有存为笔记：这段文字放不进一条笔记，或者笔记现在不能用。", "Not saved as a note: this text does not fit in one note, or notes can't be used now.").to_string(),
    }
}

/// Why copy path or open in terminal failed (03's REQ-307): one text per failure, never the path or the command.
fn file_failed_text(kind: ContentKind, failure: Failure) -> String {
    let name = kind.row().display;
    match failure {
        Failure::NoFolder => trf!("无法{name}：这个文件资源管理器窗口显示的位置没有文件夹路径。", "“{name}” failed: this File Explorer window shows a place that has no folder path."),
        Failure::SeveralTabs => trf!("无法{name}：这个文件资源管理器窗口打开了多个标签页，无法识别当前是哪一个。", "“{name}” failed: this File Explorer window has several tabs open, and it can't be told which one is current."),
        Failure::NoAnswer => trf!("无法{name}：文件资源管理器没有及时响应。", "“{name}” failed: File Explorer did not answer in time."),
        Failure::Gone => trf!("无法{name}：文件资源管理器窗口已关闭。", "“{name}” failed: the File Explorer window was closed."),
        Failure::Missing => trf!("无法{name}：文件或文件夹不存在，或没有访问权限。", "“{name}” failed: the file or folder does not exist, or there is no permission."),
        Failure::NotInstalled => tr!("无法在终端打开：所选的终端没有安装。", "Could not open in terminal: the chosen terminal is not installed.").to_string(),
        Failure::CommandRefused => tr!("没有执行自定义终端命令：它在运行时被拒绝（命令无效，或程序、{path} 的位置不安全）。请在设置中检查这条命令。", "The custom terminal command was not run: it was refused (the command is not valid, or the program or the place of {path} is not safe). Check the command in Settings.").to_string(),
        Failure::TooLong => tr!("无法在终端打开：文件夹路径太长。", "Could not open in terminal: the folder path is too long.").to_string(),
        Failure::Semicolon => tr!("文件夹名含有「;」，Windows Terminal 无法在此打开。", "The folder name contains “;”, so Windows Terminal can't open it here.").to_string(),
        Failure::Unsupported => tr!("无法在终端打开：不在网络文件夹中打开终端。", "Could not open in terminal: terminals are not opened in network folders.").to_string(),
        Failure::ClipboardBusy => tr!("剪贴板被其他程序占用，没有复制。", "Another program is using the clipboard, so nothing was copied.").to_string(),
        Failure::ClipboardEmptied => tr!("复制路径没有完成，剪贴板已被清空。", "The path was not copied, and the clipboard was emptied.").to_string(),
        Failure::ClipboardLate => tr!("复制路径没有及时完成，剪贴板可能稍后改变。", "The path was not copied in time. The clipboard may still change later.").to_string(),
        Failure::TooLate => trf!("没有执行「{name}」：已超时或已重新呼出。", "“{name}” was not run: it took too long, or the launcher was summoned again."),
        // The last three belong to the tools; a file action never fails with them.
        Failure::Refused | Failure::NoWindow | Failure::Disabled | Failure::NoFocus => trf!("无法{name}：系统拒绝了这个操作。", "“{name}” failed: Windows refused."),
        Failure::Unsaved | Failure::DevelopmentBuild => trf!("无法执行「{name}」。", "Could not run “{name}”."),
    }
}

/// The second line of a copy path or open in terminal row: the path, or why the file manager gave none.
fn file_target(target: Result<&str, Unread>) -> String {
    match target {
        Ok(path) => path.to_owned(),
        Err(Unread::NoPath) => tr!("此位置没有文件夹路径", "This place has no folder path").to_string(),
        Err(Unread::SeveralTabs) => tr!("打开了多个标签页", "Several tabs are open").to_string(),
        Err(Unread::NoAnswer) => tr!("文件资源管理器没有响应", "File Explorer does not respond").to_string(),
        Err(Unread::Gone) => tr!("窗口已关闭", "The window was closed").to_string(),
    }
}

/// 03's REQ-307: what failed, by the kind of action and why. A browser is named only where one was asked for.
fn action_failed_text(action: &Action, failure: Failure) -> String {
    let c = match action {
        Action::Content(c) => c,
        Action::Named(n) => return named_failed_text(*n, failure),
    };
    const NO_BROWSER: Text = Text::new("系统没有可用的默认浏览器，或拒绝了打开。", "Windows has no usable default browser, or refused to open it.");
    match (c, failure) {
        (ContentAction::GoToPath(p), Failure::Missing) => trf!("无法前往「{}」：路径不存在，或没有访问权限。", "Could not go to “{}”: the path does not exist, or there is no permission.", clipped(p.text())),
        (ContentAction::GoToPath(p), _) => trf!("无法前往「{}」：系统拒绝了打开这个位置。", "Could not go to “{}”: Windows refused to open this place.", clipped(p.text())),
        (ContentAction::OpenUrl(u), _) => trf!("无法打开「{}」：{NO_BROWSER}", "Could not open “{}”. {NO_BROWSER}", clipped(u.address())),
        (ContentAction::WebSearch(_), _) => trf!("无法打开「{}」：{NO_BROWSER}", "Could not open “{}”. {NO_BROWSER}", clipped(&c.display())),
        (ContentAction::CopyPath(_) | ContentAction::OpenInTerminal(_), _) => file_failed_text(c.kind(), failure),
        // The session keeps none of the text, so this is not asked for: [`Notice::AttachedFailed`] is.
        (ContentAction::SaveAsNote(_), _) => attached_failed_text(c.kind(), None, failure),
    }
}

/// A named action's failure (REQ-307, REQ-313): the action and why.
fn named_failed_text(n: Named, failure: Failure) -> String {
    let name = n.row().display;
    if let Some(text) = tool_failed_text(n, failure) {
        return text;
    }
    match failure {
        Failure::Unsupported => trf!("无法{name}：这台电脑不支持{name}。", "Could not run “{name}”: this computer does not support it."),
        Failure::Unsaved => trf!("FinalTools 的数据没能及时保存到磁盘，所以没有执行「{name}」。请稍后再试，或从开始菜单操作。", "FinalTools could not save its data to the disk in time, so “{name}” was not run. Try again later, or use the Start menu."),
        Failure::DevelopmentBuild => {
            trf!("这份 FinalTools 是开发版本（在构建文件夹中，或由 cargo 启动），不执行「{name}」等电源操作。请使用复制到单独文件夹或安装的版本。", "This FinalTools is a development version (in a build folder, or started by cargo) and does not run “{name}” and other power actions. Use a version that is installed or copied to its own folder.")
        }
        // The others belong to the file actions; a named action never fails with them.
        Failure::Missing
        | Failure::Refused
        | Failure::NoFolder
        | Failure::SeveralTabs
        | Failure::NoAnswer
        | Failure::Gone
        | Failure::NotInstalled
        | Failure::CommandRefused
        | Failure::TooLong
        | Failure::Semicolon
        | Failure::ClipboardBusy
        | Failure::ClipboardEmptied
        | Failure::ClipboardLate
        | Failure::TooLate
        | Failure::NoWindow
        | Failure::Disabled
        | Failure::NoFocus => trf!("无法执行「{name}」：系统拒绝了这个操作。", "Could not run “{name}”: Windows refused."),
    }
}

/// A tool's own failures (03's REQ-307, REQ-334, REQ-336, REQ-337); `None` for the ones it shares with every named
/// action. The colour's copy fails as copy path's does, said for the colour.
fn tool_failed_text(n: Named, failure: Failure) -> Option<String> {
    let name = n.row().display;
    Some(match (n, failure) {
        (Named::Screenshot, Failure::NotInstalled) => tr!("无法截图：系统截图工具不可用。", "Could not take a screenshot: Windows' screenshot tool is not available.").to_string(),
        (Named::Screenshot, Failure::Disabled) => tr!("无法截图：系统截图工具已被策略禁用。", "Could not take a screenshot: Windows' screenshot tool is disabled by policy.").to_string(),
        (Named::WindowInfo, Failure::NoWindow) => tr!("无法显示窗口信息：呼出输入窗之前没有窗口在前台，或那个窗口已关闭。", "Could not show window info: no window was in front before the launcher was summoned, or that window was closed.").to_string(),
        (Named::ColorPicker, Failure::Unsupported) => tr!("无法取色：无法确定屏幕的实际像素位置。", "Could not pick a color: the actual pixel positions of the screen can't be determined.").to_string(),
        (Named::ColorPicker, Failure::ClipboardBusy) => tr!("剪贴板被其他程序占用，没有复制颜色值。", "Another program is using the clipboard, so the color was not copied.").to_string(),
        (Named::ColorPicker, Failure::ClipboardEmptied) => tr!("复制颜色值没有完成，剪贴板已被清空。", "The color was not copied, and the clipboard was emptied.").to_string(),
        (Named::ColorPicker, Failure::ClipboardLate) => tr!("复制颜色值没有及时完成，剪贴板可能稍后改变。", "The color was not copied in time. The clipboard may still change later.").to_string(),
        (Named::ColorPicker, Failure::TooLate) => tr!("没有复制颜色值：已超时或已重新呼出。", "The color was not copied: it took too long, or the launcher was summoned again.").to_string(),
        (Named::NoSummonAdd, Failure::NoWindow) => tr!("无法加入不呼出名单：呼出输入窗之前没有其他程序的窗口在前台，或那个窗口已关闭。", "Could not add to the do-not-summon list: no other program's window was in front before the launcher was summoned, or that window was closed.").to_string(),
        // `Missing` reads as `Refused`, as for every named action (`every_named_failure_has_a_notice`).
        (Named::NoSummonAdd, Failure::Refused | Failure::Missing) => tr!("无法加入不呼出名单：读不到这个窗口属于哪个程序。", "Could not add to the do-not-summon list: it can't be read which program this window belongs to.").to_string(),
        (Named::NoSummonAdd, Failure::Unsupported) => tr!("无法加入不呼出名单：认不出这个应用的程序。", "Could not add to the do-not-summon list: this app's program can't be identified.").to_string(),
        (Named::NoSummonAdd, Failure::Unsaved) => tr!("无法加入不呼出名单：设置没能保存。请稍后再试，或在设置的「免打扰」页加入。", "Could not add to the do-not-summon list: the setting could not be saved. Try again later, or add it on the “Do not disturb” page of Settings.").to_string(),
        (Named::WindowInfo | Named::ColorPicker | Named::Settings | Named::Notes | Named::NewNote, Failure::NoFocus) => {
            trf!("无法打开「{name}」：它的窗口没能取得键盘焦点。请再试一次。", "Could not open “{name}”: its window could not get the keyboard focus. Try again.")
        }
        _ => return None,
    })
}

/// A user's text in a notice: its first 60 characters, and an ellipsis when it is longer.
fn clipped(text: &str) -> String {
    const MAX: usize = 60;
    match text.char_indices().nth(MAX) {
        Some((at, _)) => format!("{}…", &text[..at]),
        None => text.to_owned(),
    }
}

/// What an action row shows under its name, and its glyph from Segoe MDL2 Assets (the operator's decision 7.1):
/// the address, the path as typed, or the searched text.
fn action_face(action: &Action) -> (String, char) {
    let c = match action {
        Action::Content(c) => c,
        Action::Named(n) => return (n.row().english().to_owned(), named_glyph(*n)),
    };
    match c {
        ContentAction::OpenUrl(u) => (u.address().to_owned(), content_glyph(ContentKind::OpenUrl)),
        ContentAction::GoToPath(p) => (p.text().to_owned(), content_glyph(ContentKind::GoToPath)),
        ContentAction::WebSearch(s) => (s.query().to_owned(), content_glyph(ContentKind::WebSearch)),
        // One more than are shown, so that it is seen to go on.
        ContentAction::SaveAsNote(s) => (s.text().trim_start().chars().take(TARGET_CHARS + 1).collect(), content_glyph(ContentKind::SaveAsNote)),
        ContentAction::CopyPath(p) => (file_target(p.text()), content_glyph(ContentKind::CopyPath)),
        ContentAction::OpenInTerminal(t) => {
            let at = t.at().map(|a| match a {
                StartAt::Folder(p) | StartAt::Item(p) => p.as_str(),
            });
            (file_target(at), content_glyph(ContentKind::OpenInTerminal))
        }
    }
}

/// How many characters of an attached target the second line shows.
const TARGET_CHARS: usize = 200;

/// The target as its line shows it: an attached one on one line and cut at [`TARGET_CHARS`]; a typed one as typed.
fn shown_target(target: String, one_line: bool) -> String {
    if !one_line {
        return target;
    }
    let line = chip::one_line(&target);
    match line.char_indices().nth(TARGET_CHARS) {
        Some((cut, _)) => format!("{}…", &line[..cut]),
        None => line,
    }
}

/// A content action's glyph from Segoe MDL2 Assets.
pub(crate) fn content_glyph(kind: ContentKind) -> char {
    match kind {
        ContentKind::OpenUrl => '\u{E774}',
        ContentKind::GoToPath => '\u{E838}',
        ContentKind::WebSearch => '\u{E721}',
        ContentKind::CopyPath => '\u{E8C8}',
        ContentKind::OpenInTerminal => '\u{E756}',
        ContentKind::SaveAsNote => '\u{E74E}',
    }
}

/// A named action's glyph from Segoe MDL2 Assets.
pub(crate) fn named_glyph(n: Named) -> char {
    match n {
        Named::Lock => '\u{E72E}',
        Named::Sleep => '\u{E708}',
        Named::SignOut => '\u{E748}',
        Named::Restart => '\u{E777}',
        Named::ShutDown => '\u{E7E8}',
        Named::ClearUsageHistory => '\u{E74D}',
        Named::WindowInfo => '\u{E946}',
        Named::ClipboardHistory => '\u{E77F}',
        Named::Screenshot => '\u{E722}',
        Named::ColorPicker => '\u{E790}',
        Named::NoSummonAdd => '\u{E8F8}',
        Named::Notes => '\u{E70B}',
        Named::NewNote => '\u{E710}',
        Named::Quit => '\u{E8BB}',
        Named::Settings => '\u{E713}',
    }
}

fn item_look(item: &MenuItem) -> (u8, char, String) {
    let (group, glyph, label) = match item {
        MenuItem::OpenLocation => (0, '\u{E838}', tr!("打开所在位置", "Open file location")),
        MenuItem::RunAsAdmin => (0, '\u{E7EF}', tr!("以管理员身份运行", "Run as administrator")),
        MenuItem::Pin => (1, '\u{E718}', tr!("固定", "Pin")),
        MenuItem::Unpin => (1, '\u{E77A}', tr!("取消固定", "Unpin")),
        MenuItem::AddAlias => (1, '\u{E8EC}', tr!("添加别名…", "Add alias…")),
        MenuItem::RemoveAlias(a) => return (1, '\u{E711}', trf!("移除别名「{a}」", "Remove alias “{a}”")),
        MenuItem::RemoveFromRecents => (2, '\u{E738}', tr!("从最近区移除", "Remove from Recent")),
        MenuItem::RemoveUserItem => (2, '\u{E74D}', tr!("移除条目", "Remove item")),
    };
    (group, glyph, label.into())
}

fn window_look(item: &WindowItem) -> (u8, char, String) {
    let (group, glyph, label) = match item {
        WindowItem::AddFile => (0, '\u{E8E5}', tr!("添加文件…", "Add files…")),
        WindowItem::AddFolder => (0, '\u{E8F4}', tr!("添加文件夹…", "Add folder…")),
        WindowItem::ClearHistory => (1, '\u{E74D}', tr!("清空使用历史", "Clear usage history")),
    };
    (group, glyph, label.into())
}

fn pointer() -> POINT {
    let mut pt = POINT::default();
    // SAFETY: plain query.
    unsafe {
        let _ = GetCursorPos(&mut pt);
    }
    pt
}

/// Where the item menu opens, as [`App::menu_at`] says.
fn menu_point() -> MenuPlace {
    let h = handles();
    let (menu_at, slot, left, placement) = with(|a| {
        let v = a.session.view();
        let line = v.selected.and_then(|n| v.line_of_pick(n));
        // Under the icon itself on a line of pinned ones.
        let left = match line.map(|l| v.lines[l]) {
            Some(Line::Recents { from, .. }) if v.selected.is_some_and(|s| s > v.pins.len() + from) => {
                a.session.placement().map_or(60, |p| p.width.max(0) as u32 * 96 / p.dpi.0.max(1) / 2)
            }
            Some(Line::Pins { from, .. }) => {
                let (width, across) = (a.session.placement().map_or(0.0, |p| p.width as f32 * 96.0 / p.dpi.0 as f32), pins_on_first_line(v));
                pins_left(width, across) as u32 + (v.selected.unwrap_or(from) - from) as u32 * PIN_CELL_DIP
            }
            _ => 60,
        };
        // The plug-in rows come before the session's lines.
        let (slot, left) = match plugin_selected(a) {
            Some(row) => (Some(row), 60),
            None => (line.map(|l| l.saturating_sub(v.top) + plugin_lines(a)), left),
        };
        (a.menu_at, slot, left, a.session.placement().copied())
    })
    .unwrap_or((MenuAt::Pointer, None, 60, None));
    match (menu_at, slot, placement) {
        (MenuAt::Footer, ..) => footer_place(true),
        (MenuAt::Row, Some(s), Some(p)) => {
            let (_, bottom) = slot_rect(&p, s);
            let mut pt = POINT { x: px(p.dpi.0, left), y: bottom };
            // SAFETY: converting a point of our own window, the input window: the rows are drawn in it.
            unsafe {
                let _ = ClientToScreen(h.input, &mut pt);
            }
            pt.into()
        }
        _ => pointer().into(),
    }
}

/// The launcher's text into the input box. The box tells no change for a text the program puts there, so the
/// plug-in rows' selection follows it here (08-plugins: Esc clearing `mock` leaves no row selected).
fn set_text(text: &str) {
    with(|a| a.plugins.text_changed(text));
    gui::set_text(text);
}

/// The plug-ins that can be pinned, as they are now.
fn put_pins(a: &mut App) {
    if a.session.replace_plugins(a.plugins.pins()) {
        a.store.save_user_data(a.session.user());
    }
}

/// How this build reads its plug-ins: the ones installed in the data folder (`plugins/`, less `disabled.txt`'s), at
/// the start and again after [`plugins_changed`], and in the test builds the mock after them.
fn plugin_scan(data_dir: &std::path::Path) -> plugins::Scan {
    let data_dir = data_dir.to_path_buf();
    // The list of the plug-ins switched off and their settings as last read, kept from one read to the next.
    let last = plugins::LastRead::default();
    Arc::new(move || {
        let installed = plugins::Installed::scan_with(&data_dir, ft_plugin_host::Limits::default(), &last);
        #[cfg(feature = "desktop-tests")]
        {
            Box::new(plugins::Chain::new(vec![Box::new(installed), Box::new(plugins::mock::MockRuntime::new())])) as Box<dyn plugins::Runtime>
        }
        #[cfg(not(feature = "desktop-tests"))]
        {
            Box::new(installed) as Box<dyn plugins::Runtime>
        }
    })
}

/// The launcher window, for [`plugins_changed`] from any thread; 0 until the app has started.
static PLUGINS_WINDOW: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);
/// Set by [`plugins_changed`], taken by the window's next [`gui::WM_UI`].
static PLUGINS_CHANGED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// 08-plugins: the plug-ins in the data folder changed: one was installed, removed, switched off or on (the store
/// calls this after it changed `plugins/` or `plugins/disabled.txt`). Any thread may call it. The window's thread
/// starts reading them again in its next [`gui::WM_UI`], off its own thread ([`plugins::Plugins::rescan`]); the rows
/// for the typed text follow without a restart, and a plug-in removed or switched off whose panel is open has its
/// panel closed and is stopped. Several calls before the window takes them read the folder once.
pub fn plugins_changed() {
    PLUGINS_CHANGED.store(true, std::sync::atomic::Ordering::SeqCst);
    let hwnd = PLUGINS_WINDOW.load(std::sync::atomic::Ordering::SeqCst);
    if hwnd != 0 {
        let _ = post_to(hwnd, gui::WM_UI);
    }
}

/// Whether [`plugins_changed`] was called since the last time this was asked.
fn take_plugins_changed() -> bool {
    PLUGINS_CHANGED.swap(false, std::sync::atomic::Ordering::SeqCst)
}

/// The plug-ins' thread tells the launcher window that a result waits; the window's [`gui::WM_UI`] takes it.
fn plugin_wake(hwnd: isize) -> Arc<dyn Fn() + Send + Sync> {
    PLUGINS_WINDOW.store(hwnd, std::sync::atomic::Ordering::SeqCst);
    Arc::new(move || {
        let _ = post_to(hwnd, gui::WM_UI);
    })
}

/// The plug-in rows over the session's lines for the typed text: at most [`plugins::MAX_ROWS`], a line always left
/// for the session's own (the session keeps its selection inside the rest, [`Session::set_reserved_lines`]); none
/// in a confirm step or while a panel is open.
fn plugin_lines(a: &App) -> usize {
    if a.session.confirm().is_some() || a.plugins.is_open() {
        return 0;
    }
    let max = a.session.placement().map_or(1, |p| p.max_lines as usize);
    plugins::rows_shown(a.plugins.matches(a.session.text()).len(), max)
}

/// The selected plug-in row, if it is one of the rows shown.
fn plugin_selected(a: &App) -> Option<usize> {
    a.plugins.selected(a.session.view().first_is_settled).filter(|s| *s < plugin_lines(a))
}

impl App {
    /// The plug-in Ctrl+Enter gives the typed text now; none for a blank box, in a confirm step or while a panel is open.
    fn ask_offered(&self) -> Option<&ft_plugin_core::manifest::Plugin> {
        if self.session.confirm().is_some() || self.session.text().trim().is_empty() {
            return None;
        }
        self.plugins.asked()
    }
}

/// Result lines shown now: the plug-in rows, then the session's from its first visible one, as many as the
/// session's own lines (the placement's, less the rows); none while a plug-in's panel takes the area.
fn shown_lines(a: &App) -> usize {
    if a.session.confirm().is_some() {
        return CONFIRM_LINES;
    }
    if a.plugins.is_open() {
        return 0;
    }
    let v = a.session.view();
    let rows = plugin_lines(a);
    let max = a.session.placement().map_or(1, |p| p.max_lines as usize);
    let own = a.session.session_lines().min(max.saturating_sub(rows));
    rows + v.lines.len().saturating_sub(v.top).min(own)
}

/// A plug-in's panel is what the window draws: one is open and no confirm step shows over it.
fn panel_shows(a: &App) -> bool {
    a.plugins.is_open() && a.session.confirm().is_none()
}

/// What the box is given as a confirm step comes over an open panel or goes from it: empty while the step shows, as D8
/// has it, then the plug-in's input back, which `kept` holds meanwhile. `None` when the box keeps what it has. A panel
/// that closed under the step has no input to come back.
fn cover_panel(kept: &mut Option<String>, open: bool, step: bool, boxed: impl FnOnce() -> String) -> Option<String> {
    if !open {
        *kept = None;
        return None;
    }
    match (step, kept.is_some()) {
        (true, false) => {
            *kept = Some(boxed());
            Some(String::new())
        }
        (false, true) => kept.take(),
        _ => None,
    }
}

/// 08-plugins: a confirm step that opened while a panel is open (a command hotkey's, which shows over whatever the
/// window holds) takes the window and its keys; the panel and its plug-in go on under it, and are what the window
/// shows again when the step goes.
fn cover_with_step() {
    let text = with(|a| {
        let (open, step) = (a.plugins.is_open(), a.session.confirm().is_some());
        cover_panel(&mut a.covered_input, open, step, gui::box_text)
    });
    if let Some(text) = text.flatten() {
        gui::set_text(&text);
    }
}

/// The text the input box takes for a session's effect, if any: a `SetText`'s and a showing's, unless a plug-in's panel
/// is open: the box then holds the plug-in's input, which the session knows nothing of (its text is the query the panel
/// opened with).
fn box_text_for(effect: &Effect, panel_open: bool) -> Option<&str> {
    match effect {
        Effect::SetText(text) | Effect::Show { text, .. } if !panel_open => Some(text),
        _ => None,
    }
}

/// Of the lines shown, the session's own: those after the plug-in rows.
fn session_lines_shown(a: &App) -> usize {
    shown_lines(a).saturating_sub(plugin_lines(a))
}

/// The window's height for this placement: the lines', or the open panel's wanted height under the input row,
/// within the placement's limit and never under one line. A large panel has all of its placement's height whatever is on it.
fn height_for(a: &App, p: &ft_launcher_core::placement::Placement) -> i32 {
    let least = window_height(p, 1);
    if panel_shows(a) && a.plugins.is_large() {
        return p.max_height.max(least);
    }
    match a.plugins.panel_height(large_room(a, p)).filter(|_| panel_shows(a)) {
        Some(h) => {
            let dip = INPUT_HEIGHT_DIP + h.ceil().max(0.0) as u32 + FOOTER_HEIGHT_DIP;
            p.dpi.px(dip).min(p.max_height).max(least)
        }
        None => window_height(p, shown_lines(a)),
    }
}

/// The launcher's own place for its placement `p`: there, or with a plug-in's `strip` over it, the two together in the middle.
fn launcher_at(a: &App, p: ft_launcher_core::placement::Placement, height: Option<u32>) -> ft_launcher_core::placement::Placement {
    a.monitors.infos.get(p.monitor).zip(height).map_or(p, |(m, h)| centred_under(&p, strip::room(p.dpi, h), m))
}

/// Where the window goes for the launcher's placement `p`: its own place, larger around it while it shows a large panel, or lower at the
/// top of a monitor while a plug-in's strip stands over it.
fn shown_at(a: &App, p: ft_launcher_core::placement::Placement, now: Option<u32>) -> ft_launcher_core::placement::Placement {
    let Some(m) = a.monitors.infos.get(p.monitor) else { return p };
    if panel_shows(a) && a.plugins.is_large() {
        enlarged(&launcher_at(a, p, a.strip_at_summon), LARGE_PANEL_SURFACE, m)
    } else {
        below_strip(p, m, a.strip_at_summon, now)
    }
}

fn below_strip(
    p: ft_launcher_core::placement::Placement,
    m: &ft_launcher_core::placement::MonitorInfo,
    at_summon: Option<u32>,
    now: Option<u32>,
) -> ft_launcher_core::placement::Placement {
    // A centred input row stays put until the next summon, even across a resize.
    let height = if p.centred { at_summon } else { now };
    height.map_or(p, |h| under_strip(&p, strip::room(p.dpi, h), at_summon.is_some(), now.is_some(), m))
}

fn strip_height(a: &App) -> Option<u32> {
    strip::wanted(a).map(|s| s.strip.height())
}

/// How high a large panel may be under the input row of the window placed as `p`, in logical units. `None` for any other panel.
fn large_room(a: &App, p: &ft_launcher_core::placement::Placement) -> Option<f32> {
    a.plugins.is_large().then(|| p.max_height as f32 * 96.0 / p.dpi.0 as f32 - (INPUT_HEIGHT_DIP + FOOTER_HEIGHT_DIP) as f32)
}

/// Where the launcher's left edge is when the window was let go on `monitor` with its own at `left`: there, unless it shows a
/// large panel.
fn dragged_left(a: &App, monitor: usize, left: i32) -> i32 {
    let large = panel_shows(a) && a.plugins.is_large();
    let (Some(p), Some(m), true) = (a.session.placement(), a.monitors.infos.get(monitor), large) else { return left };
    launcher_left(left, p.x, p.surface, LARGE_PANEL_SURFACE, m)
}

/// And its top: where the launcher's is when it was let go as low as a strip had put it.
fn dragged_top(a: &App, monitor: usize, top: i32) -> i32 {
    let p = a.session.placement().filter(|p| p.monitor == monitor && !a.plugins.is_large());
    p.zip(a.monitors.infos.get(monitor)).map_or(top, |(p, m)| released_top(*p, m, a.strip_at_summon, a.strip_at_place, top))
}

fn released_top(
    p: ft_launcher_core::placement::Placement,
    m: &ft_launcher_core::placement::MonitorInfo,
    at_summon: Option<u32>,
    at_place: Option<u32>,
    top: i32,
) -> i32 {
    if below_strip(p, m, at_summon, at_place).y == top {
        at_summon.map_or(p.y, |h| centred_under(&p, strip::room(p.dpi, h), m).y)
    } else {
        top
    }
}

fn place(p: ft_launcher_core::placement::Placement) {
    let p = with(|a| {
        a.strip_at_place = strip_height(a);
        shown_at(a, p, a.strip_at_place)
    })
    .unwrap_or(p);
    let h = with(|a| height_for(a, &p)).unwrap_or_else(|| window_height(&p, 1));
    gui::place_at(p.x, p.y, p.width, h);
}

fn resize(p: ft_launcher_core::placement::Placement) {
    // What was there before a panel is still shown.
    if with(|a| glide::holds(a)).unwrap_or(false) {
        return;
    }
    let (at, height) = with(|a| {
        let height = strip_height(a);
        (shown_at(a, p, height), height)
    })
    .unwrap_or((p, None));
    let h = with(|a| height_for(a, &at)).unwrap_or_else(|| window_height(&at, 1));
    let is = glide::rests();
    let to = if is.right - is.left == at.width {
        RECT { bottom: is.top + h, ..is }
    } else {
        // A large panel came or went.
        with(|a| a.strip_at_place = height);
        RECT { left: at.x, top: at.y, right: at.x + at.width, bottom: at.y + h }
    };
    glide::go(to);
}

/// The open panel changed: the window takes its height and draws it.
fn plugin_resize() {
    with(|a| glide::changed(a));
    if let Some(p) = with(|a| a.session.placement().copied().filter(|_| a.surface.shown() != Some(Mode::History))).flatten() {
        resize(p);
    }
    gui::refresh();
}

/// The font of our dialogs for this DPI (the input box's size), made again only when the DPI changes.
fn set_edit_font(dpi: u32) {
    let made = with(|a| {
        if a.font_dpi == dpi && !a.font.is_invalid() {
            return None;
        }
        // SAFETY: a font owned by the app; the old one is deleted after the control lets go of it.
        let font = unsafe {
            CreateFontW(
                -px(dpi, EDIT_FONT_DIP),
                0,
                0,
                0,
                400,
                0,
                0,
                0,
                DEFAULT_CHARSET,
                OUT_DEFAULT_PRECIS,
                CLIP_DEFAULT_PRECIS,
                CLEARTYPE_QUALITY,
                0,
                FONT,
            )
        };
        let old = std::mem::replace(&mut a.font, font);
        a.font_dpi = dpi;
        Some(old)
    })
    .flatten();
    if let Some(old) = made.filter(|old| !old.is_invalid()) {
        // SAFETY: deleting a font of ours that nothing uses any more.
        unsafe {
            let _ = DeleteObject(old.into());
        }
    }
}

/// Asks the icon thread for the icons of the rows on screen that are not known yet.
fn ask_icons() {
    let h = handles();
    // SAFETY: plain query.
    let dpi = unsafe { GetDpiForWindow(h.input) }.max(96);
    let size = px(dpi, ICON_DIP) as u32;
    with(|a| {
        let v = a.session.view();
        let n = session_lines_shown(a);
        for line in v.lines.iter().skip(v.top).take(n).flat_map(|l| v.parts(l)) {
            if let Line::Row(r) = line {
                let e = &v.rows[*r].entry;
                let k = (e.key.clone(), size);
                if !a.icons.contains_key(&k) && a.icons_asked.insert(k.clone()) {
                    let _ = a.icon_tx.send(IconRequest { key: k.0, source: icons::source_of(e), px: size });
                }
            }
        }
    });
}

/// The confirm step's lines (03's REQ-311): what will happen, then Cancel, then the action.
use ft_launcher_core::session::confirm::{CANCEL_LINE, LINES as CONFIRM_LINES, PROCEED_LINE};

/// What the confirm step says will happen.
fn confirm_prompt(n: Named) -> &'static str {
    match n {
        Named::SignOut => tr!("注销：关闭所有程序并注销当前用户。确定吗？", "Sign Out: closes all programs and signs out the current user. Continue?"),
        Named::Restart => tr!("重启：关闭所有程序并重新启动电脑。确定吗？", "Restart: closes all programs and restarts the computer. Continue?"),
        Named::ShutDown => tr!("关机：关闭所有程序并关闭电脑。确定吗？", "Shutdown: closes all programs and turns off the computer. Continue?"),
        Named::ClearUsageHistory => tr!("清空使用历史：清除最近使用和学到的排序，固定的条目保留。确定吗？", "Clear History: clears Recent and the order learned from your use. Pinned items are kept. Continue?"),
        Named::Lock
        | Named::Sleep
        | Named::WindowInfo
        | Named::ClipboardHistory
        | Named::Screenshot
        | Named::ColorPicker
        | Named::NoSummonAdd
        | Named::Notes
        | Named::NewNote
        | Named::Quit
        | Named::Settings => tr!("确定吗？", "Continue?"),
    }
}

fn confirm_scene(c: Confirm) -> Vec<SceneLine> {
    let line = |text: &str, glyph: char, selected: bool| SceneLine::Action { selected, name: Marked::plain(text), second: None, glyph, pinned: false };
    vec![
        SceneLine::Status(confirm_prompt(c.action).to_string()),
        line(tr!("取消", "Cancel"), '\u{E711}', c.choice == Choice::Cancel),
        line(c.action.row().display.s(), named_glyph(c.action), c.choice == Choice::Proceed),
    ]
}

/// An action line as the session shows it: a renamed built-in shows its new name, marked where the match falls in it.
fn displayed_action(session: &Session, row: &ActionRow) -> (Marked, Marked, char) {
    let name = match row.action {
        Action::Named(n) => session.named_display(n).to_owned(),
        _ => row.action.display().into_owned(),
    };
    labelled_action_text(row, name)
}

#[cfg(test)]
fn action_text(row: &ActionRow) -> (Marked, Marked, char) {
    labelled_action_text(row, row.action.display().into_owned())
}

/// Preserve the branded label when the winning lookup name is part of it.
/// Otherwise show the alternate name itself so highlights always have a home.
fn labelled_action_text(row: &ActionRow, name: String) -> (Marked, Marked, char) {
    let (target, glyph) = action_face(&row.action);
    let marked = |text: String, byte: usize| {
        let shift = text[..byte].chars().count() as u32;
        let marks = row.highlights.iter().map(|i| i + shift).collect();
        Marked { text, marks }
    };
    let Some(m) = row.matched.as_deref() else {
        return (marked(name, 0), Marked::plain(target), glyph);
    };
    if matches!(row.action, Action::Named(_)) {
        if let Some(pos) = name.find(m) {
            return (marked(name, pos), Marked::plain(target), glyph);
        }
        if let Some(pos) = target.to_ascii_lowercase().find(&m.to_ascii_lowercase()) {
            return (Marked::plain(name), marked(target, pos), glyph);
        }
    }
    (Marked::plain(name), marked(m.to_owned(), 0), glyph)
}

/// How many pinned icons the longest line of them holds, which is the first.
fn pins_on_first_line(v: &ft_launcher_core::session::View) -> usize {
    if let Some(Line::Pins { len, .. }) = v.lines.first() { *len } else { 1 }
}

/// The open plug-in's end of the bar at the bottom. Where its own window has Esc for itself nothing says that Esc closes it.
fn plugin_footer(a: &App) -> Footer {
    let plugin = a.plugins.open_plugin().map(|p| (p.name.clone(), a.plugins.icon(&p.id)));
    Footer { plugin, back: esc_closes(a.plugins.panel_scene().as_ref()), ..Footer::default() }
}

/// Esc closes the open plug-in, and is not its own window's.
fn esc_closes(panel: Option<&ft_ui::plugin_panel::PanelScene>) -> bool {
    !panel.is_some_and(|s| matches!(s.tree.root.kind, ft_plugin_core::ui::Kind::Window { back, keys, .. } if back || keys))
}

/// What Enter does with the selected line, and whether it has a menu.
fn launcher_footer(a: &App) -> Footer {
    let v = a.session.view();
    let (enter, more) = match v.selected.and_then(|n| v.pick(n)) {
        _ if plugin_selected(a).is_some() => (tr!("打开", "Open"), true),
        None => return Footer::default(),
        Some(Pick::Entry(_) | Pick::Extension(_) | Pick::Note(_)) => (tr!("打开", "Open"), true),
        Some(Pick::Action(row)) => match &row.action {
            Action::Named(_) => (tr!("执行", "Run"), true),
            // It has no menu (03).
            Action::Content(c) => (content_verb(c.kind()), false),
        },
    };
    Footer { enter: Some(enter.into()), more, ..Footer::default() }
}

fn content_verb(kind: ContentKind) -> &'static str {
    match kind {
        ContentKind::OpenUrl | ContentKind::GoToPath | ContentKind::OpenInTerminal => tr!("打开", "Open"),
        ContentKind::WebSearch => tr!("搜索", "Search"),
        ContentKind::CopyPath => tr!("复制", "Copy"),
        ContentKind::SaveAsNote => tr!("保存", "Save"),
    }
}

/// What the input window draws now, for a client area `height_px` high at `dpi`: the chip, the lines, and what the
/// frame is to report once it is on the screen (a confirm step not yet shown, front rows not yet marked on the lines
/// wholly inside the window).
fn input_scene(a: &App, height_px: i32, dpi: u32) -> Scene {
    // A plug-in's panel takes the whole result area; the chip names the plug-in. Until its first tree arrives the
    // area is empty. A confirm step comes first: the panel is under it and comes back after it (`cover_with_step`).
    if panel_shows(a) {
        let chip = a.plugins.open_plugin().map(|p| p.name.clone());
        if let Some(held) = glide::holds(a).then(|| glide::held_scene(chip.clone(), plugin_footer(a))).flatten() {
            return held;
        }
        let shown = Shown { step: None, front: None, showing: None };
        let room = a.session.placement().and_then(|p| large_room(a, &shown_at(a, *p, strip_height(a))));
        let footer = plugin_footer(a);
        return match a.plugins.panel_scene() {
            Some(panel) => Scene { chip, chip_close: true, shown, footer, takes_lines: a.plugins.takes_lines(), panel: Some(ft_ui::plugin_panel::PanelScene { room, ..panel }), ..Scene::default() },
            None => Scene { lines: vec![SceneLine::Status(tr!("插件正在打开……", "Opening plug-in…").into())], chip, chip_close: true, shown, footer, takes_lines: a.plugins.takes_lines(), ..Scene::default() },
        };
    }
    let chip = chip_label(a);
    let plugin_rows = plugin_lines(a);
    let shown = Shown {
        step: a.session.confirm_unshown(),
        front: a.session.front_unshown(lines_inside(height_px, dpi, shown_lines(a)).saturating_sub(plugin_rows)),
        showing: None,
    };
    if let Some(c) = a.session.confirm() {
        // Over a panel the chip would name what the session has attached under it, which is not the panel's.
        let covered = a.plugins.is_open();
        return Scene { lines: confirm_scene(c), chip: chip.filter(|_| !covered), shown, covered, ..Scene::default() };
    }
    let one_line = a.session.attachment().is_some();
    let v = a.session.view();
    let icon_px = px(dpi, ICON_DIP) as u32;
    let n = session_lines_shown(a);
    let mut lines = Vec::with_capacity(n + plugin_rows);
    // The plug-in rows first (08-plugins); while one of them is selected, no line of the session's is.
    let plugin_selected = plugin_selected(a);
    lines.extend(a.plugins.lines(a.session.text(), plugin_rows, plugin_selected, &a.session.user().pinned));
    let plugin_selected = plugin_selected.is_some();
    let pinned = |section: Section, key: &EntryKey| section == Section::Results && a.session.user().pinned.contains(key);
    let entry_icon = |e: &ft_launcher_core::catalog::Entry| a.icons.get(&(e.key.clone(), icon_px)).cloned().flatten();
    // The pick each visible row or action line is: picks above the first visible line come first.
    let mut pick = v.picks().take_while(|(l, _)| *l < v.top).count();
    for (at, line) in v.lines.iter().enumerate().skip(v.top).take(n) {
        let one_pick = matches!(line, Line::Row(_) | Line::Action(_) | Line::Extension(_) | Line::Note(_));
        let selected = one_pick && v.selected == Some(pick) && !plugin_selected;
        if one_pick {
            pick += 1;
        }
        lines.push(match line {
            Line::Pins { .. } | Line::Recents { .. } => {
                let len = v.parts(line).len();
                let icons: Vec<Pin> = v
                    .picks()
                    .enumerate()
                    .skip(pick)
                    .take(len)
                    .filter_map(|(k, (_, pick))| {
                        let key = pick.pin_key()?;
                        let (name, face, gone) = match pick {
                            Pick::Entry(row) => {
                                let e = &row.entry;
                                (e.shown_name(), Face::Icon(entry_icon(e)), e.broken)
                            }
                            Pick::Extension(row) => {
                                let e = &row.extension;
                                let face = a.plugins.pin_face(&e.key).unwrap_or(Face::Glyph(e.glyph));
                                (e.display.to_string(), face, false)
                            }
                            Pick::Action(row) => {
                                let (name, _, glyph) = displayed_action(&a.session, row);
                                (name.text, Face::Glyph(glyph), false)
                            }
                            // It has no key to be pinned by.
                            Pick::Note(_) => return None,
                        };
                        Some(Pin { key: key.as_str().into(), selected: v.selected == Some(k) && !plugin_selected, name, detail: v.pinned_detail(k).map(str::to_string), face, gone })
                    })
                    .collect();
                pick += len;
                match line {
                    Line::Pins { from, .. } => {
                        let last = !matches!(v.lines.get(at + 1), Some(Line::Pins { .. }));
                        SceneLine::Pins { from: *from, across: pins_on_first_line(v), icons, first: *from == 0, last }
                    }
                    _ => {
                        // The first line of them is whole, or the only one.
                        let columns = v.lines.iter().find_map(|l| if let Line::Recents { len, .. } = l { Some(*len) } else { None });
                        SceneLine::Cells { columns: columns.unwrap_or(1).max(len), cells: icons }
                    }
                }
            }
            Line::PinName => SceneLine::PinName,
            Line::Header(Section::Recent) => SceneLine::Header(tr!("最近", "Recent").into()),
            Line::Header(
                Section::Pinned | Section::Results | Section::Recognized | Section::Notes | Section::WebSearch | Section::SaveNote | Section::Front,
            ) => SceneLine::Header(String::new()),
            Line::Status(s) => SceneLine::Status(status_text(*s)),
            Line::Extension(j) => {
                let row = &v.extensions[*j];
                let mut name = Marked::plain(&*row.extension.display);
                let second = if let Some(alias) = &row.matched {
                    Marked { text: alias.to_string(), marks: row.highlights.clone() }
                } else {
                    name.marks.clone_from(&row.highlights);
                    Marked::plain(tr!("截图与贴图", "Screenshots and pins"))
                };
                SceneLine::Action { selected, name, second: Some(second), glyph: row.extension.glyph, pinned: pinned(row.section, &row.extension.key) }
            }
            Line::Action(j) => {
                let row = &v.actions[*j];
                let (name, mut second, glyph) = displayed_action(&a.session, row);
                let one_line = one_line || matches!(row.action, Action::Content(ContentAction::SaveAsNote(_)));
                // A target from what was attached, or a folder, may hold line breaks and run long: one line, cut short.
                if row.matched.is_none() {
                    let file = matches!(row.action, Action::Content(ContentAction::CopyPath(_) | ContentAction::OpenInTerminal(_)));
                    second.text = shown_target(second.text, one_line || file);
                }
                let pinned = matches!(row.action, Action::Named(n) if pinned(row.section, &EntryKey::for_named(n)));
                SceneLine::Action { selected, name, second: Some(second), glyph, pinned }
            }
            Line::Note(j) => {
                let row = &v.notes[*j];
                let second = match row.text.is_empty() {
                    true => Marked::plain(tr!("笔记", "Notes")),
                    false => Marked { text: row.text.clone(), marks: row.text_marks.clone() },
                };
                let name = Marked { text: row.name.clone(), marks: row.name_marks.clone() };
                SceneLine::Action { selected, name, second: Some(second), glyph: named_glyph(Named::Notes), pinned: false }
            }
            Line::Row(r) => {
                let row = &v.rows[*r];
                let e = &row.entry;
                let detail = e.detail.clone();
                let (name, second) = match row.alias.as_ref().or(row.matched.as_ref()) {
                    Some(term) => {
                        let prefix = if row.alias.is_some() { tr!("别名：", "Alias: ") } else { "" };
                        let mut text = format!("{prefix}{term}");
                        let shift = prefix.chars().count() as u32;
                        if let Some(d) = &detail {
                            text.push_str("  ·  ");
                            text.push_str(d);
                        }
                        let marks = row.highlights.iter().map(|m| m + shift).collect();
                        (Marked { text: e.name.display.to_string(), marks: Vec::new() }, Some(Marked { text, marks }))
                    }
                    None => (
                        Marked { text: e.name.display.to_string(), marks: row.highlights.clone() },
                        detail.map(|d| Marked { text: d, marks: Vec::new() }),
                    ),
                };
                SceneLine::Row {
                    selected,
                    name,
                    second,
                    flag: e.broken.then(|| ft_launcher_core::catalog::BROKEN.to_string()),
                    icon: entry_icon(e),
                    pinned: pinned(row.section, &e.key),
                }
            }
        });
    }
    let extent = Extent { top: v.top, shown: n, total: v.lines.len() };
    let hint = a.ask_offered().map(|p| ("Ctrl+Enter", p.name.clone()));
    // Typing or something attached needs the room.
    let room = a.session.text().is_empty() && chip.is_none();
    let gauges = if room { a.plugins.gauges() } else { Vec::new() };
    let stickers = if room { shot::launcher::stickers() } else { None };
    Scene { lines, extent, chip, shown, hint, gauges, stickers, pins_stamp: a.session.pins_stamp(), pin_look: a.session.pin_look(), footer: launcher_footer(a), ..Scene::default() }
}

pub fn status_text(s: Status) -> String {
    let loading = |l: bool| if l { tr!("（部分条目仍在加载）", " (some items are still loading)") } else { "" };
    match s {
        Status::NoMatch { loading: l } => trf!("没有匹配的条目{}", "No matching items{}", loading(l)),
        Status::Guide { loading: l } => trf!("输入名称、拼音或首字母来搜索{}", "Type a name, pinyin or initials to search{}", loading(l)),
        Status::NoActions => tr!("没有适用于附带内容的动作；输入名称可照常搜索", "No actions for the attached content. Type a name to search as usual").to_string(),
    }
}

/// The item menu of the selected row, from the keyboard or the bar at the bottom.
fn row_menu(at: MenuAt) {
    // 08-plugins: a selected plug-in row has its own; the session's pick under it is not the one shown.
    let menu = with(|a| {
        a.menu_at = at;
        match plugin_selected(a) {
            Some(row) => a.plugins.key_of_row(row, a.session.text()).map(Event::PluginMenu),
            None => a.session.view().selected.map(Event::RowMenu),
        }
    });
    if let Some(event) = menu.flatten() {
        dispatch(event);
    }
}

#[cfg(feature = "desktop-tests")]
thread_local! {
    /// Test builds only: the repeated Alt+F4 presses swallowed since start while a confirm step showed (K-410).
    static REPEATS_SWALLOWED: Cell<u64> = const { Cell::new(0) };
    /// Test builds only: the command hotkey presses C3 dropped since start, counted after the log line.
    static PRESSES_DROPPED: Cell<u64> = const { Cell::new(0) };
}

fn refresh_monitors() {
    let now = enumerate_monitors();
    let changed = with(|a| {
        if a.monitors != now {
            a.monitors = now.clone();
            true
        } else {
            false
        }
    })
    .unwrap_or(false);
    if changed {
        let work: Vec<String> = now.infos.iter().map(|m| format!("{:?}", m.work)).collect();
        log(&format!("monitors: changed, work areas {}", work.join(", ")));
        history_dispatch(clip::Event::MonitorsChanged(now.infos.clone()));
        dispatch(Event::MonitorsChanged(now.infos));
    }
}

/// WM_HOTKEY (R14), in this order: the colour-dialog rule first, as today; then `table.pressed(wp, pressed_of(lp))`,
/// which drops an unknown, negative, released or mismatched message with `hotkeys: WM_HOTKEY <wp> <name> dropped
/// (<why>)`; then, if a field records and no nested loop of ours runs (`nested_loop_running`, S3), the combination
/// is its result (`settings::hotkey_pressed`); otherwise the slot is pressed (`summon_by`), today's path unchanged. No field can record inside a
/// nested loop, since entering one takes the focus from the field (BN_KILLFOCUS) or deactivates the settings window
/// (WA_INACTIVE), and either cancels; the guard is kept anyway.
fn on_hotkey(wp: WPARAM, lp: LPARAM) {
    let h = handles();
    let id = wp.0 as i32;
    let pressed = crate::hotkeys::pressed_of(lp);
    let named = HotkeyId::from_message(id).and_then(|i| with(|a| a.table.slot_of(i)).flatten());
    let what = match named {
        Some(HotkeySlot::History) => "the history hotkey",
        Some(HotkeySlot::Plugin(_)) => "a screenshot hotkey",
        Some(HotkeySlot::Command(_)) => "a command hotkey",
        Some(HotkeySlot::Summon) | None => "the summon hotkey",
    };
    if summon_refused_by_dialog(what) {
        return;
    }
    // PR 6: PR 5's check, then the foreground read now (SAFE-408): a blocked press shows nothing and runs nothing.
    let Some(checked) = with(|a| crate::guard::press(&a.prefs, &a.table, id, pressed)) else { return };
    let slot = match checked {
        ft_prefs_core::dnd::Press::Deliver(slot) => slot,
        ft_prefs_core::dnd::Press::Table(why) => {
            let why = match why {
                table::Dropped::NotOurs(_) => "not ours",
                table::Dropped::Released(_) => "released",
                table::Dropped::Mismatch { .. } => "mismatch",
            };
            log(&format!("hotkeys: WM_HOTKEY {id} {} dropped ({why})", hotkey_text(pressed)));
            return;
        }
        ft_prefs_core::dnd::Press::Blocked | ft_prefs_core::dnd::Press::Unsettled => {
            log(&format!("hotkeys: WM_HOTKEY {id} {} dropped ({checked:?})", hotkey_text(pressed)));
            return;
        }
    };
    let to = press_goes_to(settings::recording(), nested_loop_running(h.hwnd));
    if to == PressTo::Recorder && settings::hotkey_pressed(pressed) {
        return;
    }
    match slot {
        HotkeySlot::Plugin(key) => shot_settings::press(key),
        HotkeySlot::Command(b) => command_press(b, pressed),
        HotkeySlot::Summon | HotkeySlot::History => summon_by(slot),
    }
}

/// A command hotkey's press, checked by the table and let through by PR 6's guard in [`on_hotkey`] (REQ-418): the
/// effect of Enter on its target, the launcher shown or not. While something of ours asks for an answer or holds the
/// screen, the press starts nothing (C3). The window in front at the press is read here, before anything changes,
/// and gives the origin of what the command runs as a summon from it would (C1). A confirm step shows on the
/// pointer's monitor as it was at the press (D8).
fn command_press(b: table::Binding, pressed: Hotkey) {
    let step = with(|a| a.session.confirm().is_some()).unwrap_or(false);
    if let Some(why) = press_dropped(step, picker::overlay().is_some()) {
        log(&format!("hotkeys: command {} {} dropped ({why})", b.get(), hotkey_text(pressed)));
        #[cfg(feature = "desktop-tests")]
        PRESSES_DROPPED.with(|c| c.set(c.get() + 1));
        return;
    }
    let Some(key) = with(|a| a.table.command(b).map(|c| c.target.key().clone())).flatten() else { return };
    // The one reading of the window in front a summon makes, classified the same way (D9 included).
    let fg = foreground();
    let Press { front: fg, origin } = press_at(fg);
    refresh_monitors();
    let pointer = gui::message_pointer();
    let Some((at, known, visible)) = with(|a| (a.monitors.place_input(pointer), !a.monitors.infos.is_empty(), a.surface.shown() == Some(Mode::Launcher))) else {
        return;
    };
    if !known {
        log("hotkey: no monitor is known; the command is not run");
        return;
    }
    if !visible {
        // D9's focus return after a failed run: a hidden launcher's last origin is not this press's.
        with(|a| a.hidden_origin = origin);
    }
    log(&format!("hotkeys: command {} {} pressed, window visible {visible}, foreground {}", b.get(), hotkey_text(pressed), describe(fg)));
    // C1: what this press acts on lives exactly as long as the dispatch of its own event; a confirm step's later
    // effects, a summon and the next command never see it.
    with(|a| a.press = Some(Press { front: fg, origin }));
    dispatch(Event::CommandHotkey { key, hotkey: pressed, at });
    with(|a| a.press = None);
}

/// C3: why a command hotkey press starts nothing, if it does not: a confirm step shows (a command's or an ordinary
/// one), or the picker's overlay holds the screen. Nobody can press Enter on a second command then, so the press
/// cannot either (REQ-418).
fn press_dropped(confirm_step: bool, picker_up: bool) -> Option<&'static str> {
    if confirm_step {
        Some("a confirm step shows")
    } else if picker_up {
        Some("the picker is live")
    } else {
        None
    }
}

/// C1: the press for the window in front as [`foreground`] classifies it. Its origin is the one a summon from hidden
/// would take from the same window (`ft_common::surface`'s `origin_of`): another program's window, or the settings
/// window, which D9 counts as another window; none for a window of FinalTools or no window.
fn press_at(fg: Foreground<HWND>) -> Press {
    match fg {
        Foreground::None => Press { front: HWND::default(), origin: None },
        Foreground::Ours(w) => Press { front: w, origin: None },
        Foreground::Other(w) => Press { front: w, origin: Some(w) },
    }
}

/// What a command hotkey acts on (04's REQ-418, rule C1), taken in its press.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Press {
    /// The window in front at the press, whatever it was: a tool that needs the foreground starts only while it still
    /// is.
    front: HWND,
    /// The origin a summon from that window would have had; `None` is "no outside window", a value of its own.
    origin: Option<HWND>,
}

/// What a tool acts on, and the window that must still be in front for it to start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ToolTarget {
    origin: Option<HWND>,
    front: HWND,
}

/// C1 and C2: a command hotkey's tool takes its press's window, whether the launcher is hidden or shown; an ordinary
/// Enter in the launcher takes the surface's origin, and the launcher is in front.
fn tool_target(press: Option<Press>, surface_origin: Option<HWND>, launcher: HWND) -> ToolTarget {
    match press {
        Some(p) => ToolTarget { origin: p.origin, front: p.front },
        None => ToolTarget { origin: surface_origin, front: launcher },
    }
}

/// Where a checked WM_HOTKEY goes (N1 a).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PressTo {
    /// The field being recorded takes it as its result.
    Recorder,
    /// The slot's summon, today's path.
    Summon,
}

/// N1 (a): a press goes to the recorder only while a field records and no nested loop of ours runs (S3); in every
/// other case it summons.
fn press_goes_to(recording: bool, nested_loop: bool) -> PressTo {
    if recording && !nested_loop {
        PressTo::Recorder
    } else {
        PressTo::Summon
    }
}

/// What a click on the notice does once it has hidden it (N1 b).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NoticeClick {
    /// The notice carried no entry: nothing more.
    Nothing,
    /// The settings window opens on 快捷键.
    Open,
    /// It carried the entry, but a nested loop of ours runs or the colour dialog is open: one log line, nothing opens.
    Blocked,
}

/// N1 (b): a notice with the entry opens 快捷键 unless a nested loop of ours runs or the colour dialog is open.
fn notice_click(entry: bool, nested_loop: bool, colour_dialog: bool) -> NoticeClick {
    match (entry, nested_loop || colour_dialog) {
        (false, _) => NoticeClick::Nothing,
        (true, false) => NoticeClick::Open,
        (true, true) => NoticeClick::Blocked,
    }
}

/// A slot's hotkey pressed, or the 剪贴板历史 action's switch (REQ-335).
fn summon_by(slot: HotkeySlot) {
    if summon_refused_by_dialog(if slot == HotkeySlot::History { "the history hotkey" } else { "the summon hotkey" }) {
        return;
    }
    refresh_monitors();
    let mode = if slot == HotkeySlot::History { Mode::History } else { Mode::Launcher };
    let shown = with(|a| a.surface.shown()).flatten();
    let visible = shown.is_some();
    // SAFETY: plain query.
    let fg = unsafe { GetForegroundWindow() };
    let focused = match mode {
        // The launcher as 01 built it: any window of FinalTools in front.
        Mode::Launcher => visible && counts_as_ours(fg),
        // The history: the window itself in front. Another window of FinalTools in front leaves it without the
        // focus, so its hotkey brings it back (CW-13).
        Mode::History => shown == Some(Mode::History) && fg == handles().history,
    };
    trace(|| format!("hotkey: {mode:?} received, window visible {visible}, foreground {}", describe(fg)));
    // The pointer where it was when the hotkey was pressed, not where it is now (WIN-09).
    let pointer = gui::message_pointer();
    let Some((at, allowed, known)) = with(|a| (a.monitors.place_input(pointer), a.gate.allows_summon(), !a.monitors.infos.is_empty())) else { return };
    if !known {
        log("hotkey: no monitor is known; the window is not shown");
        return;
    }
    // 03: an allowed summon ends a tool; its window goes once the launcher or the history took the foreground.
    let ending = if allowed { (picker::take_for_summon(), info::take_for_summon()) } else { (None, None) };
    surface_step(surface::Event::Hotkey { mode, focused, allowed }, Some(at));
    surface_step(surface::Event::StepEnded, Some(at));
    drop(ending);
}

/// Of the first `shown` result lines, how many lie wholly inside a client area `height_px` high at `dpi`, over the bar at its
/// bottom: line k ends where 01's placement puts the next line's top, in pixels by the placement's own rounding (`Dpi::px`, which
/// `window_height` and `slot_rect` use), so a window sized for its lines holds every one of them at any scale.
fn lines_inside(height_px: i32, dpi: u32, shown: usize) -> usize {
    (0..shown).take_while(|k| px(dpi.max(1), INPUT_HEIGHT_DIP + (*k as u32 + 1) * LINE_HEIGHT_DIP + FOOTER_HEIGHT_DIP) <= height_px).count()
}

fn drain_indexer() {
    let (catalog, checked) = with(|a| {
        let mut catalog = None;
        let mut checked = Vec::new();
        while let Ok(m) = a.from_indexer.try_recv() {
            match m {
                FromIndexer::Catalog(c) => catalog = Some(c),
                FromIndexer::UserItems(list) => checked.push(list),
            }
        }
        (catalog, checked)
    })
    .unwrap_or_default();
    if let Some(c) = catalog {
        with(|a| {
            let keep = icon_keep(&c, &a.session.user().user_items);
            prune_icons(&mut a.icons, &mut a.icons_asked, keep);
        });
        dispatch(Event::CatalogReady(c));
    }
    for list in checked {
        dispatch(Event::UserItemsChecked(list));
    }
}

/// Which entries keep their icons after a catalog replacement: the catalog's entries and the user items. The
/// user items' keys are made once here, so each cached icon is one lookup; this runs on the UI thread.
pub fn icon_keep<'a>(catalog: &'a CatalogSnapshot, user_items: &[UserItem]) -> impl Fn(&EntryKey) -> bool + 'a {
    let users: HashSet<EntryKey> = user_items.iter().map(|u| EntryKey::for_user_item(&u.path)).collect();
    move |k: &EntryKey| catalog.get(k).is_some() || users.contains(k)
}

/// After a catalog replacement: icons of entries that are gone are dropped, and icons that failed are asked
/// for again when next shown.
pub fn prune_icons<V>(icons: &mut HashMap<(EntryKey, u32), Option<V>>, asked: &mut HashSet<(EntryKey, u32)>, keep: impl Fn(&EntryKey) -> bool) {
    let failed: HashSet<(EntryKey, u32)> = icons.iter().filter(|(_, v)| v.is_none()).map(|(k, _)| k.clone()).collect();
    icons.retain(|(k, _), v| v.is_some() && keep(k));
    asked.retain(|k| keep(&k.0) && !failed.contains(k));
}

fn drain_icons() {
    with(|a| {
        while let Ok(r) = a.icon_rx.try_recv() {
            let picture = r.pixels.and_then(|p| ft_ui::picture::Picture::from_premultiplied_bgra(r.px, r.px, &p));
            a.icons.insert((r.key, r.px), picture);
        }
    });
    gui::refresh();
}

/// The palette for the preferences and the system as they are now, everywhere: the launcher and history window, the
/// notice, the settings window, later menus and an open prompt; the 外观 page shows the system's part. Run by the
/// system's messages, by every change of the preferences and by the test seam.
fn refresh_palette() {
    let Some(prefs) = with(|a| a.prefs.clone()) else { return };
    // R1: the one read of the system for this refresh, for the palette and the page alike.
    let system = theme::system();
    let resolved = theme::current(prefs.theme, prefs.accent, system);
    let palette: theme::Palette = resolved.into();
    let high_contrast = resolved.look == ft_prefs_core::palette::Look::HighContrast;
    settings::appearance_changed(&appearance_now(&prefs, system));
    let changed = with(|a| {
        a.plugins.set_dark(dark(&prefs, system));
        if a.palette == palette {
            return false;
        }
        a.palette = palette;
        true
    })
    .unwrap_or(false);
    // The look and the disabled colour live outside the nine roles: a change of either alone counts too.
    let changed = LAST_RESOLVED.with(|l| l.replace(Some(resolved))) != Some(resolved) || changed;
    if changed {
        // GPUI's windows, the history's among them, are all drawn again with it.
        gui::set_palette(resolved);
        settings::palette_changed(palette, high_contrast);
        notes::palette_changed();
        // Ends a tracked menu of ours (R6) and redraws an open prompt (R15).
        crate::dialogs::palette_changed(palette, resolved.disabled.into(), high_contrast);
        invalidate_notice();
        // R6 / Q13 (a): window info closes through the path a summon uses to end it; no edit of info.rs.
        drop(info::take_for_summon());
    }
}

thread_local! {
    /// The palette `refresh_palette` resolved last, its look and disabled colour included.
    static LAST_RESOLVED: std::cell::Cell<Option<ft_prefs_core::palette::Palette>> = const { std::cell::Cell::new(None) };
}

/// R8 (a): while the system colour dialog is open a summon (`what`: a hot key or a second start) does nothing and
/// logs one line, as PR 3 ruled for the tray and 退出 during a nested loop. True when the summon is refused.
fn summon_refused_by_dialog(what: &str) -> bool {
    if !crate::dialogs::system_dialog_open() {
        return false;
    }
    log(&format!("summon: {what} ignored, the colour dialog is open"));
    true
}

/// Repaints the notice window if it shows.
fn invalidate_notice() {
    let h = handles();
    // SAFETY: plain query and repaint of our own window.
    unsafe {
        if IsWindowVisible(h.notice).as_bool() {
            let _ = InvalidateRect(Some(h.notice), None, true);
        }
    }
}

/// A menu, prompt or dialog of the launcher's has ended: its loop no longer takes the messages, so the own loop is
/// due again unless a GPUI window has the keyboard.
pub(crate) fn modal_ended() {
    if !quit_again() {
        gui::settle_loop();
    }
}

/// A system dialog that was open as the program ended may have taken the quit message for itself, and the program would stay
/// with nothing to show. True when the program ends.
pub(crate) fn quit_again() -> bool {
    let ends = ENDS.with(|e| e.get());
    if ends {
        // SAFETY: ends this thread's message loop.
        unsafe { PostQuitMessage(0) };
    }
    ends
}

unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let handled = guarded("window message", || on_message(hwnd, msg, wp, lp)).flatten();
    // Handled by GPUI's loop: the own loop takes over again unless a GPUI window has the keyboard.
    gui::settle_loop();
    match handled {
        Some(r) => r,
        // SAFETY: default handling of a message for our window.
        None => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

/// `Some` when the launcher handled the message itself.
fn on_message(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
    match msg {
        gui::WM_OWN_LOOP => {
            gui::enter_own_loop();
            Some(LRESULT(0))
        }
        gui::WM_UI => {
            gui::drain();
            Some(LRESULT(0))
        }
        hgui::WM_HISTORY_UI => {
            hgui::drain();
            Some(LRESULT(0))
        }
        // A summon before GPUI has made the input window and the history window waits for them, with its own time and
        // pointer, and is handled once, when both windows are there.
        WM_HOTKEY | WM_SECOND_INSTANCE | crate::takeback::WM_TAKEN if !(gui::is_ready() && hgui::is_ready()) => {
            gui::hold_summon(msg, wp, lp);
            Some(LRESULT(0))
        }
        WM_HOTKEY => {
            gui::message_taken();
            if wp.0 == usize::from(crate::takeback::RELAY_ID) {
                relayed();
            } else {
                on_hotkey(wp, lp);
            }
            Some(LRESULT(0))
        }
        crate::takeback::WM_TAKEN => {
            gui::message_taken();
            if wp.0 == crate::takeback::STRAYED {
                relayed();
            } else if wp.0 == crate::takeback::TAPPED {
                win_tapped(crate::takeback::tapped_at(lp));
            } else {
                relay_taken(None);
            }
            Some(LRESULT(0))
        }
        WM_TIMER if wp.0 == crate::takeback::RELAY_TIMER => {
            relayed();
            Some(LRESULT(0))
        }
        crate::snip::WM_ASSOCIATIONS => {
            // It may come inside any call that lets sent messages in: only noted here.
            crate::snip::heard(handles().hwnd, wp, lp);
            Some(LRESULT(0))
        }
        crate::snip::WM_ASSOCIATIONS_READ => {
            shot_settings::follow_system();
            Some(LRESULT(0))
        }
        crate::guard::WM_GUARD => {
            guard_run("event");
            Some(LRESULT(0))
        }
        WM_TRAY => {
            on_tray(tray::decode(wp, lp), true);
            Some(LRESULT(0))
        }
        // The shell restarted: it lost the icon, so it is added again once (the icon remade if the primary DPI
        // changed), its outcome logged by the tray module; a failed add is retried by the timer, not here.
        _ if tray::is_taskbar_created(msg) => {
            log("tray: TaskbarCreated");
            let wanted = with(|a| a.prefs.tray).unwrap_or(true);
            tray::resync(wanted);
            settle_tray_timer();
            write_test_state();
            Some(LRESULT(0))
        }
        WM_TIMER if wp.0 == TRAY_RETRY_TIMER => {
            tray_sync();
            write_test_state();
            Some(LRESULT(0))
        }
        // PR B: the update's clock, and a check or download that came back.
        WM_TIMER if wp.0 == update::UPDATE_TIMER => {
            update::tick();
            plugins::auto::tick();
            Some(LRESULT(0))
        }
        WM_TIMER if wp.0 == notes::NOTES_TIMER => {
            notes::tick();
            Some(LRESULT(0))
        }
        notes::WM_NOTES => {
            notes::on_message();
            Some(LRESULT(0))
        }
        WM_TIMER if wp.0 == update::IDLE_TIMER => {
            update::idle_tick();
            Some(LRESULT(0))
        }
        update::WM_UPDATE => {
            update::drain();
            Some(LRESULT(0))
        }
        plugins::WM_PLUGINS => {
            plugins::drain();
            Some(LRESULT(0))
        }
        // D10: a close asked of this window as a window ends nothing; the program ends through 退出 and `WM_CLOSE`
        // alone. The input window's own is in `gui`, the history window's in `hgui`.
        WM_SYSCOMMAND if (wp.0 & 0xFFF0) as u32 == SC_CLOSE => {
            log("the message window: SC_CLOSE, not taken");
            Some(LRESULT(0))
        }
        WM_SECOND_INSTANCE if wp.0 == instance::FOR_CAPTURE => {
            log("a start for a screenshot");
            gui::message_taken();
            shot_settings::asked_by_system();
            Some(LRESULT(0))
        }
        WM_SECOND_INSTANCE => {
            if summon_refused_by_dialog("a second start") {
                return Some(LRESULT(0));
            }
            gui::message_taken();
            refresh_monitors();
            let pointer = Monitors::pointer_now();
            match with(|a| (!a.monitors.infos.is_empty()).then(|| a.monitors.place_input(pointer))).flatten() {
                Some(at) => {
                    let ending = (picker::take_for_summon(), info::take_for_summon());
                    surface_step(surface::Event::Summon { mode: Mode::Launcher }, Some(at));
                    surface_step(surface::Event::StepEnded, Some(at));
                    drop(ending);
                }
                None => log("second start: no monitor is known; the window is not shown"),
            }
            // Q3 (a): the step the summon-taken notice asks for tries a refused row again, after the summon, in the
            // same message; a registration takes no focus.
            retry_unavailable("second start");
            Some(LRESULT(0))
        }
        // Our owner-drawn menu items (04's PR 4, 7): the launcher window owns every menu of ours.
        WM_MEASUREITEM if wp.0 == 0 => {
            // SAFETY: the structure the system handed us for this message.
            let m = unsafe { &mut *(lp.0 as *mut windows::Win32::UI::Controls::MEASUREITEMSTRUCT) };
            crate::dialogs::measure_menu_item(m).then_some(LRESULT(1))
        }
        WM_DRAWITEM if wp.0 == 0 => {
            // SAFETY: the structure the system handed us for this message.
            let d = unsafe { &*(lp.0 as *const windows::Win32::UI::Controls::DRAWITEMSTRUCT) };
            crate::dialogs::draw_menu_item(d).then_some(LRESULT(1))
        }
        WM_DPICHANGED => {
            // The scale of this window's monitor changed: it takes the system's rectangle, hidden as it is.
            // SAFETY: the system passes a rectangle valid for this message.
            unsafe {
                let r = *(lp.0 as *const RECT);
                let _ = SetWindowPos(hwnd, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
            }
            Some(LRESULT(0))
        }
        WM_DISPLAYCHANGE => {
            log("display: changed");
            refresh_monitors();
            tray::refresh_icon();
            settle_tray_timer();
            None
        }
        WM_SETTINGCHANGE => {
            refresh_monitors();
            refresh_palette();
            None
        }
        WM_SYSCOLORCHANGE | WM_THEMECHANGED => {
            refresh_palette();
            None
        }
        WM_TIMER if wp.0 == GLIDE_TIMER => {
            glide::arrive();
            Some(LRESULT(0))
        }
        WM_TIMER if wp.0 == HOLD_TIMER => {
            if glide::let_go() {
                plugin_resize();
            }
            Some(LRESULT(0))
        }
        WM_TIMER if wp.0 == FRONT_READ_TIMER => {
            front_read_late();
            Some(LRESULT(0))
        }
        WM_TIMER if wp.0 == STEP_PAINT_TIMER => {
            // SAFETY: our own timer.
            unsafe {
                let _ = KillTimer(Some(hwnd), STEP_PAINT_TIMER);
            }
            show_step();
            Some(LRESULT(0))
        }
        WM_ERASEBKGND => Some(LRESULT(1)),
        WM_INDEXER => {
            drain_indexer();
            Some(LRESULT(0))
        }
        WM_ICON => {
            drain_icons();
            Some(LRESULT(0))
        }
        WM_LAUNCHED | WM_SETTINGS | WM_CLIP_SETTINGS | WM_ACTED | WM_ACTION_SETTINGS | WM_PASTED | WM_PREFS | WM_STORE => {
            drain_mailboxes();
            Some(LRESULT(0))
        }
        WM_HISTORY_CHANGED => {
            on_history_changed();
            Some(LRESULT(0))
        }
        WM_HISTORY_WORKER => {
            drain_history_worker();
            Some(LRESULT(0))
        }
        WM_HISTORY_OPS => {
            drain_history_ops();
            Some(LRESULT(0))
        }
        WM_ENGINE_STARTED => {
            with(|a| {
                if let Some(start) = a.engine_start.as_mut() {
                    start.ready = true;
                }
            });
            attach_engine();
            Some(LRESULT(0))
        }
        #[cfg(feature = "desktop-tests")]
        WM_TEST_SETTINGS => {
            // The state is written once the command returns, from the page as it stands then: a change made only
            // inside the management centre reaches the file through no other event.
            let done = settings::test_command(settings::TestCommand::from_wparam(wp.0));
            write_test_state();
            Some(LRESULT(done))
        }
        #[cfg(feature = "desktop-tests")]
        WM_TEST_FORM => {
            let id = (wp.0 & 0xFFFF) as u32;
            let action = ((wp.0 >> 16) & 0xFF) as u8;
            let row = (wp.0 >> 24) & 0xFFFF;
            let text = if matches!(action, 1 | 3) {
                with(|a| a.store.dir().join("form-input.txt")).and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default()
            } else {
                String::new()
            };
            let done = settings::test_act(id, action, row, &text);
            write_test_state();
            Some(LRESULT(isize::from(done)))
        }
        #[cfg(feature = "desktop-tests")]
        WM_TEST_BACKUP => {
            let done = test_backup(wp.0);
            write_test_state();
            Some(LRESULT(done))
        }
        #[cfg(feature = "desktop-tests")]
        WM_TEST_TRAY => {
            // The seam passes the gate a real click passes; the icon's own messages take the same path.
            let ev = match wp.0 {
                2 => Some(TrayEvent::Press),
                3 => Some(TrayEvent::Select { at: POINT::default(), keyboard: false }),
                _ => None,
            };
            let done = ev.map_or(0, |ev| on_tray(ev, false));
            write_test_state();
            Some(LRESULT(done))
        }
        #[cfg(feature = "desktop-tests")]
        WM_TEST_WRITE_FAULT => {
            with(|a| a.write_fault.fail_next_at(0));
            Some(LRESULT(1))
        }
        WM_SETTLE_DEACTIVATION => {
            settle_deactivation(wp.0);
            Some(LRESULT(0))
        }
        WM_FRONT_READ => {
            front_read();
            Some(LRESULT(0))
        }
        #[cfg(feature = "desktop-tests")]
        WM_TEST_SEEN => {
            write_test_state();
            Some(LRESULT(0))
        }
        shot::WM_SHOT => {
            shot::on_reply();
            Some(LRESULT(0))
        }
        #[cfg(feature = "shot-test-actions")]
        WM_TEST_SHOT => Some(LRESULT(shot::test_action(wp.0, lp.0))),
        // The Windows session may end: FinalTools never holds it up ("Applications should respect the user's
        // intentions and return TRUE", Microsoft Learn, WM_QUERYENDSESSION, 2026-12-18). PR B: from here on no
        // installer is started; a downloaded update waits for the next start.
        WM_QUERYENDSESSION => {
            shot::session(false);
            update::session_ending();
            Some(LRESULT(1))
        }
        // It ends: "the session can end any time after all applications have returned from processing this message"
        // (Microsoft Learn, WM_ENDSESSION, 2026-12-18), so what waits is written now and nothing new is started.
        WM_ENDSESSION => {
            if wp.0 != 0 {
                shot::session(true);
                update::session_ending();
                // Told only: Windows waits for them as for any program.
                with(|a| a.plugins.quit_all());
                // One wait in all: the data, then the log, within the one limit; nothing before them waits.
                let until = Instant::now() + FLUSH_WITHIN;
                guarded("mailboxes", || drain_for_save(until));
                // The notes' own thread and the store's work at the same time: waiting for one takes nothing from the other.
                let place = guarded("notes", || notes::session_ends(until.saturating_duration_since(Instant::now()))).flatten();
                let flusher = with(|a| a.store.flusher());
                let written = flusher.is_some_and(|f: Flusher| f.flush(until.saturating_duration_since(Instant::now())));
                log(&format!("the Windows session ends; data written: {written}"));
                flush_log(until.saturating_duration_since(Instant::now()));
                // With what is left of the time: the process may be ended as soon as this returns.
                if let Some(place) = place {
                    notes::place_kept(&place, until);
                }
            }
            Some(LRESULT(0))
        }
        WM_CLOSE => {
            // 11-notes' REQ-1136: the person is asked first when a note could not be saved.
            if notes::may_close() && !shot::request_close() {
                close_all();
            }
            Some(LRESULT(0))
        }
        WM_DESTROY => {
            shot::stop();
            shot_settings::stop();
            crate::guard::close();
            drop(with(|a| a.key_hook.take()));
            update::stop();
            plugins::stop();
            ENDS.with(|e| e.set(true));
            quit_again();
            Some(LRESULT(0))
        }
        _ => None,
    }
}

// ------------------------------------------------------------------------------------------------ notice

/// A notice (REQ-05, REQ-74): a small window that does not take the focus, near the bottom of the monitor
/// under the pointer, gone after a few seconds or on a click.
fn show_notice(text: &str) {
    log(&format!("notice: {text}"));
    place_notice(text);
}

thread_local! {
    /// PR 10's L5 (fix round 3): the start's report as it was placed (the startup-entry warning, kept files, the
    /// clipboard limits), or that report with a hold reminder after it; `None` when the start told nothing.
    static START_NOTICE: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// PR 9's hold reminder (`cliphold`'s tell). While the start's report is still the notice on screen, the reminder goes
/// after it, so what the start had to tell is not replaced; otherwise it shows as any notice.
pub(crate) fn show_reminder(text: &str) {
    let start = START_NOTICE.with(|s| s.borrow().clone());
    let h = handles();
    // SAFETY: a plain query on our notice window.
    let shown = unsafe { IsWindowVisible(h.notice).as_bool() };
    let current = with(|a| a.notice.clone()).unwrap_or_default();
    match joined_notice(start.as_deref(), &current, shown, text) {
        Some(joined) => {
            START_NOTICE.with(|s| *s.borrow_mut() = Some(joined.clone()));
            // The start's notice keeps its click (a hotkey notice opens 快捷键).
            let linked = with(|a| a.notice_entry).unwrap_or(false);
            log(&format!("notice: {joined}"));
            place_entry(&joined, linked);
        }
        None => show_notice(text),
    }
}

/// L5's rule: the notice to place for `reminder` when the start placed `start` and `current` is the notice now
/// (`shown`: on screen). `None`: the reminder alone. A reminder the joined text already ends with is not added again.
fn joined_notice(start: Option<&str>, current: &str, shown: bool, reminder: &str) -> Option<String> {
    let start = start.filter(|s| shown && *s == current)?;
    if start.ends_with(reminder) {
        return Some(start.to_string());
    }
    Some(lang::sentences([start, reminder]))
}

/// Shows a notice without logging it.
fn place_notice(text: &str) {
    place_entry(text, false);
}

/// Shows a notice, `linked` if a click on it opens 快捷键. Text and flag are published in one borrow, before the test
/// state is written (S4).
fn place_entry(text: &str, linked: bool) {
    let h = handles();
    let (mons, font) = match with(|a| {
        if let Some(held) = &mut a.held { held.place(text, &a.notice, linked) }
        a.notice = text.to_string();
        a.notice_entry = linked;
        (a.monitors.clone(), a.font)
    }) {
        Some(v) => v,
        None => return,
    };
    let at = mons.place_input(Monitors::pointer_now());
    let Some(m) = mons.infos.get(at.pointer_monitor).or(mons.infos.first()) else { return };
    let dpi = m.dpi.0;
    let width = px(dpi, 480).min(m.work.width());
    let wide: Vec<u16> = text.encode_utf16().collect();
    let mut rc = RECT { left: 0, top: 0, right: width - 2 * px(dpi, 16), bottom: 0 };
    // SAFETY: measuring and showing our own notice window.
    unsafe {
        let hdc = windows::Win32::Graphics::Gdi::GetDC(Some(h.notice));
        let old = SelectObject(hdc, font.into());
        let mut buf = wide.clone();
        DrawTextW(hdc, &mut buf, &mut rc, DT_CALCRECT | DT_WORDBREAK | DT_NOPREFIX);
        SelectObject(hdc, old);
        windows::Win32::Graphics::Gdi::ReleaseDC(Some(h.notice), hdc);
        let height = rc.bottom + 2 * px(dpi, 12);
        let x = m.work.left + (m.work.width() - width) / 2;
        let y = m.work.bottom - height - px(dpi, 24);
        // During a pick the notice goes right under the overlay: it never covers it or takes its clicks (03).
        let after = picker::overlay().unwrap_or(HWND_TOPMOST);
        let _ = SetWindowPos(h.notice, Some(after), x, y, width, height, SWP_NOACTIVATE | SWP_SHOWWINDOW);
        let _ = InvalidateRect(Some(h.notice), None, true);
        SetTimer(Some(h.notice), NOTICE_TIMER, NOTICE_MS, None);
    }
    // Test builds only: every placement counts, before its state write, so two placements of one text differ.
    #[cfg(feature = "desktop-tests")]
    NOTICES.with(|c| c.set(c.get() + 1));
    write_test_state();
}

/// Begins a hold of notices; false when one is already on, and then the caller releases nothing.
fn hold_notices() -> bool {
    with(|a| {
        if a.held.is_some() {
            return false;
        }
        a.held = Some(LinkedHeld::new());
        true
    })
    .unwrap_or(false)
}

/// Logs a notice as [`show_notice`] does; holds it while a hold is on, and shows it otherwise.
fn hold_or_show(text: &str) {
    hold_or_show_as(text, false);
}

fn hold_or_show_as(text: &str, linked: bool) {
    log(&format!("notice: {text}"));
    let held = with(|a| match &mut a.held {
        Some(h) => {
            h.push(text.to_string(), linked);
            true
        }
        None => false,
    })
    .unwrap_or(false);
    if !held {
        place_entry(text, linked);
    }
}

/// Ends the hold: the notices placed during it and still to be read, the held ones and `report`, joined on one line,
/// are placed once. Only the notice already on screen: nothing new is placed.
fn release_notices(report: Option<&str>) {
    if let Some((text, linked)) = with(|a| a.held.take().and_then(|h| h.release(&a.notice, report))).flatten() {
        place_entry(&text, linked);
    }
}

/// A hotkey notice (Q6): shown as any notice, and a click on it opens 快捷键.
fn show_linked_notice(text: &str) {
    log(&format!("notice: {text}"));
    place_entry(text, true);
}

/// [`hold_or_show`] for a hotkey notice: the entry goes with it into the join.
fn hold_or_show_linked(text: &str) {
    hold_or_show_as(text, true);
}

unsafe extern "system" fn notice_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let handled = guarded("notice message", || on_notice(hwnd, msg)).flatten();
    match handled {
        Some(r) => r,
        // SAFETY: default handling of a message for our window.
        None => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

fn hide_notice(hwnd: HWND) {
    log("notice: closed");
    with(|a| {
        a.notice.clear();
        a.notice_entry = false;
    });
    // SAFETY: hiding our own window and stopping its timer.
    unsafe {
        let _ = KillTimer(Some(hwnd), NOTICE_TIMER);
        let _ = ShowWindow(hwnd, SW_HIDE);
    }
    write_test_state();
}

/// The page a notice with the entry opens: where the hotkey it names is changed. The notice may have come before the
/// language changed (04's REQ-442).
fn notice_page(text: &str) -> settings::PageId {
    if COMMAND_NOTICE.both().iter().any(|begins| text.starts_with(begins)) {
        settings::PageId::CommandHotkeys
    } else {
        settings::PageId::Hotkeys
    }
}

/// A click on the notice hides it. If the notice carried the entry (`notice_entry`), the settings window opens on 快捷键
/// (REQ-401 ③) through `open_settings_at`, unless a nested loop of ours runs or the system colour dialog is open:
/// then one log line and nothing opens (R9, as the tray and the hotkeys then). The foreground is not promised: the
/// notice never activates (WS_EX_NOACTIVATE, MA_NOACTIVATE), and no page settles whether its click counts as our last
/// input (R10). Test builds advance `notice_clicks` and write the test state after the gate and the decision to open,
/// on every return path, so a test that sees the count grow sees what the click did (T5).
fn notice_clicked(hwnd: HWND) {
    let (entry, page) = with(|a| (a.notice_entry, notice_page(&a.notice))).unwrap_or((false, settings::PageId::Hotkeys));
    hide_notice(hwnd);
    let launcher = handles().hwnd;
    let click = notice_click(entry, nested_loop_running(launcher), crate::dialogs::system_dialog_open());
    if click == NoticeClick::Blocked {
        log("notice: clicked while a dialog is open; nothing opened");
    }
    // T5: counted after the gate and the decision to open, before what the decision runs, so the count never runs
    // ahead of what the click did: for an open, the window's own start is part of this message.
    if click == NoticeClick::Open {
        open_settings_at(|h| settings::Entry::Notice { launcher: h }, Some(page));
    }
    #[cfg(feature = "desktop-tests")]
    NOTICE_CLICKS.with(|c| c.set(c.get() + 1));
    write_test_state();
}

fn on_notice(hwnd: HWND, msg: u32) -> Option<LRESULT> {
    match msg {
        WM_MOUSEACTIVATE => Some(LRESULT(MA_NOACTIVATE as isize)),
        WM_TIMER => {
            hide_notice(hwnd);
            Some(LRESULT(0))
        }
        // Every left press on a window of ours reaches the launcher's session while it shows: a press here voids a
        // confirm step (03's REQ-311), as one on the input window does.
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK if !history_shown() => {
            // SAFETY: plain queries; the time of the message being handled is when the press was made.
            let (double_click_ms, made) = unsafe { (GetDoubleClickTime(), GetMessageTime() as u32) };
            dispatch(Event::Pressed { spot: Spot::Elsewhere, double: msg == WM_LBUTTONDBLCLK, double_click_ms, made });
            None
        }
        WM_LBUTTONUP => {
            notice_clicked(hwnd);
            Some(LRESULT(0))
        }
        // A close from outside hides it: the default would destroy it, and every later notice would use a dead handle.
        WM_CLOSE => {
            hide_notice(hwnd);
            Some(LRESULT(0))
        }
        WM_PAINT => {
            let (text, palette, font) = with(|a| (a.notice.clone(), a.palette, a.font))?;
            let mut ps = PAINTSTRUCT::default();
            // SAFETY: the paint cycle of our window with objects the app owns.
            unsafe {
                let dpi = GetDpiForWindow(hwnd).max(96);
                let hdc = BeginPaint(hwnd, &mut ps);
                let mut rc = RECT::default();
                let _ = GetClientRect(hwnd, &mut rc);
                let brush = CreateSolidBrush(palette.background.colorref());
                FillRect(hdc, &rc, brush);
                let _ = DeleteObject(brush.into());
                let old = SelectObject(hdc, font.into());
                SetBkMode(hdc, TRANSPARENT);
                SetTextColor(hdc, palette.text.colorref());
                let mut r = RECT { left: px(dpi, 16), top: px(dpi, 12), right: rc.right - px(dpi, 16), bottom: rc.bottom - px(dpi, 12) };
                let mut wide: Vec<u16> = text.encode_utf16().collect();
                DrawTextW(hdc, &mut wide, &mut r, DT_LEFT | DT_WORDBREAK | DT_NOPREFIX);
                SelectObject(hdc, old);
                let _ = EndPaint(hwnd, &ps);
            }
            Some(LRESULT(0))
        }
        WM_ERASEBKGND => Some(LRESULT(1)),
        _ => None,
    }
}

// ------------------------------------------------------------------------------------------- test state

/// Test builds only, written whether or not a notice is up, from the app's own state inside `write_test_state`'s one
/// borrow (S4): `hotkey` with the slot as the second field, then the name and `registered <id>`, `form`, `taken` or
/// `same`; `hotkey_counts` with the registrations and releases since start and the ids kept aside; PR 6's
/// `quiet_dnd` 0 or 1, `quiet_list` with how many names the list holds, `quiet_commits` with the page's adds since
/// start, and `guard_hooks` with the hooks installed and
/// the hooks whose removal was refused; `notice_entry` 0 or 1 from `a.notice_entry`; `notice_clicks`, the clicks on
/// the notice since start. All fields tab-separated. The tests read these raw from the state file: the kit's `query`
/// keeps only `settings_` keys.
#[cfg(feature = "desktop-tests")]
fn hotkey_lines(a: &App) -> String {
    let mut out = String::new();
    for slot in HotkeySlot::ALL {
        let row = a.table.row(slot);
        let status = match row.status {
            RowStatus::Registered(id) => format!("registered {}", id.get()),
            RowStatus::Unavailable(Why::Form(_)) => "form".to_string(),
            RowStatus::Unavailable(Why::Taken) => "taken".to_string(),
            RowStatus::Unavailable(Why::SameAs(_)) => "same".to_string(),
            RowStatus::Unavailable(Why::Lost) => "lost".to_string(),
            RowStatus::Yielded => "yielded".to_string(),
        };
        out.push_str(&format!("hotkey	{}	{}	{status}
", slot_name(slot), hotkey_text(row.stored)));
    }
    let (registered, released) = crate::hotkeys::counts();
    out.push_str(&format!("hotkey_counts	{registered}	{released}	{}
", a.table.aside().len()));
    // PR 6, always written (B1): the two settings as the guard reads them, and the guard's hooks: installed now
    // (foreground, window) and those whose removal was refused (N9; kept and tried again).
    out.push_str(&format!("quiet_dnd	{}
", u8::from(a.prefs.fullscreen_dnd)));
    out.push_str(&format!("quiet_list	{}
", a.prefs.no_summon.iter().count()));
    // Each add the 免打扰 page sent to the hub since start, session-wide (8.3).
    out.push_str(&format!("quiet_commits	{}
", settings::quiet_commits()));
    // Always present: the guard's borrows never span a call into the app, so `hooks` answers here; were it ever in
    // use, the line says so rather than going missing.
    match crate::guard::hooks() {
        Some((installed, unresolved)) => out.push_str(&format!("guard_hooks	{installed}	{unresolved}
")),
        None => out.push_str("guard_hooks	busy	busy
"),
    }
    out.push_str(&format!("notice_entry	{}
", u8::from(a.notice_entry)));
    out.push_str(&format!("notice_clicks	{}
", NOTICE_CLICKS.with(|c| c.get())));
    // PR 6 (B14): each showing of the launcher or the history (`a.showings`), and each notice placed (`place_entry`).
    out.push_str(&format!("shows	{}
", a.showings));
    out.push_str(&format!("notices	{}
", NOTICES.with(|c| c.get())));
    out.push_str(&format!("guard_runs	{}
", GUARD_RUNS.with(|c| c.get())));
    out.push_str(&command_lines(a));
    out
}

/// Test builds only: PR 8's lines, after the lines above: each command row (`command`, its binding, hotkey, target
/// key, status and the target's state now), whether a confirm-only step shows, the repeated Alt+F4 messages
/// swallowed (K-410) and the command presses C3 dropped.
#[cfg(feature = "desktop-tests")]
fn command_lines(a: &App) -> String {
    let mut out = String::new();
    for c in a.table.commands() {
        let key = c.target.key();
        let state = match a.session.target_state(key) {
            TargetState::Ready => "ready",
            TargetState::Gone => "gone",
            TargetState::Disabled => "disabled",
        };
        let status = match c.row.status {
            RowStatus::Registered(id) => format!("registered {}", id.get()),
            RowStatus::Unavailable(Why::Form(_)) => "form".to_string(),
            RowStatus::Unavailable(Why::Taken) => "taken".to_string(),
            RowStatus::Unavailable(Why::SameAs(_)) => "same".to_string(),
            RowStatus::Unavailable(Why::Lost) => "lost".to_string(),
            RowStatus::Yielded => "yielded".to_string(),
        };
        out.push_str(&format!("command\t{}\t{}\t{}\t{status}\t{state}\n", c.binding.get(), hotkey_text(c.row.stored), key.as_str()));
    }
    out.push_str(&format!("confirm_only\t{}\n", u8::from(a.session.confirm_only())));
    out.push_str(&format!("repeats_swallowed\t{}\n", REPEATS_SWALLOWED.with(|c| c.get())));
    out.push_str(&format!("presses_dropped\t{}\n", PRESSES_DROPPED.with(|c| c.get())));
    out
}

#[cfg(feature = "desktop-tests")]
thread_local! {
    /// Test builds only (S8, T5): clicks on the notice since start, advanced and published after the gate and the
    /// decision to open, on every return path of `notice_clicked`, so a test knows the click was handled in full
    /// before it asserts that nothing opened.
    static NOTICE_CLICKS: Cell<u32> = const { Cell::new(0) };
    /// Test builds only (PR 6, B14): notices placed since start, counted in `place_entry`, the writer every notice
    /// path goes through (linked notices and released holds included).
    static NOTICES: Cell<u64> = const { Cell::new(0) };
    /// Test builds only (PR 6, finding 15): evaluations that ran since start (`guard_run`), changed or not.
    static GUARD_RUNS: Cell<u64> = const { Cell::new(0) };
}

/// Test builds only: what the window shows, one fact per line, for the desktop tests to read.
#[cfg(feature = "desktop-tests")]
fn write_test_state() {
    let h = handles();
    // SAFETY: plain queries on our windows.
    let shown = if history_shown() { h.history } else { h.input };
    let (visible, rect) = unsafe {
        let mut rc = RECT::default();
        let _ = GetWindowRect(shown, &mut rc);
        (IsWindowVisible(shown).as_bool(), rc)
    };
    let in_box = gui::box_text();
    let Some((path, text)) = with(|a| {
        let path = a.state_file.clone()?;
        let v = a.session.view();
        let mut out = String::new();
        // Written only by a desktop-tests build: the desktop tests check it before any input.
        out.push_str("build\tdesktop-tests\n");
        out.push_str(&format!("visible\t{}\n", u8::from(visible)));
        out.push_str(&format!("text\t{}\n", a.session.text()));
        // 08-plugins: what the input box shows (the plug-in's input while a panel is open).
        out.push_str(&format!("box\t{in_box}\n"));
        // 08-plugins: the open panel's plug-in, and the plug-in rows for the text with the selected one.
        if let Some(id) = a.plugins.open_id() {
            out.push_str(&format!("plugin_panel\t{id}\n"));
        }
        if let Some(text) = a.plugins.notice() {
            out.push_str(&format!("plugin_notice\t{text}\n"));
        }
        out.push_str(&format!("plugin_rows\t{}\t{}\n", plugin_lines(a), plugin_selected(a).map_or("-".to_string(), |s| s.to_string())));
        out.push_str(&strip::state());
        if let Some(s) = shot::launcher::stickers() {
            out.push_str(&format!("stickers\t{}\t{}\n", s.count, s.text));
        }
        out.push_str(&hosted::state());
        out.push_str(&format!("rect\t{}\t{}\t{}\t{}\n", rect.left, rect.top, rect.right - rect.left, rect.bottom - rect.top));
        if let Some(p) = a.session.placement() {
            out.push_str(&format!("placement\t{}\t{}\t{}\t{}\n", p.monitor, p.x, p.y, p.width));
        }
        // 03: what is attached, its count (characters or files), the chip's label, and the age the tap gave it at
        // its summon (`-` for a paste).
        if let Some(at) = a.session.attachment() {
            let (kind, n) = match at {
                Attachment::Text(_) => ("text", at.as_text().map_or(0, |t| t.chars().count())),
                Attachment::Files(p) => ("files", p.len()),
            };
            let age = a.brought_age.map_or("-".to_string(), |ms| ms.to_string());
            out.push_str(&format!("attached\t{kind}\t{n}\t{}\t{age}\n", chip::label(at)));
        }
        // 03: the window in front, its folder or why there is none, and which of its rows a frame displayed.
        if let Some(w) = a.session.front() {
            let folder = match &w.kind {
                WindowKind::FileManager { folder } => file_target(folder.as_deref().map_err(|e| *e)),
                WindowKind::Other => "-".to_string(),
            };
            out.push_str(&format!("front\t{}\t{folder}\n", w.program));
        }
        let [copy, terminal] = a.session.front_shown();
        out.push_str(&format!("front_shown\t{}\t{}\n", u8::from(copy), u8::from(terminal)));
        {
            use std::sync::atomic::Ordering;
            out.push_str(&format!("direct_opens_failed\t{}\n", a.direct_seen.opens_failed.load(Ordering::SeqCst)));
            let owner = match a.direct_seen.owner.load(Ordering::SeqCst) {
                2 => "1",
                1 => "0",
                _ => "-",
            };
            out.push_str(&format!("direct_owner_ok\t{owner}\n"));
        }
        out.push_str(&format!("selected\t{}\n", v.selected.map_or("-".to_string(), |s| s.to_string())));
        out.push_str(&format!("top\t{}\n", v.top));
        for line in v.lines.iter().flat_map(|l| v.parts(l)) {
            match line {
                Line::Pins { .. } | Line::PinName | Line::Recents { .. } => {}
                Line::Header(s) => out.push_str(&format!("header\t{s:?}\n")),
                Line::Status(s) => out.push_str(&format!("status\t{s:?}\t{}\n", status_text(*s))),
                Line::Row(r) => {
                    let row = &v.rows[*r];
                    out.push_str(&format!(
                        "row\t{:?}\t{}\t{}\t{}\t{}\n",
                        row.section,
                        row.entry.name.display,
                        row.alias.as_deref().unwrap_or(""),
                        u8::from(row.entry.broken),
                        row.entry.key.as_str()
                    ));
                }
                Line::Extension(j) => {
                    let row = &v.extensions[*j];
                    out.push_str(&trf!("action\t{:?}\t{}\t{}\t截图与贴图\n", "action\t{:?}\t{}\t{}\tScreenshots and pins\n", row.section, row.extension.display, row.extension.key.as_str()));
                }
                Line::Note(j) => out.push_str(&format!("note\tNotes\t{}\t{}\n", v.notes[*j].name, v.notes[*j].text)),
                // 03: one line per action, the second line it shows as its target.
                Line::Action(j) => {
                    let row = &v.actions[*j];
                    let id = match &row.action {
                        Action::Content(c) => c.kind().row().id,
                        Action::Named(n) => n.row().id,
                    };
                    let (target, _) = action_face(&row.action);
                    let target = shown_target(target, a.session.attachment().is_some());
                    out.push_str(&format!("action\t{:?}\t{}\t{id}\t{target}\n", row.section, displayed_action(&a.session, row).0.text));
                }
            }
        }
        // The selected pick: which list, and its index there.
        let list = |p: &Pick| match p {
            Pick::Entry(_) => "row",
            Pick::Note(_) => "note",
            Pick::Action(_) | Pick::Extension(_) => "action",
        };
        out.push_str(&match v.selected.and_then(|n| Some((n, list(&v.pick(n)?)))) {
            Some((n, kind)) => {
                let j = v.picks().take(n).filter(|(_, p)| list(p) == kind).count();
                format!("pick\t{kind}\t{j}\n")
            }
            None => "pick\t-\n".to_string(),
        });
        for handed in a.recorder.handed() {
            out.push_str(&match handed {
                ft_actions_win::Handed::Address(x) => format!("opened\t{x}\n"),
                ft_actions_win::Handed::Explorer(x) => format!("explorer\t{x}\n"),
                // What a normal build would have locked, slept, signed out, restarted or shut down, by action id.
                ft_actions_win::Handed::Power(p) => {
                    let id = ft_actions_core::registry::NAMED.iter().find(|r| r.action.power() == Some(p)).map_or("?", |r| r.id);
                    format!("ran\t{id}\n")
                }
                // A terminal start that was recorded, not made: preset or custom, the file, the start folder, then
                // each argument.
                ft_actions_win::Handed::Start { exe, args, dir, custom } => {
                    let from = if custom { "custom" } else { "preset" };
                    format!("started\t{from}\t{exe}\t{dir}\t{}\n", args.join("\t"))
                }
                // A screenshot that would have started the snipping tool.
                ft_actions_win::Handed::Snip => "snipped\n".to_string(),
            });
        }
        // 03's tools: window info's values while it is up, and the pick's phase.
        out.push_str(&info::test_lines());
        out.push_str(&settings::test_lines());
        out.push_str(&update::test_lines());
        out.push_str(&plugins::test_lines());
        out.push_str(&settings::plugins::test_lines());
        if let Some(phase) = picker::test_phase() {
            out.push_str(&format!("picker\t{phase}\n"));
        }
        if let Some(c) = a.session.confirm() {
            let choice = match c.choice {
                Choice::Cancel => "cancel",
                Choice::Proceed => "proceed",
            };
            let shown = if a.session.confirm_unshown().is_some() { "unshown" } else { "shown" };
            out.push_str(&format!("confirm\t{}\t{choice}\t{shown}\n", c.action.row().id));
        }
        if let Some(m) = &a.menu_open {
            out.push_str(&format!("menu\t{}\n", m.join("\t")));
        }
        if let Some(d) = &a.dialog_open {
            out.push_str(&format!("dialog\tclear\t{d}\n"));
        }
        if !a.notice.is_empty() {
            out.push_str(&format!("notice\t{}\n", a.notice));
        }
        out.push_str(&hotkey_lines(a));
        // The history mode, and the window the focus goes back to (02's REQ-287), so the tests can tell it from
        // the window the system would choose.
        let mode = match a.surface.shown() {
            None => "hidden",
            Some(Mode::Launcher) => "launcher",
            Some(Mode::History) => "history",
        };
        out.push_str(&format!("mode\t{mode}\n"));
        out.push_str(&format!("origin\t{}\n", a.surface.origin().map_or("-".to_string(), |w| (w.0 as isize).to_string())));
        // 04's tray: shown, adds, resyncs, fails, and what the last press saw.
        if let Some(tray::Counts { shown, adds, resyncs, fails, mark }) = tray::state() {
            let mark = match mark {
                Some(tray::ClickMark { shown_at_press: Some(_) }) => "shown",
                Some(tray::ClickMark { shown_at_press: None }) => "hidden",
                None => "none",
            };
            out.push_str(&format!("tray\t{}\t{adds}\t{resyncs}\t{fails}\t{mark}\n", u8::from(shown)));
        }
        if let Some(labels) = TRAY_MENU.with(|m| m.borrow().clone()) {
            out.push_str(&format!("tray_menu\t{}\n", labels.join("\t")));
        }
        if a.history.session.visible() {
            out.push_str(&a.history.test_lines());
        }
        // What the program runs for each settings group, one line each.
        for (name, v) in [
            ("launcher", ft_prefs_core::groups::Value::Launcher(a.session.settings().clone())),
            ("clipboard", ft_prefs_core::groups::Value::Clipboard(a.clip)),
            ("actions", ft_prefs_core::groups::Value::Actions(a.session.action_settings().clone())),
            ("preferences", ft_prefs_core::groups::Value::Preferences(a.prefs.clone())),
        ] {
            out.push_str(&format!("settings\t{name}\t{}\n", v.compact()));
        }
        out.push_str(&format!("catalog\t{}\t{}\n", a.session.catalog().entries.len(), u8::from(a.session.catalog().all_scanned())));
        Some((path, out))
    })
    .flatten() else {
        return;
    };
    let tmp = path.with_extension("tmp");
    if std::fs::write(&tmp, text).is_ok() {
        let _ = std::fs::rename(&tmp, &path);
    }
}

#[cfg(not(feature = "desktop-tests"))]
fn write_test_state() {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_notice_opens_its_page_after_a_change_of_the_language() {
        use lang::{with, Lang};
        for (then, now) in [(Lang::Zh, Lang::En), (Lang::En, Lang::Zh), (Lang::En, Lang::En)] {
            let said = with(then, || command_target_text(OLD, "x", TargetState::Gone));
            assert_eq!(with(now, || notice_page(&said)), settings::PageId::CommandHotkeys, "{said}");
        }
        assert_eq!(notice_page("FinalTools："), settings::PageId::Hotkeys);
    }
    use std::sync::Mutex;

    #[test]
    fn one_drop_counts_both_kinds_of_duplicates_and_a_failed_dispatch_claims_no_additions() {
        use ft_prefs_core::commands::text;
        let mut session = Session::new(Default::default(), Default::default(), vec![]);
        let mut send = |event| {
            let before = session.user().user_items.len();
            let effects = session.handle(1, event);
            let added = session.user().user_items.len() - before;
            assert_eq!(effects, if added == 0 { vec![] } else { vec![Effect::SaveUserData] });
            Some(added)
        };
        let file = (r"C:\Work\Report.txt".to_string(), false);
        assert_eq!(add_user_items(vec![file.clone()], &mut send), text::added(1, 0));
        assert_eq!(add_user_items(vec![file.clone()], &mut send), text::exists("Report.txt"));
        let drop = vec![file.clone(), ("C:/Work/Folder".into(), true), ("c:/work/folder".into(), false)];
        assert_eq!(add_user_items(drop, &mut send), text::added(1, 2));
        assert_eq!(add_user_items(vec![file], |_| None), settings::general::text::NOT_SAVED);
    }

    #[test]
    fn removing_one_visible_item_counts_it_once_even_with_two_stored_spellings() {
        use ft_launcher_core::user::UserData;
        use ft_prefs_core::commands::text;
        let paths = [r"C:\Work\a.txt", "c:/work/A.TXT"];
        let user = UserData {
            user_items: paths.iter().map(|p| UserItem { path: p.to_string(), is_dir: false }).collect(),
            ..Default::default()
        };
        let key = EntryKey::for_user_item(paths[0]);
        for confirmed in 1..=2 {
            let mut session = Session::new(Default::default(), user.clone(), vec![]);
            let line = remove_user_items(vec![key.clone(); confirmed], |event| {
                let before = session.user().user_items.len();
                assert_eq!(session.handle(1, event), [Effect::SaveUserData]);
                Some(before - session.user().user_items.len())
            });
            assert_eq!(line, text::removed(confirmed));
            assert!(session.user().user_items.is_empty());
        }
        assert_eq!(remove_user_items(vec![key.clone(), key.clone()], |_| Some(1)), text::removed(1));
        assert_eq!(remove_user_items(vec![key.clone()], |_| Some(0)), text::removed(0));
        assert_eq!(remove_user_items(vec![key], |_| None), settings::general::text::NOT_SAVED);
    }

    /// A line between the groups and nowhere else, and each entry stands for its own item.
    #[test]
    fn a_menu_parts_its_groups_and_gives_the_item_that_was_chosen() {
        let items = vec![MenuItem::OpenLocation, MenuItem::RunAsAdmin, MenuItem::Pin, MenuItem::RemoveFromRecents];
        let (entries, stands_for) = menu_entries(items.clone(), item_look);
        let labels: Vec<_> = entries.iter().map(|e| e.label().unwrap_or("-")).collect();
        assert_eq!(labels, ["打开所在位置", "以管理员身份运行", "-", "固定", "-", "从最近区移除"]);
        assert_eq!(entries.len(), stands_for.len());
        assert_eq!(stands_for.into_iter().flatten().collect::<Vec<_>>(), items);
        let (one, _) = menu_entries(vec![MenuItem::Pin], item_look);
        assert_eq!(one.len(), 1);
    }

    /// Fix round 3: the app as the limits step sees it. `clips` are the settings in effect at each read (the last
    /// one stays); `counts` the engine's counts at each lookup (`None`: no engine, or the lookup failed; the last
    /// one stays); `answers` PR 9's step's answers in turn. Every question, count lookup and step is recorded.
    struct FakeLimits {
        clips: Vec<ClipSettings>,
        counts: Vec<Option<usize>>,
        answers: Vec<pr9::Agreed>,
        applied: Vec<(ClipSettings, usize)>,
    }

    impl FakeLimits {
        fn new(clips: Vec<ClipSettings>, counts: Vec<Option<usize>>, answers: Vec<pr9::Agreed>) -> FakeLimits {
            FakeLimits { clips, counts, answers, applied: Vec::new() }
        }
    }

    impl LimitsHost for FakeLimits {
        fn clip(&mut self) -> Option<ClipSettings> {
            let c = self.clips[0];
            if self.clips.len() > 1 {
                self.clips.remove(0);
            }
            Some(c)
        }
        fn count(&mut self, _new: ClipSettings) -> Option<usize> {
            let n = self.counts[0];
            if self.counts.len() > 1 {
                self.counts.remove(0);
            }
            n
        }
        fn apply(&mut self, new: ClipSettings, count: usize) -> pr9::Agreed {
            self.applied.push((new, count));
            if self.answers.is_empty() {
                return pr9::Agreed::Applied;
            }
            self.answers.remove(0)
        }
    }

    fn items(n: u32) -> ClipSettings {
        ClipSettings { max_items: n, ..ClipSettings::default() }
    }

    /// Runs the step decided at the question (`at_question`, against the first read) and then at the limits step;
    /// the questions asked after the files, answered with `yes`, and the result line.
    fn run(wanted: ClipSettings, host: &mut FakeLimits, yes: bool) -> (LimitsStep, Vec<String>, String) {
        let step = LimitsStep::with_host(&wanted, host).unwrap();
        let mut asked = Vec::new();
        let line = step.apply_with(host, &mut |q: &str| {
            asked.push(q.to_string());
            yes
        });
        (step, asked, line)
    }

    /// L2: the backup and the app both at 100 when the question is asked, so it says nothing of the limits; 200 is
    /// accepted from outside while it is open. At the limits step 100 differs from 200: the count step runs (here 50
    /// go, asked, agreed) and 100 is applied through PR 9's step; declined, the result says the limits were kept.
    /// A system dialog's own loop takes the quit message without handing it on.
    #[test]
    fn the_program_ends_though_a_dialog_took_the_quit_message() {
        use windows::Win32::UI::WindowsAndMessaging::{PeekMessageW, MSG, PM_REMOVE, WM_QUIT};
        let quits = || {
            let mut msg = MSG::default();
            // SAFETY: this thread's own queue.
            unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() && msg.message == WM_QUIT }
        };
        assert!(!quit_again() && !quits());
        ENDS.with(|e| e.set(true));
        modal_ended();
        assert!(quits());
    }

    #[test]
    fn l2_the_limits_are_decided_at_the_step_on_the_settings_then() {
        for yes in [true, false] {
            let mut host = FakeLimits::new(vec![items(100), items(200)], vec![Some(50)], Vec::new());
            let (step, asked, line) = run(items(100), &mut host, yes);
            assert_eq!(step.asked, LimitsAsked::Nothing, "equal at the question");
            assert_eq!(asked, vec![pr9::text::remove(50)], "yes {yes}");
            if yes {
                assert_eq!(host.applied, vec![(items(100), 50)]);
                assert_eq!(line, "");
            } else {
                assert!(host.applied.is_empty());
                assert_eq!(line, ft_prefs_core::backup::text::LIMITS_KEPT);
            }
        }
        // Equal at the step: nothing to do.
        let mut host = FakeLimits::new(vec![items(100)], vec![Some(0)], Vec::new());
        let (_, asked, line) = run(items(100), &mut host, true);
        assert!(asked.is_empty() && host.applied.is_empty() && line.is_empty());
    }

    /// L3: no engine (the count cannot be had) and a raise: the question carries the unknown-count line, the step
    /// keeps the limits and says so, and PR 9's step is never called. A raise under a hold, where the engine still
    /// runs on a higher record, counts what it removes: positive, it is asked like a lowering.
    #[test]
    fn l3_an_unknown_count_keeps_the_limits_also_for_a_raise() {
        use ft_prefs_core::backup::text;
        let mut host = FakeLimits::new(vec![items(100)], vec![None], Vec::new());
        let (step, asked, line) = run(items(200), &mut host, true);
        assert_eq!(step.asked, LimitsAsked::Unknown);
        assert_eq!(step.ask_line(), text::LIMITS_UNKNOWN);
        assert!(!step.removes());
        assert!(asked.is_empty() && host.applied.is_empty());
        assert_eq!(line, text::LIMITS_UNKNOWN_KEPT);
        // Known at the question, unknown at the step: kept and told as well.
        let mut host = FakeLimits::new(vec![items(100)], vec![Some(0), None], Vec::new());
        let (_, _, line) = run(items(200), &mut host, true);
        assert!(host.applied.is_empty());
        assert_eq!(line, text::LIMITS_UNKNOWN_KEPT);
        // A raise under a hold: 30 would go; the question says so, agreed at the question, applied with 30.
        let mut host = FakeLimits::new(vec![items(100)], vec![Some(30)], Vec::new());
        let (step, asked, line) = run(items(200), &mut host, true);
        assert_eq!(step.asked, LimitsAsked::Count(30));
        assert!(step.removes());
        assert_eq!(step.ask_line(), pr9::text::remove(30));
        assert!(asked.is_empty(), "agreed at the question");
        assert_eq!(host.applied, vec![(items(200), 30)]);
        assert_eq!(line, "");
    }

    /// Fix round 4, M1: recording switched off from outside while the recount question is open, then yes: the value
    /// handed to PR 9 is built on the settings read after the question, so recording stays off.
    #[test]
    fn m1_recording_switched_off_during_the_recount_question_stays_off() {
        let off = ClipSettings { record: false, ..items(100) };
        let mut host = FakeLimits::new(vec![items(100), items(100), items(100), off], vec![Some(5), Some(5), Some(6)], vec![pr9::Agreed::Recount(6)]);
        let (_, asked, line) = run(items(50), &mut host, true);
        assert_eq!(asked, vec![pr9::text::remove(6)]);
        assert_eq!(host.applied, vec![(items(50), 5), (ClipSettings { max_items: 50, ..off }, 6)]);
        assert!(!host.applied[1].0.record, "recording stays off");
        assert_eq!(line, "");
    }

    /// Fix round 4, M1: the three limits changed from outside while a question is open: that answer is not used; the
    /// new count is asked while a round remains, and applied on the new settings. Changed at every question until
    /// the rounds are used up: nothing is applied and the result says the limits were kept.
    #[test]
    fn m1_an_answer_on_limits_changed_meanwhile_is_not_used() {
        use ft_prefs_core::backup::text;
        let moved = pr9::Agreed::Recount(7);
        let mut host = FakeLimits::new(vec![items(100), items(100), items(100), items(80), items(80), items(80)], vec![Some(5), Some(5), Some(7), Some(3)], vec![moved]);
        let (_, asked, line) = run(items(50), &mut host, true);
        assert_eq!(asked, vec![pr9::text::remove(7), pr9::text::remove(3)], "asked again on the new count");
        assert_eq!(host.applied, vec![(items(50), 5), (items(50), 3)], "never with the answer to 7");
        assert_eq!(line, "");
        let clips = vec![items(100), items(100), items(110), items(110), items(120), items(120), items(130), items(130), items(140)];
        let mut host = FakeLimits::new(clips, vec![Some(1), Some(2)], Vec::new());
        let (_, asked, line) = run(items(50), &mut host, true);
        assert_eq!(asked.len(), LIMITS_ROUNDS);
        assert!(host.applied.is_empty());
        assert_eq!(line, lang::sentences([pr9::text::BUSY.s(), text::LIMITS_KEPT.s()]));
    }

    /// Fix round 4, M2: the question said the count is unknown (no engine yet), and the engine attaches while it is
    /// open, so the count at the step is 0. The limits stay for the run, and the result is the unknown-count line;
    /// the same for an import's raise and a restore's defaults (lower than the stored).
    #[test]
    fn m2_an_unknown_count_at_the_question_keeps_the_limits_for_the_run() {
        use ft_prefs_core::backup::text;
        for (what, stored, wanted) in [("import", items(100), items(200)), ("restore", items(3000), ClipSettings::default())] {
            let mut host = FakeLimits::new(vec![stored], vec![None, Some(0)], Vec::new());
            let (step, asked, line) = run(wanted, &mut host, true);
            assert_eq!(step.asked, LimitsAsked::Unknown, "{what}");
            assert_eq!(step.ask_line(), text::LIMITS_UNKNOWN, "{what}");
            assert!(asked.is_empty() && host.applied.is_empty(), "{what}: PR 9's step is not called");
            assert_eq!(line, text::LIMITS_UNKNOWN_KEPT, "{what}");
        }
    }

    /// G2 3: a count that keeps moving. Each question after the first answer is followed by an attempt with it;
    /// when the rounds are used up the step ends with the kept-limits result and asks nothing more.
    #[test]
    fn g2_3_the_recount_asks_only_while_an_attempt_remains() {
        use ft_prefs_core::backup::text;
        let moved = |m| pr9::Agreed::Recount(m);
        let mut host = FakeLimits::new(vec![items(100)], vec![Some(5), Some(6), Some(7), Some(8)], vec![moved(6), moved(7), moved(8), moved(9)]);
        let (_, asked, line) = run(items(50), &mut host, true);
        assert_eq!(host.applied.len(), LIMITS_ROUNDS);
        assert_eq!(asked, vec![pr9::text::remove(6), pr9::text::remove(7), pr9::text::remove(8)], "each question has its attempt");
        assert_eq!(line, lang::sentences([pr9::text::BUSY.s(), text::LIMITS_KEPT.s()]));
    }

    /// G2 2: PR 9's Waiting (the new limits stayed stored, held) is said in PR 9's own words alone; another reason
    /// comes with the kept-limits line. The question that names a count does not say the clipboard history is
    /// unaffected.
    #[test]
    fn g2_2_the_texts_follow_what_happened() {
        use ft_prefs_core::backup::text;
        let mut host = FakeLimits::new(vec![items(100)], vec![Some(5)], vec![pr9::Agreed::NotDone(pr9::text::WAITING.s())]);
        let (_, _, line) = run(items(50), &mut host, true);
        assert_eq!(line, pr9::text::WAITING);
        let mut host = FakeLimits::new(vec![items(100)], vec![Some(5)], vec![pr9::Agreed::NotDone(pr9::text::BUSY.s())]);
        let (_, _, line) = run(items(50), &mut host, true);
        assert_eq!(line, lang::sentences([pr9::text::BUSY.s(), text::LIMITS_KEPT.s()]));
        assert!(!text::IMPORT_ASK_REMOVING.contains("剪贴板历史") && text::IMPORT_ASK_REMOVING.ends_with("使用历史不受影响。"));
        assert!(!text::RESTORE_ASK_REMOVING.contains("剪贴板历史") && text::RESTORE_ASK_REMOVING.ends_with("使用历史不受影响。"));
    }

    /// L4: while a flow is open no other starts; the open flow's end lets the next one start. A record another flow
    /// wrote is not this one's: only `wrote`, set by the flow's own journal, closes one.
    #[test]
    fn l4_one_backup_flow_at_a_time() {
        let first = FlowOpen::begin().expect("the first flow starts");
        assert!(FlowOpen::begin().is_none(), "a second flow during the first does not start");
        FLOW.with(|c| c.set(Flow { wrote: true, ..c.get() }));
        assert!(FlowOpen::begin().is_none(), "nor during its recount, its record written");
        assert!(FLOW.with(|c| c.get().wrote), "the refused flow touched nothing");
        drop(first);
        assert_eq!(FLOW.with(|c| c.get()), Flow::default(), "ended");
        let second = FlowOpen::begin().expect("the next flow starts");
        assert!(!FLOW.with(|c| c.get().wrote), "it has written nothing yet");
        drop(second);
    }

    /// L5: a reminder while the start's report is on screen goes after it, once; when the start told nothing, its
    /// notice was replaced or hidden, the reminder shows alone.
    #[test]
    fn l5_a_reminder_goes_after_the_start_report_on_screen() {
        let (start, reminder) = ("FinalTools：设置无法读取。", "暂未生效。");
        assert_eq!(joined_notice(Some(start), start, true, reminder), Some(lang::sentences([start, reminder])));
        let joined = lang::sentences([start, reminder]);
        assert_eq!(joined_notice(Some(&joined), &joined, true, reminder), Some(joined.clone()), "not twice");
        assert_eq!(joined_notice(None, "", true, reminder), None);
        assert_eq!(joined_notice(Some(start), "已导出备份。", true, reminder), None, "replaced meanwhile");
        assert_eq!(joined_notice(Some(start), start, false, reminder), None, "no longer on screen");
    }

    /// Finding 1 of review round 2: the 免打扰 hub's own order (`quiet_run` and `quiet_save`) over a real store on a
    /// folder. The list is empty in memory; the store accepts `[a.exe]` from the file (generation advanced, not yet
    /// drained); the action's save reads the generation, drains, merges `b.exe` and saves; a store opened again on
    /// the same folder reads both. The same schedule with the name already in the file answers Already and writes
    /// nothing.
    #[test]
    fn a_named_add_after_an_accepted_hand_edit_keeps_both_names_across_a_restart() {
        use ft_prefs_core::prefs::{self as p, ProgramName};
        struct StoreSide {
            store: crate::storage::Store,
            link: crate::live::PrefsLink,
            prefs: Prefs,
        }
        impl QuietSide for StoreSide {
            fn accepted(&mut self) -> Option<u64> {
                Some(self.store.accepted(Group::Preferences))
            }
            fn drain(&mut self) {
                if let Some(p) = self.link.take() {
                    self.prefs = p;
                }
            }
            fn merge_save(&mut self, edit: &settings::QuietEdit, seen: u64) -> Option<QuietSaved> {
                Some(quiet_save(&self.store, &mut self.prefs, edit, seen))
            }
        }
        let open = |dir: &std::path::Path| {
            let store = crate::storage::Store::open(dir).expect("a store");
            let links = crate::live::Links::new();
            store.connect(links.clone());
            let prefs = store.load_prefs();
            StoreSide { store, link: links.prefs.clone(), prefs }
        };
        let name = |n: &str| ProgramName::new(n).expect("a name");
        let listed = |prefs: &Prefs| prefs.no_summon.iter().map(|n| n.as_str().to_string()).collect::<Vec<_>>();
        for (hand, added, end, after) in [
            ("a.exe", "b.exe", QuietEnd::Applied, vec!["a.exe", "b.exe"]),
            ("a.exe", "A.EXE", QuietEnd::Already, vec!["a.exe"]),
        ] {
            let dir = std::env::temp_dir().join(format!("ft-pr6-quiet-{}-{added}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).expect("a folder");
            let mut side = open(&dir);
            assert!(listed(&side.prefs).is_empty());
            let mut edited = side.prefs.clone();
            edited.no_summon = edited.no_summon.with(name(hand)).0;
            let text = p::encode(&edited);
            std::fs::write(dir.join(p::FILE), &text).expect("the hand edit");
            side.store.checker().check(Group::Preferences).expect("accepted from the file");
            assert!(listed(&side.prefs).is_empty(), "accepted, not yet drained");
            assert_eq!(quiet_run(&mut side, &settings::QuietEdit::Add(name(added))), end);
            assert!(side.store.flush(Duration::from_secs(5)));
            assert_eq!(listed(&side.prefs), after);
            if end == QuietEnd::Already {
                assert_eq!(std::fs::read_to_string(dir.join(p::FILE)).expect("the file"), text, "nothing written");
            }
            drop(side);
            assert_eq!(listed(&open(&dir).prefs), after, "across a restart");
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    /// Finding 18 of review round 2: the hub's two answers that `typed` cannot give. A save the boundary refuses is
    /// Not saved; a Stale answer is drained and merged once more, and a second Stale is the answer (the page says
    /// 设置已被文件更改，请重试。).
    #[test]
    fn the_hub_says_not_saved_and_stale() {
        struct Scripted {
            answers: Vec<QuietSaved>,
            drains: u32,
            seen: Vec<u64>,
        }
        impl QuietSide for Scripted {
            fn accepted(&mut self) -> Option<u64> {
                Some(4)
            }
            fn drain(&mut self) {
                self.drains += 1;
            }
            fn merge_save(&mut self, _: &settings::QuietEdit, seen: u64) -> Option<QuietSaved> {
                self.seen.push(seen);
                Some(self.answers.remove(0))
            }
        }
        let edit = settings::QuietEdit::Fullscreen(false);
        let mut refused = Scripted { answers: vec![QuietSaved::Refused("boundary".into())], drains: 0, seen: vec![] };
        assert_eq!(quiet_run(&mut refused, &edit), QuietEnd::Refused);
        assert_eq!((refused.drains, refused.seen.as_slice()), (1, &[4][..]), "the generation read before the drain");
        let mut stale = Scripted { answers: vec![QuietSaved::Stale(5), QuietSaved::Stale(6)], drains: 0, seen: vec![] };
        assert_eq!(quiet_run(&mut stale, &edit), QuietEnd::Stale);
        assert_eq!((stale.drains, stale.seen.as_slice()), (3, &[4, 5][..]), "merged once more under the fresh generation");
        let mut once = Scripted { answers: vec![QuietSaved::Stale(5), QuietSaved::Saved], drains: 0, seen: vec![] };
        assert_eq!(quiet_run(&mut once, &edit), QuietEnd::Applied);
    }

    /// Finding 9 of review round 2 and finding 1 of round 3: a WM_GUARD dispatched by a nested loop while the app state
    /// and the guard are both borrowed is dropped without a second borrow of either (no panic). Only the handler's own
    /// notification is used (no second one by hand): the log has its line, and once the borrows end the next borrow
    /// of the guard leaves exactly one WM_GUARD in the queue, although a request was pending (it is not cancelled).
    /// TARGET is never set here, so the post goes to this thread's queue: PostMessage with hWnd NULL "behaves like a
    /// call to PostThreadMessage with the dwThreadId parameter set to the identifier of the current thread"
    /// (postmessage.txt:40-41); the queue is made first as postthreadmessagew.txt:53-57 says, and only thread messages
    /// are read back (hWnd -1, peekmessagew.txt:39).
    #[test]
    fn a_nested_guard_message_with_both_borrows_held_does_not_panic() {
        use windows::Win32::UI::WindowsAndMessaging::{PeekMessageW, MSG, PM_NOREMOVE, PM_REMOVE, WM_USER};
        let dir = std::env::temp_dir().join(format!("ft-pr6-nested-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp folder");
        open_log(&dir);
        let mut msg = MSG::default();
        let thread_only = Some(HWND(-1isize as *mut core::ffi::c_void));
        // SAFETY: plain queue calls on this thread.
        unsafe {
            let _ = PeekMessageW(&mut msg, None, WM_USER, WM_USER, PM_NOREMOVE);
            while PeekMessageW(&mut msg, thread_only, crate::guard::WM_GUARD, crate::guard::WM_GUARD, PM_REMOVE).as_bool() {}
        }
        crate::guard::GUARD.with(|g| assert!(g.borrow_mut().request()));
        APP.with(|app| {
            let _app = app.borrow_mut();
            crate::guard::GUARD.with(|g| {
                let _guard = g.borrow_mut();
                guard_run("event");
            });
        });
        assert!(crate::guard::GUARD.with(|g| g.borrow().pending()), "the drop cancelled nothing");
        crate::guard::request();
        let mut posted = 0;
        // SAFETY: as above.
        unsafe {
            while PeekMessageW(&mut msg, thread_only, crate::guard::WM_GUARD, crate::guard::WM_GUARD, PM_REMOVE).as_bool() {
                posted += 1;
            }
        }
        assert_eq!(posted, 1, "the handler's own notification makes the next borrow ask again, once");
        flush_log(std::time::Duration::from_secs(5));
        let text = std::fs::read_to_string(dir.join("launcher.log")).unwrap_or_default();
        assert!(text.contains("guard: event: not evaluated (state in use)"), "the handler's line: {text}");
    }

    /// Finding 8 of review round 3, the action's side: an unreadable hosted app's file is `Unsupported` like an app
    /// not found; an unreadable plain program is `Refused` while the window lives and `NoWindow` once it is gone.
    #[test]
    fn a_hosted_app_whose_file_cannot_be_read_gets_the_unsupported_notice() {
        use ft_prefs_core::dnd::{listed, Hosted, Program};
        assert_eq!(lookup_outcome(listed(&Hosted::App(Program::Unreadable)), || panic!("not asked")), Err(Failure::Unsupported));
        assert_eq!(lookup_outcome(listed(&Hosted::NotFound), || panic!("not asked")), Err(Failure::Unsupported));
        assert_eq!(lookup_outcome(listed(&Hosted::Plain(Program::Unreadable)), || false), Err(Failure::Refused));
        assert_eq!(lookup_outcome(listed(&Hosted::Plain(Program::Unreadable)), || true), Err(Failure::NoWindow));
        assert_eq!(lookup_outcome(listed(&Hosted::App(Program::Name("Calc.exe".into()))), || panic!("not asked")), Ok("Calc.exe".into()));
    }

    /// Finding 11 of review round 3: no origin at the action's boundary (`None`, as `origin_of` gives when the window in
    /// front was ours or there was none) is `NoWindow` before anything is read or saved.
    #[test]
    fn the_named_action_with_no_origin_is_no_window() {
        assert!(matches!(no_summon_add(None), ActionOutcome::Failed(Failure::NoWindow)));
    }

    /// R15 (S9): the echo of a page change goes through the production filter. A fake store has the guarded save
    /// pending; a hand edit is accepted after it and before the echo, which removes the pending save and puts the
    /// edit in effect (storage.rs 479-497). The echo then queues nothing again, the edit survives, and every other
    /// effect runs.
    #[test]
    fn the_echo_of_a_page_change_saves_nothing_over_a_later_hand_edit() {
        struct Store {
            pending: Option<&'static str>,
            in_effect: &'static str,
            queued: u32,
        }
        let mut store = Store { pending: Some("page"), in_effect: "page", queued: 1 };
        // The watcher accepts the hand edit.
        store.pending = None;
        store.in_effect = "hand edit";
        let echo = vec![Effect::RegisterHotkey(Hotkey::DEFAULT), Effect::SaveSettings, Effect::Redraw];
        let mut ran = vec![];
        for e in without_save(echo) {
            match e {
                Effect::SaveSettings => {
                    store.pending = Some("page");
                    store.queued += 1;
                }
                Effect::RegisterHotkey(_) => ran.push("register"),
                Effect::Redraw => ran.push("redraw"),
                _ => ran.push("other"),
            }
        }
        assert_eq!(store.pending, None, "nothing queued over the hand edit");
        assert_eq!(store.queued, 1);
        assert_eq!(store.in_effect, "hand edit");
        assert_eq!(ran, ["register", "redraw"], "every other effect runs, in order");
    }

    /// The hub's side without a window (N2): each drain may change a row by hand (`adopt`'s `Held`, which moves
    /// `edits`) and may change the slot's stored value; each `change` answers from a script and records the
    /// generation it was given.
    struct FakeHub {
        edits: u64,
        stored: Hotkey,
        /// For each drain in turn: whether a row changed by hand in it, and the slot's stored value after it.
        drains: Vec<(bool, Hotkey)>,
        answers: Vec<table::Outcome>,
        drained: u32,
        changes: Vec<u64>,
    }

    impl FakeHub {
        fn new(drains: Vec<(bool, Hotkey)>, answers: Vec<table::Outcome>) -> FakeHub {
            FakeHub { edits: 7, stored: OLD, drains, answers, drained: 0, changes: vec![] }
        }
    }

    impl HubSide for FakeHub {
        fn edits(&self) -> u64 {
            self.edits
        }
        fn drain(&mut self) {
            let (edited, stored) = self.drains.remove(0);
            if edited {
                self.edits += 1;
            }
            self.stored = stored;
            self.drained += 1;
        }
        fn stored(&self) -> Option<Hotkey> {
            Some(self.stored)
        }
        fn change(&mut self, seen: u64) -> Option<table::Outcome> {
            self.changes.push(seen);
            Some(self.answers.remove(0))
        }
    }

    const OLD: Hotkey = Hotkey { ctrl: true, alt: true, shift: false, win: false, virtual_key: 0x4B };
    const OTHER: Hotkey = Hotkey { ctrl: true, alt: true, shift: false, win: false, virtual_key: 0x4C };
    const STALE: table::Outcome = table::Outcome::Refused(table::Refusal::NotSaved(table::SaveRefused::Stale { now: 12 }));

    fn changed() -> table::Outcome {
        table::Outcome::Changed { released: None, id: HotkeyId::from_message(3).expect("an id"), retried: None }
    }

    /// N2: a row changed by hand in the first drain drops a Record before anything is changed, whichever row it was
    /// (the count does not say which, and the hub needs no more); a 恢复默认 goes on to the table.
    #[test]
    fn n2_a_hand_edit_in_the_first_drain_drops_a_record() {
        // The other row edited: the slot's stored value is as the page showed it.
        let mut hub = FakeHub::new(vec![(true, OLD)], vec![]);
        assert_eq!(hub_run(&mut hub, true, OLD, 5), Some(HubEnd::Dropped));
        assert!(hub.changes.is_empty(), "nothing saved, registered or armed");
        // The slot's own row edited.
        let mut hub = FakeHub::new(vec![(true, OTHER)], vec![]);
        assert_eq!(hub_run(&mut hub, true, OLD, 5), Some(HubEnd::Dropped));
        assert!(hub.changes.is_empty());
        // 恢复默认 is not dropped: the table decides against `base`.
        let mut hub = FakeHub::new(vec![(true, OTHER)], vec![table::Outcome::Refused(table::Refusal::FileChanged)]);
        assert_eq!(hub_run(&mut hub, false, OLD, 5), Some(HubEnd::Outcome(table::Outcome::Refused(table::Refusal::FileChanged))));
        assert_eq!(hub.changes, [5]);
    }

    /// N2: a row changed by hand in the retry's drain drops a Record after the first Stale; a 恢复默认 is retried if
    /// its slot still stores `base`.
    #[test]
    fn n2_a_hand_edit_in_the_retry_drain_drops_a_record() {
        let mut hub = FakeHub::new(vec![(false, OLD), (true, OLD)], vec![STALE]);
        assert_eq!(hub_run(&mut hub, true, OLD, 5), Some(HubEnd::Dropped));
        assert_eq!(hub.changes, [5], "only the first change ran");
        assert_eq!(hub.drained, 2);
        let mut hub = FakeHub::new(vec![(false, OLD), (true, OLD)], vec![STALE, changed()]);
        assert_eq!(hub_run(&mut hub, false, OLD, 5), Some(HubEnd::Outcome(changed())));
        assert_eq!(hub.changes, [5, 12]);
    }

    /// N2: a drain that changes no row (an unrelated edit, or `adopt`'s `Same`) leaves a Record going.
    #[test]
    fn n2_an_edit_that_changes_no_row_keeps_the_record() {
        let mut hub = FakeHub::new(vec![(false, OLD)], vec![changed()]);
        assert_eq!(hub_run(&mut hub, true, OLD, 5), Some(HubEnd::Outcome(changed())));
        assert_eq!(hub.changes, [5]);
        assert_eq!(hub.drained, 1);
    }

    /// N2: Stale once, then saved: the retry runs under the fresh generation the Stale carried, after a drain.
    #[test]
    fn n2_stale_once_then_saved() {
        let mut hub = FakeHub::new(vec![(false, OLD), (false, OLD)], vec![STALE, changed()]);
        assert_eq!(hub_run(&mut hub, true, OLD, 5), Some(HubEnd::Outcome(changed())));
        assert_eq!(hub.changes, [5, 12]);
        assert_eq!(hub.drained, 2);
        // The slot changed in the retry's drain with no row counted (as the store saw it): the file-changed answer,
        // and no second change.
        let mut hub = FakeHub::new(vec![(false, OLD), (false, OTHER)], vec![STALE]);
        assert_eq!(hub_run(&mut hub, false, OLD, 5), Some(HubEnd::Outcome(table::Outcome::Refused(table::Refusal::FileChanged))));
        assert_eq!(hub.changes, [5]);
    }

    /// N2: Stale twice: the second Stale is the answer (the file-changed text), with no third try.
    #[test]
    fn n2_stale_twice() {
        let mut hub = FakeHub::new(vec![(false, OLD), (false, OLD)], vec![STALE, STALE]);
        assert_eq!(hub_run(&mut hub, true, OLD, 5), Some(HubEnd::Outcome(STALE)));
        assert_eq!(hub.changes, [5, 12]);
        assert_eq!(hub.drained, 2);
        let table::Outcome::Refused(r) = STALE else { unreachable!() };
        assert_eq!(settings::hotkeys::refusal_text(r, "Ctrl+Alt+K"), settings::general::text::FILE_CHANGED);
    }

    /// N1 (a): a checked press goes to the recorder only while a field records and no nested loop of ours runs.
    #[test]
    fn n1_a_press_goes_to_the_recorder_only_outside_a_nested_loop() {
        assert_eq!(press_goes_to(true, false), PressTo::Recorder);
        assert_eq!(press_goes_to(true, true), PressTo::Summon);
        assert_eq!(press_goes_to(false, false), PressTo::Summon);
        assert_eq!(press_goes_to(false, true), PressTo::Summon);
    }

    /// N1 (b): a click on a notice with the entry opens 快捷键 unless a nested loop of ours runs or the colour dialog
    /// is open; a notice without the entry does nothing more in any case.
    #[test]
    fn n1_a_notice_click_opens_nothing_inside_a_dialog() {
        for nested in [false, true] {
            for dialog in [false, true] {
                assert_eq!(notice_click(false, nested, dialog), NoticeClick::Nothing, "no entry, nested {nested}, dialog {dialog}");
                let want = if nested || dialog { NoticeClick::Blocked } else { NoticeClick::Open };
                assert_eq!(notice_click(true, nested, dialog), want, "entry, nested {nested}, dialog {dialog}");
            }
        }
    }

    #[test]
    fn fix1_a_release_that_failed_is_not_said_to_be_released() {
        let id = |n: i32| HotkeyId::from_message(n).expect("an id");
        let failed = [table::Failed { id: id(1), error: ft_prefs_core::table::RegisterError { code: 5 } }];
        assert_eq!(changed_line(HotkeySlot::Summon, "F13", id(3), Some(id(1)), &failed), "hotkeys: summon F13 held as id 3");
        assert_eq!(changed_line(HotkeySlot::Summon, "F13", id(3), Some(id(1)), &[]), "hotkeys: summon F13 held as id 3, id 1 released");
        assert_eq!(changed_line(HotkeySlot::History, "F14", id(4), None, &[]), "hotkeys: history F14 held as id 4, nothing released");
    }

    /// D9's settling step as it finds things in the ordinary case: the latest deactivation of the launcher, still
    /// shown with no summon since, the settings window in front, nothing modal open.
    fn settle(edit: impl FnOnce(&mut SettleNow)) -> bool {
        let p = Settling { id: 7, mode: Mode::Launcher, showings: 3 };
        let mut n = SettleNow { arrived: 7, pending: Some(p), shown: Some(Mode::Launcher), showings: 3, ours_in_front: false, modal: false };
        edit(&mut n);
        settle_hides(n)
    }

    #[test]
    fn d9_the_settling_step_hides_once_the_settings_window_has_the_activation() {
        assert!(settle(|_| {}));
        assert!(settle(|n| {
            n.pending = Some(Settling { id: 7, mode: Mode::History, showings: 3 });
            n.shown = Some(Mode::History);
        }));
    }

    #[test]
    fn d9_the_settling_step_leaves_a_window_shown_again_or_taken_back() {
        // A new summon since, in either mode, even one that did not take the foreground.
        assert!(!settle(|n| n.showings = 4));
        // The input window took the foreground or the activation back (a quick switch back).
        assert!(!settle(|n| n.ours_in_front = true));
        // A menu, prompt or dialog of the launcher opened meanwhile.
        assert!(!settle(|n| n.modal = true));
    }

    #[test]
    fn d9_the_settling_step_acts_on_no_state_that_is_gone() {
        // Hidden for another reason (an action's hide, Esc), or the app state gone while quitting.
        assert!(!settle(|n| n.shown = None));
        // The mode switched between the launcher and the history.
        assert!(!settle(|n| n.shown = Some(Mode::History)));
        // Settled already, or the input window was activated again.
        assert!(!settle(|n| n.pending = None));
        // An earlier deactivation's message: only the latest acts, and several pending are harmless.
        assert!(!settle(|n| n.arrived = 6));
    }

    /// What the action thread asked for, in order.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Asked {
        Flush,
        Power(Power),
    }

    /// A system that records what it is asked and does nothing.
    struct Ledger(Arc<Mutex<Vec<Asked>>>);

    impl System for Ledger {
        fn home(&self) -> Option<String> {
            None
        }
        fn variable(&self, _: &str) -> Option<String> {
            None
        }
        fn kind(&self, _: &std::path::Path) -> Option<ft_actions_win::Kind> {
            None
        }
        fn open_address(&self, _: &str) -> ActionOutcome {
            ActionOutcome::Done
        }
        fn open_folder(&self, _: &std::path::Path) -> ActionOutcome {
            ActionOutcome::Done
        }
        fn select_in_folder(&self, _: &std::path::Path) -> ActionOutcome {
            ActionOutcome::Done
        }
        fn select_in_explorer(&self, _: &std::path::Path) -> ActionOutcome {
            ActionOutcome::Done
        }
        fn power(&self, p: Power) -> ActionOutcome {
            self.0.lock().unwrap().push(Asked::Power(p));
            ActionOutcome::Done
        }
    }

    /// Runs `n` with a flush that answers `written`, and what was asked, in order.
    fn run_logged(n: Named, written: bool) -> (ActionOutcome, Vec<Asked>) {
        let asked = Arc::new(Mutex::new(Vec::new()));
        let system = Ledger(asked.clone());
        let outcome = run_action(&Action::Named(n), &system, || {
            asked.lock().unwrap().push(Asked::Flush);
            written
        });
        let asked = asked.lock().unwrap().clone();
        (outcome, asked)
    }

    /// Review note: sign out, restart and shut down put the data on disk before the power request; lock and sleep
    /// do not wait for it.
    #[test]
    fn a_session_ending_action_flushes_before_it_asks_for_power() {
        for (n, p) in [(Named::SignOut, Power::SignOut), (Named::Restart, Power::Restart), (Named::ShutDown, Power::ShutDown)] {
            assert_eq!(run_logged(n, true), (ActionOutcome::Done, vec![Asked::Flush, Asked::Power(p)]), "{n:?}");
        }
        for (n, p) in [(Named::Lock, Power::Lock), (Named::Sleep, Power::Sleep)] {
            assert_eq!(run_logged(n, true), (ActionOutcome::Done, vec![Asked::Power(p)]), "{n:?}");
        }
    }

    /// Review note: a flush that fails, in time or at all, stops the action before any power request.
    #[test]
    fn a_failed_flush_asks_for_no_power() {
        for n in [Named::SignOut, Named::Restart, Named::ShutDown] {
            assert_eq!(run_logged(n, false), (ActionOutcome::Failed(Failure::Unsaved), vec![Asked::Flush]), "{n:?}");
        }
    }

    /// Review B2: a step is reported shown only after a frame that drew it was drawn whole and composed, and only
    /// once; a failed frame reports nothing, so the step stays unshown and cannot be chosen.
    #[test]
    fn only_a_drawn_frame_reports_the_step_shown() {
        assert_eq!(step_to_report(Some(4), true, true, None), Some(4), "drawn and composed");
        assert_eq!(step_to_report(Some(4), true, true, Some(3)), Some(4), "an earlier step was reported");
        assert_eq!(step_to_report(Some(4), false, true, None), None, "the frame failed");
        assert_eq!(step_to_report(Some(4), true, false, None), None, "not composed");
        assert_eq!(step_to_report(Some(4), true, true, Some(4)), None, "reported already");
        assert_eq!(step_to_report(None, true, true, None), None, "no step drawn");
    }

    /// The step's lines come from the one rule that decides whether it fits.
    #[test]
    fn the_step_draws_the_lines_the_room_rule_counts() {
        assert_eq!((CONFIRM_LINES, CANCEL_LINE, PROCEED_LINE), (3, 1, 2));
    }

    #[test]
    fn the_no_room_notice_names_the_action() {
        for n in [Named::SignOut, Named::Restart, Named::ShutDown, Named::ClearUsageHistory] {
            let text = notice_text(&Notice::NoRoomToConfirm(n));
            assert!(text.contains(&format!("「{}」", n.row().display)) && text.contains("没有执行"), "{text}");
        }
    }

    /// Amendment 4's guards, one at a time: each alone keeps the focus where it is.
    #[test]
    fn a_failed_action_gives_the_focus_back_only_when_every_guard_holds() {
        assert!(gives_focus_back(3, 3, true, true), "nothing shown since, hidden, the window exists");
        assert!(!gives_focus_back(3, 4, true, true), "the surface was shown since");
        assert!(!gives_focus_back(3, 3, false, true), "the surface shows now");
        assert!(!gives_focus_back(3, 3, true, false), "the window is gone");
    }

    /// 04-preferences' 7.3: a late failure gives nothing back when the user went to the settings window after the
    /// action started; when the settings window was the summon's own window, or is not in front, today's rule holds.
    #[test]
    fn a_late_failure_keeps_the_foreground_on_the_settings_window() {
        assert!(keeps_front(true, false), "settings in front, not the origin");
        assert!(!keeps_front(true, true), "settings was the origin: giving back changes nothing");
        assert!(!keeps_front(false, false), "another window in front: today's rule");
        assert!(!keeps_front(false, true));
    }

    /// Finding 3: a showing of the history counts as one of the launcher does, so an action that started before
    /// either gives no focus back once it has hidden again. Hiding and the hotkey count for nothing.
    #[test]
    fn every_showing_of_the_surface_counts_in_either_mode() {
        for mode in [Mode::Launcher, Mode::History] {
            assert!(is_showing(&surface::Event::Shown { mode, foreground: Foreground::None }), "{mode:?} shown");
            assert!(!is_showing(&surface::Event::Hidden { mode, restore: true }), "{mode:?} hidden");
            assert!(!is_showing(&surface::Event::Hotkey { mode, focused: false, allowed: true }), "{mode:?} hotkey");
            assert!(!is_showing(&surface::Event::Summon { mode }), "{mode:?} summon");
        }
        assert!(!is_showing(&surface::Event::StepEnded));
    }

    /// C1 and C2: a command hotkey's tool takes its press's window and its no-window value; only an ordinary Enter
    /// takes the surface's origin, with the launcher in front.
    #[test]
    fn a_command_hotkey_tool_acts_on_its_press_and_enter_on_the_surface_origin() {
        let (a, launcher, settings) = (HWND(0x10 as _), HWND(0x20 as _), HWND(0x30 as _));
        // Summoned from A, then the hotkey with the input window in front: no outside window, never A.
        let t = tool_target(Some(Press { front: launcher, origin: None }), Some(a), launcher);
        assert_eq!(t, ToolTarget { origin: None, front: launcher });
        // Hidden, B in front: B, and B must still be in front for the tool to start.
        let b = HWND(0x40 as _);
        assert_eq!(tool_target(Some(Press { front: b, origin: Some(b) }), None, launcher), ToolTarget { origin: Some(b), front: b });
        assert_eq!(tool_target(Some(Press { front: b, origin: Some(b) }), Some(a), launcher), ToolTarget { origin: Some(b), front: b });
        // Our own settings window in front, built as the press builds it: D9 counts it as another window, so the tool
        // acts on it, as an ordinary Enter after a summon from it does.
        let press = press_at(Foreground::Other(settings));
        assert_eq!(tool_target(Some(press), Some(a), launcher), ToolTarget { origin: Some(settings), front: settings });
        // An ordinary Enter: the surface's origin, the launcher in front.
        assert_eq!(tool_target(None, Some(a), launcher), ToolTarget { origin: Some(a), front: launcher });
        assert_eq!(tool_target(None, None, launcher), ToolTarget { origin: None, front: launcher });
    }

    /// C1 restated: for every kind of window in front, the press's origin is the one a summon from hidden takes from
    /// it. Each window is given as [`foreground`] classifies it: `counts_as_ours` is false for the settings window
    /// once it is up (D9) and true for every other window of the process.
    #[test]
    fn a_press_takes_the_origin_an_ordinary_summon_from_the_same_window_has() {
        let (outside, launcher, settings, overlay, dialog) = (HWND(0x10 as _), HWND(0x20 as _), HWND(0x30 as _), HWND(0x40 as _), HWND(0x50 as _));
        let cases = [
            ("an outside window", Foreground::Other(outside)),
            ("the desktop or none", Foreground::None),
            ("the input window", Foreground::Ours(launcher)),
            ("the settings window", Foreground::Other(settings)),
            // The history shows in the input window's own window.
            ("the history window", Foreground::Ours(launcher)),
            ("the picker overlay", Foreground::Ours(overlay)),
            ("a dialog of ours", Foreground::Ours(dialog)),
        ];
        for (what, fg) in cases {
            for mode in [Mode::Launcher, Mode::History] {
                let mut s: Surface<HWND> = Surface::new();
                s.handle(surface::Event::Shown { mode, foreground: fg });
                assert_eq!(press_at(fg).origin, s.origin(), "{what}, summoned as {mode:?}");
            }
            let front = match fg {
                Foreground::None => HWND::default(),
                Foreground::Ours(w) | Foreground::Other(w) => w,
            };
            assert_eq!(press_at(fg).front, front, "{what}: the window in front is the one to check");
        }
    }

    /// C3: a press while any confirm step shows or while the picker is live starts nothing.
    #[test]
    fn a_press_during_a_confirm_step_or_a_live_picker_is_dropped() {
        assert_eq!(press_dropped(false, false), None);
        assert_eq!(press_dropped(true, false), Some("a confirm step shows"));
        assert_eq!(press_dropped(false, true), Some("the picker is live"));
        assert_eq!(press_dropped(true, true), Some("a confirm step shows"));
    }

    /// Every way a named action can fail has its own notice, naming the action.
    #[test]
    fn every_named_failure_has_a_notice() {
        use ft_actions_core::registry::NAMED;
        for r in NAMED.iter() {
            let texts: Vec<String> =
                [Failure::Unsupported, Failure::Unsaved, Failure::DevelopmentBuild, Failure::Refused].iter().map(|f| action_failed_text(&Action::Named(r.action), *f)).collect();
            for t in &texts {
                assert!(t.contains(r.display.s()), "{t}");
            }
            let mut unique = texts.clone();
            unique.sort();
            unique.dedup();
            assert_eq!(unique.len(), texts.len(), "{texts:?}");
            assert_eq!(action_failed_text(&Action::Named(r.action), Failure::Missing), texts[3], "missing reads as refused");
        }
    }

    /// 03's REQ-307 for the tools: each failure of its own has its own text, naming the tool, and the colour's
    /// notice holds the value picked.
    #[test]
    fn each_tool_failure_has_its_own_text() {
        let cases = [
            (Named::Screenshot, Failure::NotInstalled),
            (Named::Screenshot, Failure::Disabled),
            (Named::WindowInfo, Failure::NoWindow),
            (Named::WindowInfo, Failure::NoFocus),
            (Named::Notes, Failure::NoFocus),
            (Named::NewNote, Failure::NoFocus),
            (Named::ColorPicker, Failure::Unsupported),
            (Named::ColorPicker, Failure::NoFocus),
            (Named::ColorPicker, Failure::ClipboardBusy),
            (Named::ColorPicker, Failure::ClipboardEmptied),
            (Named::ColorPicker, Failure::ClipboardLate),
            (Named::ColorPicker, Failure::TooLate),
        ];
        let texts: Vec<String> = cases.iter().map(|(n, f)| action_failed_text(&Action::Named(*n), *f)).collect();
        let refused: Vec<String> = cases.iter().map(|(n, _)| action_failed_text(&Action::Named(*n), Failure::Refused)).collect();
        for (((n, f), t), r) in cases.iter().zip(&texts).zip(&refused) {
            assert_ne!(t, r, "{n:?} {f:?} has a text of its own");
        }
        let mut unique = texts.clone();
        unique.sort();
        unique.dedup();
        assert_eq!(unique.len(), texts.len(), "{texts:?}");
        for (t, n) in texts.iter().zip(cases.iter().map(|(n, _)| n)) {
            let named = match n {
                Named::Screenshot => "截图",
                Named::WindowInfo => "窗口信息",
                _ => "颜色值",
            };
            assert!(t.contains(named) || t.contains(n.row().display.s()), "{t}");
        }
        assert_eq!(notice_text(&Notice::ColorCopied(Rgb(0x1E, 0x90, 0xFF))), "已复制颜色值 #1E90FF");
    }

    /// The confirm step says what will happen for each of the four that ask, and draws Cancel, then the action.
    #[test]
    fn the_confirm_step_names_what_will_happen() {
        use ft_actions_core::registry::NAMED;
        for r in NAMED.iter().filter(|r| r.confirm) {
            let prompt = confirm_prompt(r.action);
            assert!(prompt.starts_with(r.display.s()), "{prompt}");
            for (choice, selected) in [(Choice::Cancel, [true, false]), (Choice::Proceed, [false, true])] {
                let lines = confirm_scene(Confirm { action: r.action, choice });
                assert_eq!(lines.len(), CONFIRM_LINES);
                assert_eq!(lines[0], SceneLine::Status(prompt.to_string()));
                let SceneLine::Action { selected: cancel, name, .. } = &lines[CANCEL_LINE] else { panic!("{lines:?}") };
                assert_eq!((name.text.as_str(), *cancel), ("取消", selected[0]));
                let SceneLine::Action { selected: proceed, name, .. } = &lines[PROCEED_LINE] else { panic!("{lines:?}") };
                assert_eq!((name.text.as_str(), *proceed), (r.display.s(), selected[1]));
            }
        }
    }

    /// A named row found by another lookup name shows that name under it, marked; found by its own name, its English
    /// name, unmarked.
    #[test]
    fn a_named_row_shows_the_name_it_was_found_by() {
        let row = |matched: Option<&str>, highlights: Vec<u32>| ActionRow {
            action: Action::Named(Named::Restart),
            section: Section::Results,
            highlights,
            matched: matched.map(Into::into),
        };
        let (name, second, glyph) = action_text(&row(Some("Reboot"), vec![0, 1]));
        assert_eq!((name.text.as_str(), name.marks.as_slice()), ("重启", &[][..]));
        assert_eq!((second.text.as_str(), second.marks.as_slice()), ("Reboot", &[0, 1][..]));
        assert_eq!(glyph, named_glyph(Named::Restart));
        let (name, second, _) = action_text(&row(None, vec![0]));
        assert_eq!((name.text.as_str(), name.marks.as_slice()), ("重启", &[0][..]));
        assert_eq!((second.text.as_str(), second.marks.as_slice()), ("Restart", &[][..]));
    }

    #[test]
    fn branded_action_labels_keep_their_highlights() {
        for (action, term, count, line, offset) in
            [(Named::Settings, "设置", 2, 0, 11), (Named::Settings, "Settings", 7, 1, 11), (Named::Quit, "退出", 2, 0, 0), (Named::Quit, "quit", 4, 1, 0)]
        {
            let row = ActionRow { action: Action::Named(action), section: Section::Results, matched: Some(term.into()), highlights: (0..count).collect() };
            let (name, second, _) = action_text(&row);
            assert_eq!(name.text, action.row().display);
            assert_eq!(second.text, action.row().english());
            let lines = [name, second];
            assert_eq!(lines[line].marks, (offset..offset + count).collect::<Vec<_>>());
            assert!(lines[1 - line].marks.is_empty());
            for l in lines {
                assert!(l.marks.iter().all(|&i| (i as usize) < l.text.chars().count()));
            }
        }
    }

    /// A renamed built-in found by its original name: the marks sit on that name inside the shown label.
    #[test]
    fn a_renamed_action_marks_the_matched_name_in_its_shown_label() {
        let (mut s, _) = shown_session();
        s.replace_extensions([], Some(ft_common::lang::Text::new("系统截图工具", "Windows' screenshot tool")));
        let original = Named::Screenshot.row().display.s();
        let count = original.chars().count() as u32;
        let row = ActionRow { action: Action::Named(Named::Screenshot), section: Section::Results, matched: Some(original.into()), highlights: (0..count).collect() };
        let (name, _, _) = displayed_action(&s, &row);
        assert_eq!(name.text, "系统截图工具");
        let marked: String = name.marks.iter().map(|&i| name.text.chars().nth(i as usize).unwrap()).collect();
        assert!(name.marks.is_empty() || marked == original, "marks {:?} spell {marked:?} in {:?}", name.marks, name.text);
    }

    /// A configured engine's name is the user's text too: the failure notice clips it as it clips an address.
    #[test]
    fn a_web_search_failure_clips_the_engine_name() {
        use ft_actions_core::content::Context;
        use ft_actions_core::offer::{offer, Offer};
        let search = |name: &str| {
            let json = format!(r#"{{ "v": 1, "data": {{ "engines": [ {{ "name": "{name}", "template": "https://example.com/?q={{q}}", "enabled": true }} ] }} }}"#);
            let settings = ft_actions_core::settings::decode(&json).expect("valid settings");
            let Offer::Query { after, .. } = offer(&Context { attached: None, typed: "abc", window: None }, &settings) else { panic!("a query") };
            Action::Content(after.into_iter().next().expect("one web search"))
        };
        assert_eq!(action_failed_text(&search("必应"), Failure::Refused), "无法打开「用必应搜索」：系统没有可用的默认浏览器，或拒绝了打开。");
        let text = action_failed_text(&search(&"长".repeat(100)), Failure::Refused);
        let quoted = text.split(['「', '」']).nth(1).expect("a quoted name");
        assert_eq!(quoted.chars().count(), 61, "60 characters and the ellipsis: {text}");
        assert!(quoted.starts_with("用长长") && quoted.ends_with("长…"), "{text}");
    }

    /// A shown session, as at a summon, and two settings changes, each of which a shown window would be redrawn for.
    fn shown_session() -> (Session, Vec<Event>) {
        use ft_launcher_core::catalog::{CatalogBuilder, ScanOutcome, SOURCES};
        use ft_launcher_core::placement::{Dpi, MonitorInfo, RectPx};
        let b = RectPx { left: 0, top: 0, right: 1920, bottom: 1080 };
        let monitors = vec![MonitorInfo { primary: true, bounds: b, work: RectPx { bottom: 1032, ..b }, dpi: Dpi(96) }];
        let mut s = Session::with_actions(Default::default(), Default::default(), monitors, ActionSettings::default());
        let mut catalog = CatalogBuilder::new();
        for src in SOURCES {
            catalog.apply(src, ScanOutcome::Ok(Vec::new()));
        }
        s.handle(1, Event::CatalogReady(Arc::new(catalog.build())));
        s.handle(2, Event::Hotkey { focused: false, at: PlaceInput { pointer_monitor: 0, foreground_monitor: 0 } });
        let changed = |limit: u16, show_recents: bool| {
            let mut settings = s.settings().clone();
            settings.recents_limit = limit;
            settings.show_recents = show_recents;
            Event::SettingsChanged(settings)
        };
        let events = vec![changed(3, !s.settings().show_recents), changed(4, s.settings().show_recents)];
        (s, events)
    }

    /// The input box as the effects leave it: each effect's text for the box ([`box_text_for`]), in order.
    fn boxed(shown: &mut String, effects: &[Effect], panel_open: bool) {
        for e in effects {
            if let Some(text) = box_text_for(e, panel_open) {
                *shown = text.to_string();
            }
        }
    }

    /// The step of 关机's command hotkey, which asks first.
    fn shut_down_hotkey() -> Event {
        let hotkey = ft_launcher_core::settings::Hotkey { ctrl: true, alt: true, shift: true, win: false, virtual_key: 0x75 };
        let at = PlaceInput { pointer_monitor: 0, foreground_monitor: 0 };
        Event::CommandHotkey { key: ft_launcher_core::catalog::EntryKey::for_named(ft_actions_core::registry::Named::ShutDown), hotkey, at }
    }

    /// One event with a panel perhaps open, as `dispatch` carries it to the box: the step's cover, then the effects.
    fn told(s: &mut Session, p: &plugins::Plugins, kept: &mut Option<String>, shown: &mut String, now: u64, event: Event) -> Vec<Effect> {
        let effects = s.handle(now, event);
        if let Some(text) = cover_panel(kept, p.is_open(), s.confirm().is_some(), || shown.clone()) {
            *shown = text;
        }
        boxed(shown, &effects, p.is_open());
        effects
    }

    /// A command hotkey whose action asks first, pressed while a plug-in's panel is open: the step takes the window and
    /// the box shows empty (D8); the panel stays open under it, and a cancel gives the box the plug-in's input back,
    /// not the session's query, whether Esc, typing or a summon cancels it. A panel that closes under the step leaves
    /// the query to come back.
    #[test]
    fn a_confirm_step_over_an_open_panel_keeps_the_panel() {
        let at = PlaceInput { pointer_monitor: 0, foreground_monitor: 0 };
        for cancel in [Event::Key { key: Key::Escape, composing: false }, Event::TextChanged("x".into()), Event::Hotkey { focused: false, at }] {
            let (mut s, _) = shown_session();
            let (mut kept, mut shown) = (None, "mock 你好".to_string());
            let mut p = plugins::Plugins::new(Box::new(plugins::mock::MockRuntime::new()), Arc::new(|| {}));
            told(&mut s, &p, &mut kept, &mut shown, 3, Event::TextChanged("mock 你好".into()));
            assert!(p.open_row(0, s.text()).is_some());
            shown = "xyz".to_string();
            told(&mut s, &p, &mut kept, &mut shown, 4, shut_down_hotkey());
            assert!(s.confirm().is_some(), "关机 asks first");
            assert_eq!(shown, "", "the box shows empty while the step shows");
            assert!(p.is_open(), "the panel goes on under it");
            if let Event::TextChanged(text) = &cancel {
                shown.clone_from(text);
            }
            told(&mut s, &p, &mut kept, &mut shown, 5, cancel);
            assert!(s.confirm().is_none(), "cancelled");
            assert_eq!(shown, "xyz", "the plug-in's input back in the box");
            assert_eq!(s.text(), "mock 你好", "the session keeps its query");
            told(&mut s, &p, &mut kept, &mut shown, 6, shut_down_hotkey());
            p.close();
            told(&mut s, &p, &mut kept, &mut shown, 7, Event::Key { key: Key::Escape, composing: false });
            assert_eq!((shown.as_str(), kept), ("mock 你好", None), "no panel to come back to");
        }
    }

    /// The hotkey hides the window over an open panel and shows it again, also after the time the box's text is kept
    /// for, and a step shown from hidden in between hides again: the panel stays open and the box keeps the plug-in's
    /// input throughout.
    #[test]
    fn a_hide_keeps_the_panel_and_its_input() {
        let (mut s, _) = shown_session();
        let (mut kept, mut shown) = (None, "mock".to_string());
        let mut p = plugins::Plugins::new(Box::new(plugins::mock::MockRuntime::new()), Arc::new(|| {}));
        told(&mut s, &p, &mut kept, &mut shown, 3, Event::TextChanged("mock".into()));
        assert!(p.open_row(0, s.text()).is_some());
        shown = "xyz".to_string();
        let at = PlaceInput { pointer_monitor: 0, foreground_monitor: 0 };
        let hide = told(&mut s, &p, &mut kept, &mut shown, 4, Event::Hotkey { focused: true, at });
        assert!(hide.iter().any(|e| matches!(e, Effect::Hide { .. })) && !s.visible(), "{hide:?}");
        assert_eq!(shown, "xyz");
        told(&mut s, &p, &mut kept, &mut shown, 5, shut_down_hotkey());
        assert_eq!((s.visible(), shown.as_str()), (true, ""), "the step, from hidden");
        told(&mut s, &p, &mut kept, &mut shown, 6, Event::Key { key: Key::Escape, composing: false });
        assert_eq!((s.visible(), shown.as_str()), (false, "xyz"));
        let day = 24 * 60 * 60 * 1000;
        let show = told(&mut s, &p, &mut kept, &mut shown, day, Event::Hotkey { focused: false, at });
        assert!(show.iter().any(|e| matches!(e, Effect::Show { .. })), "{show:?}");
        assert_eq!(shown, "xyz");
        assert!(p.is_open());
        p.close();
    }

    /// Round 2, item 6: a summon while a panel is open (the window shown, another program in front) shows the
    /// window with the session's text, the query the panel opened with; the box keeps what it holds, the plug-in's
    /// input, which the plug-in has too.
    #[test]
    fn a_summon_while_a_panel_is_open_keeps_the_box() {
        let (mut s, _) = shown_session();
        let mut shown = "mock abc".to_string();
        boxed(&mut shown, &s.handle(3, Event::TextChanged("mock abc".into())), false);
        let mut p = plugins::Plugins::new(Box::new(plugins::mock::MockRuntime::new()), Arc::new(|| {}));
        assert!(p.open_row(0, s.text()).is_some());
        // Typed in the panel: the plug-in's input, not the session's.
        shown = "xyz".to_string();
        p.input(&shown);
        let summon = s.handle(10, Event::Hotkey { focused: false, at: PlaceInput { pointer_monitor: 0, foreground_monitor: 0 } });
        assert!(summon.iter().any(|e| matches!(e, Effect::Show { text, .. } if text == "mock abc")), "the session shows with its query: {summon:?}");
        boxed(&mut shown, &summon, p.is_open());
        assert_eq!(shown, "xyz", "the box keeps the plug-in's input");
        p.close();
    }

    /// A drag wins over a 呼出位置 chosen on the page just before that still waits, and keeps what else waits with it.
    #[test]
    fn a_drag_comes_after_the_settings_that_wait() {
        use ft_launcher_core::settings::{Settings, SummonPosition};
        let now = Settings { summon_position: SummonPosition::Remembered, ..Settings::default() };
        assert_eq!(after_drag(None, &now), now, "that already: nothing to save");
        let waiting = Settings { summon_position: SummonPosition::PrimaryMonitor, pinned_limit: 7, ..now.clone() };
        assert_eq!(after_drag(Some(waiting), &now), Settings { pinned_limit: 7, ..now.clone() });
        assert_eq!(after_drag(None, &Settings::default()), now);
    }

    /// Fix round 1 (the coordinator's ruling A): with a panel open, losing the activation to another program's
    /// window (File Explorer, for a drag) does not hide the window; once the panel is closed it hides again, and a
    /// panel that closes while another window has the activation hides it then.
    #[test]
    fn a_panel_keeps_the_window_through_a_deactivation() {
        let mut p = plugins::Plugins::new(Box::new(plugins::mock::MockRuntime::new()), Arc::new(|| {}));
        assert!(deactivation_hides(p.is_open()), "no panel: the window hides as before");
        assert!(p.open_row(0, "mock").is_some());
        assert!(!deactivation_hides(p.is_open()), "a panel open: it stays");
        p.close();
        assert!(deactivation_hides(p.is_open()), "the panel closed: it hides again");
        assert!(hides_after_panel(true, false), "closed while Explorer has the activation");
        assert!(!hides_after_panel(true, true), "closed while the window is active");
        assert!(!hides_after_panel(false, false), "closed while the window is hidden");
    }

    /// #61: `plugins_changed` (for the store, any thread) asks the window to read the plug-ins again: several calls
    /// before the window takes them are one rescan, and the scan this build uses reads the data folder each time.
    #[test]
    fn plugins_changed_asks_for_one_rescan() {
        let _ = take_plugins_changed();
        plugins_changed();
        plugins_changed();
        assert!(take_plugins_changed());
        assert!(!take_plugins_changed(), "taken once");
        let data = std::env::temp_dir().join(format!("ft-plugins-changed-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        let scan = plugin_scan(&data);
        let before = scan().plugins().len();
        let folder = data.join("plugins").join("late");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(
            folder.join("plugin.json"),
            r#"{"api":2,"id":"late","name":"Late","version":"0.1.0","author":"t","keywords":["late"],"entry":"p.exe"}"#,
        )
        .unwrap();
        std::fs::write(folder.join("p.exe"), b"MZ").unwrap();
        std::fs::write(folder.join(".install"), b"1").unwrap();
        let placed = format!("1 {}", ft_win_common::files::place(&folder).unwrap());
        std::fs::write(data.join("plugins.json"), format!(r#"{{"v":1,"data":{{"store_allowed":true,"plugins":{{"late":{{"placed":"{placed}"}}}}}}}}"#)).unwrap();
        assert_eq!(scan().plugins().len(), before + 1, "read again, the new one is there");
        let _ = std::fs::remove_dir_all(&data);
    }

    /// Review B4: the end-of-session drain applies the saves only. The same events handed to the session as
    /// `dispatch` hands them ask for more, a paint among it; the drain keeps none of it.
    #[test]
    fn the_end_of_session_drain_requests_no_paint() {
        let (mut raw, events) = shown_session();
        let asked: Vec<Effect> = events.iter().flat_map(|e| raw.handle(10, e.clone())).collect();
        assert!(asked.iter().any(|e| !matches!(e, Effect::SaveSettings | Effect::SaveUserData)), "the events ask for more than saves: {asked:?}");
        let (mut s, events) = shown_session();
        let (saves, stopped) = drain_effects(&mut s, 10, events, || false);
        assert_eq!(saves, vec![Effect::SaveSettings]);
        assert!(!stopped);
        assert_eq!(s.settings().recents_limit, 4, "every event applied");
    }

    /// Review B4: the deadline is asked before each event; once it has passed, the rest are left and the drain says
    /// it stopped. Passed at the start, nothing is applied.
    #[test]
    fn the_end_of_session_drain_stops_at_the_deadline() {
        let (mut s, events) = shown_session();
        let before = s.settings().recents_limit;
        let mut asked = 0;
        let (saves, stopped) = drain_effects(&mut s, 10, events, || {
            asked += 1;
            asked > 1
        });
        assert!(stopped);
        assert_eq!((saves, s.settings().recents_limit), (vec![Effect::SaveSettings], 3), "the first only");
        let (mut s, events) = shown_session();
        let (saves, stopped) = drain_effects(&mut s, 10, events, || true);
        assert!(stopped && saves.is_empty());
        assert_eq!(s.settings().recents_limit, before, "nothing applied");
    }

    /// Settings equal to the session's are not handed on: nothing to save.
    #[test]
    fn the_end_of_session_drain_skips_equal_settings() {
        let (mut s, _) = shown_session();
        let same = Event::SettingsChanged(s.settings().clone());
        assert_eq!(drain_effects(&mut s, 10, vec![same], || false), (vec![], false));
    }

    // ---- 03's attached content (PR 4) ------------------------------------------------------------------------

    /// An attached text with line breaks shows on one line, cut short; a typed target shows as typed.
    #[test]
    fn an_attached_web_search_shows_one_line() {
        assert_eq!(shown_target("first
 second	third".into(), true), "first second third");
        let long = "x".repeat(TARGET_CHARS + 5);
        let shown = shown_target(long.clone(), true);
        assert_eq!(shown.chars().count(), TARGET_CHARS + 1);
        assert!(shown.ends_with('…'));
        assert_eq!(shown_target("a  b".into(), false), "a  b", "typed text unchanged");
        assert_eq!(shown_target(long.clone(), false), long);
    }

    /// The failure notice of an action run on what was attached names its kind and engine, never a target.
    #[test]
    fn attached_failure_text_names_no_target() {
        let t = notice_text(&Notice::AttachedFailed { kind: ContentKind::WebSearch, engine: Some("必应".into()), failure: Failure::Refused });
        assert_eq!(t, "无法用必应搜索附带的文字：系统没有可用的默认浏览器，或拒绝了打开。");
        let kinds =
            [ContentKind::OpenUrl, ContentKind::GoToPath, ContentKind::WebSearch, ContentKind::CopyPath, ContentKind::OpenInTerminal, ContentKind::SaveAsNote];
        for kind in kinds {
            for failure in [Failure::Missing, Failure::Refused, Failure::Unsaved] {
                let t = attached_failed_text(kind, None, failure);
                assert!(t.contains("附带") || t.contains(kind.row().display.s()), "{t}");
                assert!(!t.contains("「」"), "{t}");
            }
        }
        assert_eq!(status_text(Status::NoActions), "没有适用于附带内容的动作；输入名称可照常搜索");
    }

    /// Front rows are reported shown only after a frame that drew them was drawn whole and composed, and each
    /// `(generation, rows)` pair only once.
    #[test]
    fn front_to_report_needs_a_drawn_composed_frame() {
        assert_eq!(front_to_report(Some((2, 0b11)), true, true, None), Some((2, 0b11)), "drawn and composed");
        assert_eq!(front_to_report(Some((2, 0b11)), false, true, None), None, "the frame failed");
        assert_eq!(front_to_report(Some((2, 0b11)), true, false, None), None, "not composed");
        assert_eq!(front_to_report(Some((2, 0b11)), true, true, Some((2, 0b11))), None, "reported already");
        assert_eq!(front_to_report(Some((2, 0b10)), true, true, Some((2, 0b01))), Some((2, 0b10)), "another row");
        assert_eq!(front_to_report(Some((3, 0b01)), true, true, Some((2, 0b01))), Some((3, 0b01)), "a new generation");
        assert_eq!(front_to_report(None, true, true, None), None, "no front row drawn");
    }

    /// Only lines wholly inside the client area count as shown: a short area lowers the count.
    #[test]
    fn lines_inside_the_client_height() {
        let full = (INPUT_HEIGHT_DIP + 3 * LINE_HEIGHT_DIP + FOOTER_HEIGHT_DIP) as i32;
        assert_eq!(lines_inside(full, 96, 3), 3);
        assert_eq!(lines_inside(full, 96, 2), 2, "never more than the scene's lines");
        assert_eq!(lines_inside(full - 1, 96, 3), 2, "the last line cut by one pixel");
        assert_eq!(lines_inside(full * 2, 192, 3), 3, "the same height at 200 %");
        assert_eq!(lines_inside(full * 2 - 1, 192, 3), 2);
        assert_eq!(lines_inside(INPUT_HEIGHT_DIP as i32, 96, 3), 0);
        assert_eq!(lines_inside(0, 96, 3), 0);
        // A scale where a line's end is no whole pixel: the window 01's placement makes for its lines holds them all.
        for dpi in [100, 106, 110, 115, 120, 131, 144, 168, 192, 211, 240] {
            for lines in 1..=8usize {
                let height = px(dpi, INPUT_HEIGHT_DIP + lines as u32 * LINE_HEIGHT_DIP + FOOTER_HEIGHT_DIP);
                assert_eq!(lines_inside(height, dpi, lines), lines, "{lines} lines at {dpi} DPI");
                assert_eq!(lines_inside(height - 1, dpi, lines), lines - 1, "{lines} lines at {dpi} DPI, one pixel short");
            }
        }
    }

    /// Every way copy path or open in terminal can fail has its own notice, with none of the path in it.
    #[test]
    fn every_file_action_failure_has_its_own_notice() {
        let failures = [
            Failure::NoFolder,
            Failure::SeveralTabs,
            Failure::NoAnswer,
            Failure::Gone,
            Failure::Missing,
            Failure::NotInstalled,
            Failure::CommandRefused,
            Failure::TooLong,
            Failure::Semicolon,
            Failure::Unsupported,
            Failure::ClipboardBusy,
            Failure::ClipboardEmptied,
            Failure::ClipboardLate,
            Failure::TooLate,
            Failure::Refused,
        ];
        let texts: Vec<String> = failures.iter().map(|f| file_failed_text(ContentKind::OpenInTerminal, *f)).collect();
        let mut unique = texts.clone();
        unique.sort();
        unique.dedup();
        assert_eq!(unique.len(), texts.len(), "{texts:?}");
        let copy = |f| file_failed_text(ContentKind::CopyPath, f);
        assert_eq!(copy(Failure::TooLate), "没有执行「复制路径」：已超时或已重新呼出。");
        assert_eq!(copy(Failure::ClipboardBusy), "剪贴板被其他程序占用，没有复制。");
        assert_eq!(copy(Failure::ClipboardLate), "复制路径没有及时完成，剪贴板可能稍后改变。");
        assert_eq!(copy(Failure::ClipboardEmptied), "复制路径没有完成，剪贴板已被清空。");
        assert_eq!(file_failed_text(ContentKind::OpenInTerminal, Failure::Semicolon), "文件夹名含有「;」，Windows Terminal 无法在此打开。");
        assert_eq!(copy(Failure::SeveralTabs), "无法复制路径：这个文件资源管理器窗口打开了多个标签页，无法识别当前是哪一个。");
        assert_eq!(
            file_failed_text(ContentKind::OpenInTerminal, Failure::SeveralTabs),
            "无法在终端打开：这个文件资源管理器窗口打开了多个标签页，无法识别当前是哪一个。"
        );
        assert_eq!(file_target(Err(Unread::NoPath)), "此位置没有文件夹路径");
        assert_eq!(file_target(Err(Unread::SeveralTabs)), "打开了多个标签页");
        assert_eq!(file_target(Err(Unread::NoAnswer)), "文件资源管理器没有响应");
        assert_eq!(file_target(Err(Unread::Gone)), "窗口已关闭");
        let long: String = "长".repeat(300);
        assert_eq!(shown_target(long, true).chars().count(), TARGET_CHARS + 1, "cut at 200, with an ellipsis");
    }

    /// Every hotkey the bad-form guard can name, over every code and modifier set: both texts stay on one line, so the
    /// notice line of the test state holds them whole (sketch 5.4).
    #[test]
    fn bad_form_texts_are_one_line() {
        for virtual_key in 0..=u16::MAX {
            for m in 0..16u8 {
                let hk = Hotkey { ctrl: m & 1 != 0, alt: m & 2 != 0, shift: m & 4 != 0, win: m & 8 != 0, virtual_key };
                for text in [launcher_bad_form_text(hk), history_bad_form_text(hk)] {
                    assert!(!text.contains(['\n', '\r', '\t']), "{text:?}");
                    assert!(text.contains(&hotkey_text(hk)));
                }
            }
        }
    }
}
