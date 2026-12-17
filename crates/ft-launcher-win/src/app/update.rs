//! PR B: the update, wired into the app (the owner's decisions 1, 5 to 8, 10, 11 and 15 of 2026-12-18). The rules are
//! [`ft_update_core::policy`]'s; this module keeps time for it (one timer a minute), runs its steps (a check or a
//! download on a short-lived thread, the installer, `update.json`, a notice, the pages) and answers the two pages'
//! hooks. The only code of the launcher that reaches a network, and it reaches the one address of
//! [`ft_update_core::manifest::RELEASES`] (a test build may be pointed at a server of the test's own).
//!
//! Idle time: `GetLastInputInfo` gives "the tick count when the last input event was received" and `GetMessageTime`
//! the tick count of the message being handled, "the elapsed time, in milliseconds, from the time the system was
//! started" (Microsoft Learn, both pages, 2026-12-18); the timer's handler compares the two, ignoring the wrap as the
//! page says ("subtract the time of the first message from the time of the second message (ignoring overflow)").

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use ft_update_core::installer;
use ft_update_core::key::PUBLIC_KEY;
use ft_update_core::manifest;
#[cfg(feature = "desktop-tests")]
use ft_update_core::policy::Phase;
use ft_update_core::policy::{self, CheckOutcome, DownloadFailure, Place, Step, Timing, Updater};
use ft_update_core::record::{self, Record, Switches};
use ft_update_core::text;
use ft_update_core::version::Version;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
use windows::Win32::UI::WindowsAndMessaging::{GetMessageTime, PostMessageW, SetTimer, WM_APP};

use crate::settings;
use crate::settings::general::UpdateEdit;
use crate::settings::more::{UpdateAct, UpdateNow};
use crate::util::log;

/// A check or a download came back; posted by its thread to the launcher window. `WM_APP + 0x3D`: the first value
/// after the test messages that no module of the launcher uses.
pub(super) const WM_UPDATE: u32 = WM_APP + 0x3D;
/// The policy's clock: one tick a minute.
pub(super) const UPDATE_TIMER: usize = 5;
const TICK_MS: u32 = 60_000;
/// Test builds with `--update-fast`: the clock and the waits in seconds instead of minutes and hours.
#[cfg(feature = "desktop-tests")]
const FAST_TICK_MS: u32 = 500;
#[cfg(feature = "desktop-tests")]
const FAST: Timing = Timing { first_check: 2, check_every: 10, idle_before_install: 0, retry_download: 3, install_timeout: 6 };

/// What the program's binary hands over.
#[derive(Clone, Debug)]
pub struct UpdateOptions {
    /// The binary's version (`CARGO_PKG_VERSION` of the program, not of this library): the one 关于 shows and the one
    /// a manifest's version is compared with.
    pub version: &'static str,
    /// 03's gate found a development build: never an installed copy, so never an automatic install.
    pub dev_build: bool,
}

impl Default for UpdateOptions {
    fn default() -> UpdateOptions {
        UpdateOptions { version: env!("CARGO_PKG_VERSION"), dev_build: false }
    }
}

/// Test builds only: a file in the data folder that points the update at a server of the test's own, one line per
/// setting: `url\t<releases address>`, `key\t<64 bytes of hex>` (the key the test signed with), `fast` (the waits
/// in seconds) and `installed` (this copy counts as installed, which no run with `--data-dir` is). Read once at
/// start; a normal build never reads it.
#[cfg(feature = "desktop-tests")]
pub const TEST_FILE: &str = "update-test.txt";

/// What a thread brought back.
enum Arrived {
    Checked(CheckOutcome, String),
    Downloaded(Result<PathBuf, DownloadFailure>, String),
}

struct Live {
    updater: Updater,
    releases: String,
    user_agent: String,
    key: Option<[u8; 64]>,
    data_dir: PathBuf,
    /// `update.json`.
    file: PathBuf,
    hwnd: isize,
    mailbox: Arc<Mutex<Vec<Arrived>>>,
    /// A check or download thread is out: no second one until it has reported.
    working: bool,
}

thread_local! {
    static LIVE: RefCell<Option<Live>> = const { RefCell::new(None) };
}

static VERSION: OnceLock<&'static str> = OnceLock::new();

/// The program's version as the binary handed it over; this library's own before [`start`].
pub(super) fn version() -> &'static str {
    VERSION.get().copied().unwrap_or(env!("CARGO_PKG_VERSION"))
}

/// Reads `update.json`, places this copy, and starts the clock. Called once, before the message loop, after the
/// pages' hooks are installed.
pub(super) fn start(opts: UpdateOptions, data_dir: &Path, data_dir_given: bool, hwnd: HWND) {
    let _ = VERSION.set(opts.version);
    let Some(current) = Version::parse(opts.version) else {
        log(&format!("update: the program's version {:?} is not MAJOR.MINOR.PATCH; no update check", opts.version));
        return;
    };
    let file = data_dir.join(record::FILE);
    let record = match std::fs::read_to_string(&file) {
        Ok(t) => match record::decode(&t) {
            Ok(r) => r,
            Err(e) => {
                log(&format!("update: {} not read ({e:?}); the defaults", record::FILE));
                Record::default()
            }
        },
        Err(_) => Record::default(),
    };
    let local_app_data = crate::storage::default_data_dir().parent().and_then(Path::parent).map(Path::to_path_buf).unwrap_or_default();
    let exe = std::env::current_exe().ok();
    let place = policy::place(exe.as_deref(), &local_app_data, opts.dev_build, data_dir_given);
    let Setting { place, timing, tick, releases, key } = setting(data_dir, place);
    log(&format!(
        "update: version {current}, {}, 自动检查更新 {}, 发现新版本时自动安装 {}, last check {:?}, key {}",
        match place {
            Place::Installed => "an installed copy",
            Place::Elsewhere => "not an installed copy",
        },
        on_off(record.switches.auto_check),
        on_off(record.switches.auto_install),
        record.last_check,
        if key.is_some() { "present" } else { "none" }
    ));
    let live = Live {
        updater: Updater::with_timing(current, record, place, timing),
        releases,
        user_agent: manifest::user_agent(opts.version),
        key,
        data_dir: data_dir.to_path_buf(),
        file,
        hwnd: hwnd.0 as isize,
        mailbox: Arc::new(Mutex::new(Vec::new())),
        working: false,
    };
    LIVE.with(|l| *l.borrow_mut() = Some(live));
    // SAFETY: a timer on our own window; it goes with the window.
    if unsafe { SetTimer(Some(hwnd), UPDATE_TIMER, tick, None) } == 0 {
        log("update: the timer could not be set; checks on their own will not run");
    }
}

/// What the update runs with: the one setting of a normal build, or a test build's overrides.
struct Setting {
    place: Place,
    timing: Timing,
    tick: u32,
    releases: String,
    key: Option<[u8; 64]>,
}

#[cfg(not(feature = "desktop-tests"))]
fn setting(_data_dir: &Path, place: Place) -> Setting {
    Setting { place, timing: Timing::default(), tick: TICK_MS, releases: manifest::RELEASES.to_string(), key: PUBLIC_KEY }
}

/// The test file's overrides ([`TEST_FILE`]), each line taken as it is; a line that is not one of them is logged.
#[cfg(feature = "desktop-tests")]
fn setting(data_dir: &Path, place: Place) -> Setting {
    let mut s = Setting { place, timing: Timing::default(), tick: TICK_MS, releases: manifest::RELEASES.to_string(), key: PUBLIC_KEY };
    let Ok(text) = std::fs::read_to_string(data_dir.join(TEST_FILE)) else { return s };
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        match line.split_once('\t').unwrap_or((line, "")) {
            ("url", url) => s.releases = url.to_string(),
            ("key", hex) => match ft_update_core::hex::decode(hex).and_then(|v| <[u8; 64]>::try_from(v).ok()) {
                Some(k) => s.key = Some(k),
                None => log(&format!("update: {TEST_FILE}: the key is not 64 bytes of hex; the build's own stays")),
            },
            ("fast", _) => {
                s.timing = FAST;
                s.tick = FAST_TICK_MS;
            }
            ("installed", _) => s.place = Place::Installed,
            _ => log(&format!("update: {TEST_FILE}: a line not understood")),
        }
    }
    log(&format!("update: {TEST_FILE} read; the test's server, key or clock stand in"));
    s
}

fn on_off(b: bool) -> &'static str {
    if b { "on" } else { "off" }
}

fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// How long the person has been idle, in seconds, as the timer's message sees it.
fn user_idle_secs() -> u64 {
    let mut info = LASTINPUTINFO { cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    // SAFETY: the structure is sized as the page requires and outlives the call; GetMessageTime takes nothing.
    let (ok, at) = unsafe { (GetLastInputInfo(&mut info).as_bool(), GetMessageTime() as u32) };
    if !ok {
        return 0;
    }
    u64::from(at.wrapping_sub(info.dwTime)) / 1000
}

/// Whether FinalTools is in use: a surface shown, the settings window open, a menu, prompt or dialog of ours, or an
/// action still running.
fn in_use() -> bool {
    let h = super::handles();
    let app = super::with(|a| a.surface.shown().is_some() || !a.running.is_empty()).unwrap_or(true);
    app || settings::open_window().is_some() || super::nested_loop_running(h.hwnd)
}

/// Runs `f` on the policy and returns its steps; nothing of the app is called while the state is borrowed.
fn drive(f: impl FnOnce(&mut Updater, u64) -> Vec<Step>) -> Vec<Step> {
    let now = now_secs();
    LIVE.with(|l| l.borrow_mut().as_mut().map(|live| f(&mut live.updater, now))).unwrap_or_default()
}

/// The timer: anything a thread brought back first, then the policy's tick.
pub(super) fn tick() {
    drain();
    let uptime = super::with(|a| a.start.elapsed().as_secs()).unwrap_or(0);
    let (idle, busy) = (user_idle_secs(), in_use());
    run(drive(|u, now| u.tick(now, uptime, idle, busy)));
}

/// What the check and download threads brought back, applied; [`WM_UPDATE`]'s body, and part of every mailbox drain,
/// so a result whose post failed arrives with the next message.
pub(super) fn drain() {
    let arrived: Vec<Arrived> = LIVE.with(|l| l.borrow().as_ref().map(|live| std::mem::take(&mut *live.mailbox.lock().unwrap_or_else(|e| e.into_inner())))).unwrap_or_default();
    for a in arrived {
        LIVE.with(|l| {
            if let Some(live) = l.borrow_mut().as_mut() {
                live.working = false;
            }
        });
        let steps = match a {
            Arrived::Checked(outcome, detail) => {
                log(&format!("update: check: {detail}"));
                drive(|u, now| u.checked(now, outcome))
            }
            Arrived::Downloaded(result, detail) => {
                log(&format!("update: download: {detail}"));
                drive(|u, now| u.downloaded(now, result))
            }
        };
        run(steps);
    }
}

fn run(steps: Vec<Step>) {
    for step in steps {
        match step {
            Step::Check => start_check(),
            Step::Download(release) => start_download(release),
            Step::Install(release, file) => install(&release.version, &file),
            Step::Save => {
                let _ = save();
            }
            Step::Notify(text) => super::show_notice(&text),
            Step::Refresh => refresh(),
        }
    }
}

/// The pages follow the state, and a test build writes it.
fn refresh() {
    settings::more::refresh();
    super::write_test_state();
}

/// The check on a thread of its own; its outcome comes back through the mailbox.
fn start_check() {
    let Some((url, agent, key, mailbox, hwnd)) = LIVE.with(|l| {
        let mut l = l.borrow_mut();
        let live = l.as_mut()?;
        if live.working {
            return None;
        }
        live.working = true;
        Some((manifest::manifest_url(&live.releases), live.user_agent.clone(), live.key, live.mailbox.clone(), live.hwnd))
    }) else {
        return;
    };
    let work = move || {
        let done = ft_update_win::check::check(&url, &agent, key.as_ref());
        deliver(&mailbox, hwnd, Arrived::Checked(done.outcome, done.detail));
    };
    if let Err(e) = std::thread::Builder::new().name("ft-update-check".into()).spawn(work) {
        log(&format!("update: the check thread could not start ({e})"));
        LIVE.with(|l| {
            if let Some(live) = l.borrow_mut().as_mut() {
                live.working = false;
                live.mailbox.lock().unwrap_or_else(|e| e.into_inner()).push(Arrived::Checked(CheckOutcome::Unreachable, "no thread".into()));
            }
        });
    }
}

/// The download on a thread of its own, into the data folder's `updates`.
fn start_download(release: manifest::Release) {
    let Some((url, agent, folder, mailbox, hwnd)) = LIVE.with(|l| {
        let mut l = l.borrow_mut();
        let live = l.as_mut()?;
        if live.working {
            return None;
        }
        live.working = true;
        Some((manifest::installer_url(&live.releases, &release.version), live.user_agent.clone(), installer::folder(&live.data_dir), live.mailbox.clone(), live.hwnd))
    }) else {
        return;
    };
    let work = move || {
        let done = ft_update_win::check::download(&url, &agent, &release, &folder);
        deliver(&mailbox, hwnd, Arrived::Downloaded(done.outcome, done.detail));
    };
    if let Err(e) = std::thread::Builder::new().name("ft-update-download".into()).spawn(work) {
        log(&format!("update: the download thread could not start ({e})"));
        LIVE.with(|l| {
            if let Some(live) = l.borrow_mut().as_mut() {
                live.working = false;
                live.mailbox.lock().unwrap_or_else(|e| e.into_inner()).push(Arrived::Downloaded(Err(DownloadFailure::Fetch), "no thread".into()));
            }
        });
    }
}

/// On the thread: the result into the mailbox, then a post to the window; a failed post is picked up by the next
/// mailbox drain.
fn deliver(mailbox: &Mutex<Vec<Arrived>>, hwnd: isize, arrived: Arrived) {
    mailbox.lock().unwrap_or_else(|e| e.into_inner()).push(arrived);
    // SAFETY: posting a message with no pointers to the launcher window.
    let _ = unsafe { PostMessageW(Some(HWND(hwnd as *mut _)), WM_UPDATE, WPARAM(0), LPARAM(0)) };
}

/// Starts the verified installer silently; it closes FinalTools itself and starts the new version at its end (the
/// owner's decision 15). A test build records what it would have started and starts nothing.
fn install(version: &Version, file: &Path) {
    let Some(log_file) = LIVE.with(|l| l.borrow().as_ref().map(|live| installer::log_file(&live.data_dir))) else { return };
    #[cfg(not(feature = "desktop-tests"))]
    let ok = match ft_update_win::installer::start(file, &log_file) {
        Ok(pid) => {
            log(&format!("update: installer {version} started (process {pid}); FinalTools will be closed by it"));
            true
        }
        Err(e) => {
            log(&format!("update: the installer {version} could not be started ({e})"));
            false
        }
    };
    #[cfg(feature = "desktop-tests")]
    let ok = {
        log(&format!("update: installer {version} would start (test build)"));
        super::pr9::hand("install", &format!("{}\t{}", file.display(), installer::args(&log_file).join("\t")))
    };
    run(drive(|u, now| u.install_started(now, ok)));
}

/// `update.json` as the policy holds it.
fn save() -> std::io::Result<()> {
    let Some((file, text)) = LIVE.with(|l| l.borrow().as_ref().map(|live| (live.file.clone(), record::encode(live.updater.record())))) else {
        return Ok(());
    };
    let r = ft_win_common::files::write_replace(&file, &text);
    if let Err(e) = &r {
        log(&format!("update: {} not written ({e})", record::FILE));
    }
    r
}

// ------------------------------------------------------------------------------------------------ the pages' hooks

/// The 常规 page: the switches as stored; `None` before [`start`], when the page shows none.
pub(super) fn switches_current() -> Option<Switches> {
    LIVE.with(|l| l.borrow().as_ref().map(|live| live.updater.switches()))
}

/// The 常规 page: one switch clicked. Saved first; a save that fails puts the old values back and says so.
pub(super) fn switches_apply(edit: UpdateEdit) -> Result<Switches, String> {
    let not_saved = || settings::general::text::NOT_SAVED.to_string();
    let old = switches_current().ok_or_else(not_saved)?;
    let mut new = old;
    match edit {
        UpdateEdit::AutoCheck(on) => new.auto_check = on,
        UpdateEdit::AutoInstall(on) => new.auto_install = on,
    }
    let steps = drive(|u, _| u.set_switches(new));
    if save().is_err() {
        let _ = drive(|u, _| u.set_switches(old));
        return Err(not_saved());
    }
    log(&format!("update: 自动检查更新 {}, 发现新版本时自动安装 {}", on_off(new.auto_check), on_off(new.auto_install)));
    run(steps.into_iter().filter(|s| !matches!(s, Step::Save)).collect());
    Ok(new)
}

/// The 关于 page: the status line and which buttons show.
pub(super) fn current() -> UpdateNow {
    status_now().unwrap_or_default()
}

fn status_now() -> Option<UpdateNow> {
    let now = now_secs();
    LIVE.with(|l| {
        l.borrow().as_ref().map(|live| {
            let s = live.updater.status(now);
            UpdateNow { line: s.line, can_check: s.can_check, can_install: s.can_install, can_open: s.page.is_some() }
        })
    })
}

/// The 关于 page: one of its buttons pressed.
pub(super) fn act(act: UpdateAct) -> UpdateNow {
    match act {
        UpdateAct::Check => {
            log("update: 检查更新 clicked");
            run(drive(|u, _| u.check_asked()));
        }
        UpdateAct::Install => {
            log("update: 立即安装 clicked");
            run(drive(|u, _| u.install_asked()));
        }
        UpdateAct::OpenPage => {
            let now = now_secs();
            let url = LIVE.with(|l| l.borrow().as_ref().map(|live| manifest::release_page(&live.releases, live.updater.status(now).page.flatten().as_ref())));
            let Some(url) = url else { return current() };
            let opened = super::with(|a| a.system.clone()).is_some_and(|s| s.open_address(&url) == ft_actions_core::action::Outcome::Done);
            log(&format!("update: 打开下载页面 {}", if opened { "opened" } else { "failed" }));
            let line = if opened { text::OPENED } else { text::OPEN_FAILED };
            return UpdateNow { line: line.to_string(), ..current() };
        }
    }
    current()
}

/// Test builds only: `update\t<自动检查更新>\t<自动安装>\t<phase>\t<check button>\t<install button>\t<page button>\t<line>`,
/// and `update_line\t<text>` for the 常规 page's line while that page is shown.
#[cfg(feature = "desktop-tests")]
pub(super) fn test_lines() -> String {
    let esc = |v: &str| v.replace('\\', "\\\\").replace('\t', "\\t").replace('\n', "\\n").replace('\r', "\\r");
    let mut out = String::new();
    let now = now_secs();
    let line = LIVE.with(|l| {
        l.borrow().as_ref().map(|live| {
            let s = live.updater.status(now);
            let sw = live.updater.switches();
            let phase = match live.updater.phase() {
                Phase::Idle => "idle",
                Phase::Checking { .. } => "checking",
                Phase::Found(_) => "found",
                Phase::Downloading { .. } => "downloading",
                Phase::Ready { .. } => "ready",
                Phase::Installing { .. } => "installing",
            };
            format!(
                "update\t{}\t{}\t{phase}\t{}\t{}\t{}\t{}\n",
                on_off(sw.auto_check),
                on_off(sw.auto_install),
                u8::from(s.can_check),
                u8::from(s.can_install),
                u8::from(s.page.is_some()),
                esc(&s.line)
            )
        })
    });
    if let Some(l) = line {
        out.push_str(&l);
    }
    if let Some(l) = settings::general::test_update_line() {
        out.push_str(&format!("update_line\t{}\n", esc(&l)));
    }
    out
}
