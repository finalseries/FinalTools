//! PR B: the update, wired into the app (the owner's decisions 1, 5, 7, 8, 10, 11, 15 and 20 of 2026-12-18). The rules
//! are [`ft_update_core::policy`]'s; this module keeps time for it (one timer a minute, one tick at start), runs its
//! steps (a check or a download on a short-lived thread, the installer, `update.json`, a notice, the pages) and
//! answers the two pages' hooks. It reaches the one address of [`ft_update_core::manifest::RELEASES`] (a test build
//! may be pointed at a loopback server of the test's own); the launcher's only other network is a plug-in's requests
//! (`plugins.rs`, 08-plugins), never from a test build.
//!
//! Network (rule 2): a normal build reaches [`ft_update_core::manifest::RELEASES`] unless 03's gate says it is a
//! development build; a test build reaches only a loopback server named in its `update-test.txt`, and without one it
//! reaches nothing at all. Both are [`ft_update_core::policy::Place::Development`] to the policy, which then asks
//! for no network step; this module refuses one anyway should it get it.
//!
//! The install (decisions 20–21): the policy gives [`Step::Install`] for 重新启动以更新 or an idle install, and
//! [`Step::InstallAtExit`] only from [`at_exit`], which the close path calls on the person's 退出. When the Windows
//! session ends instead, [`session_ending`] is set first and nothing is started: "the session can end any time after
//! all applications have returned from processing this message" (Microsoft Learn, WM_ENDSESSION, 2026-12-18), and
//! "Applications that have unsaved data could save the data to a temporary location and restore it the next time the
//! application starts" (the same page). The downloaded file stays in the record as `pending`, and the next start
//! installs it before anything else ([`pending_at_start`]), which starts the new version.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use ft_update_core::idle::Activity;
use ft_update_core::installer;
use ft_update_core::key::PUBLIC_KEY;
use ft_update_core::manifest::{self, Manifest, Release};
#[cfg(feature = "desktop-tests")]
use ft_update_core::policy::Phase;
use ft_update_core::policy::{self, Bar, CheckOutcome, DownloadFailure, Has, Place, Step, Timing, Updater};
use ft_update_core::record::{self, Record, Switches};
use ft_update_core::text;
use ft_update_core::version::Version;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::core::{w, BOOL};
use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
use windows::Win32::UI::WindowsAndMessaging::{EnumThreadWindows, FindWindowW, IsWindowVisible, KillTimer, PostMessageW, SetTimer, WM_APP};

use crate::centre as settings;
use crate::centre::general::UpdateEdit;
use crate::centre::more::{UpdateAct, UpdateNow};
use super::renew::Program;
use crate::instance;
use crate::util::log;

/// A check or a download came back; posted by its thread to the launcher window. `WM_APP + 0x3D`: the first value
/// after the test messages that no module of the launcher uses.
pub(super) const WM_UPDATE: u32 = WM_APP + 0x3D;
/// The policy's clock: one tick a minute.
pub(super) const UPDATE_TIMER: usize = 5;
pub(super) const IDLE_TIMER: usize = 6;
const TICK_MS: u32 = 60_000;
/// Test builds with `fast` in their test file: the clock and the waits in seconds instead of minutes and hours.
#[cfg(feature = "desktop-tests")]
const FAST_TICK_MS: u32 = 500;
#[cfg(feature = "desktop-tests")]
const FAST: Timing = Timing { first_check: 0, check_every: 10, retry_download: 3, install_timeout: 6 };

/// What the program's binary hands over.
#[derive(Clone, Debug)]
pub struct UpdateOptions {
    /// The binary's version (`CARGO_PKG_VERSION` of the program, not of this library): the one 关于 shows and the one
    /// a manifest's version is compared with.
    pub version: &'static str,
    /// 03's gate found a development build: never an installed copy, so never a network step.
    pub dev_build: bool,
}

impl Default for UpdateOptions {
    fn default() -> UpdateOptions {
        UpdateOptions { version: env!("CARGO_PKG_VERSION"), dev_build: false }
    }
}

/// Test builds only: a file in the data folder that points the update at a server of the test's own, one line per
/// setting: `url\t<releases address>` (a loopback address, `http://127.0.0.1:<port>/...` or `localhost`; anything
/// else is refused), `key\t<64 bytes of hex>` (the key the test signed with), `fast` (the waits in seconds) and
/// `installed` (this copy counts as installed, which no run with `--data-dir` is). Read once at start; a normal build
/// never reads it. Without the file, or without a `url` line, a test build reaches no network at all.
#[cfg(feature = "desktop-tests")]
pub const TEST_FILE: &str = "update-test.txt";

/// What a thread brought back.
enum Arrived {
    Checked(CheckOutcome, String),
    Downloaded(Result<PathBuf, DownloadFailure>, String),
}

/// Written as an installer starts, read once by the next start: `<version>\t<time>`, and `\tunasked` for one started on its
/// own (idle, exit, a waiting one). After one the person asked for the input window comes up; after another it starts unseen,
/// and the first window the person calls up says it.
const SHOW_FILE: &str = "update-show.txt";
/// How long after the click such a start still counts.
const SHOW_WITHIN_SECS: u64 = 15 * 60;

const UNASKED: &str = "unasked";

/// Whose update a start follows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Follows {
    /// The person's click, not long before.
    Asked,
    /// One that came in on its own, whenever that was.
    Unasked,
}

/// What `text` says of the start of `version` at `now`.
fn follows(text: &str, version: &str, now: u64) -> Option<Follows> {
    let mut parts = text.trim_end().split('\t');
    let (v, at, how) = (parts.next()?, parts.next()?.parse::<u64>().ok()?, parts.next());
    match how {
        _ if v != version || parts.next().is_some() => None,
        None => (at <= now && now - at <= SHOW_WITHIN_SECS).then_some(Follows::Asked),
        Some(UNASKED) => Some(Follows::Unasked),
        Some(_) => None,
    }
}

/// The update this start follows, if it does. The note is removed whatever it says, and one that cannot be removed counts for
/// nothing: it would be told at every start.
pub(super) fn follows_update(version: &str, data_dir: &Path) -> Option<Follows> {
    let file = data_dir.join(SHOW_FILE);
    let text = std::fs::read_to_string(&file).ok()?;
    if let Err(e) = std::fs::remove_file(&file) {
        log(&format!("update: {SHOW_FILE} not removed ({e}); nothing is told of the update"));
        return None;
    }
    follows(&text, version, now_secs())
}

/// Leaves the note for the start of `version`, before its installer starts: that may close this program at once.
fn leave_note(data_dir: &Path, version: &Version, by: Follows) {
    let how = if by == Follows::Unasked { format!("\t{UNASKED}") } else { String::new() };
    if let Err(e) = std::fs::write(data_dir.join(SHOW_FILE), format!("{version}\t{}{how}\n", now_secs())) {
        log(&format!("update: {SHOW_FILE} not written ({e}); the new version does not tell of the update"));
    }
}

/// The installer did not start after all.
fn take_note_back(data_dir: &Path) {
    let _ = std::fs::remove_file(data_dir.join(SHOW_FILE));
}

struct Live {
    updater: Updater,
    clock: Instant,
    /// The releases address; `None` for a build that reaches nothing (rule 2).
    releases: Option<String>,
    user_agent: String,
    key: Option<[u8; 64]>,
    data_dir: PathBuf,
    /// `update.json`.
    file: PathBuf,
    hwnd: isize,
    mailbox: Arc<Mutex<Vec<Arrived>>>,
    /// A check or download thread is out: no second one until it has reported.
    working: bool,
    /// The thread that is out, joined at exit.
    worker: Option<JoinHandle<()>>,
    /// Set at exit: a download stops at its next chunk.
    cancel: Arc<AtomicBool>,
}

thread_local! {
    static LIVE: RefCell<Option<Live>> = const { RefCell::new(None) };
}

static VERSION: OnceLock<&'static str> = OnceLock::new();
/// The Windows session is ending (WM_QUERYENDSESSION or WM_ENDSESSION seen): no installer is started from here on.
static SESSION_ENDING: AtomicBool = AtomicBool::new(false);

/// The program's version as the binary handed it over; this library's own before [`start`].
pub(super) fn version() -> &'static str {
    VERSION.get().copied().unwrap_or(env!("CARGO_PKG_VERSION"))
}

/// `update.json` as stored, or the defaults.
fn read_record(file: &Path) -> Record {
    match std::fs::read_to_string(file) {
        Ok(t) => match record::decode(&t) {
            Ok(r) => r,
            Err(e) => {
                log(&format!("update: {} not read ({e:?}); the defaults", record::FILE));
                Record::default()
            }
        },
        Err(_) => Record::default(),
    }
}

/// Where this copy stands, by 03's gate and the install folder, then by a test build's file.
fn placed(opts: &UpdateOptions, data_dir: &Path, data_dir_given: bool) -> Setting {
    let local_app_data = crate::storage::default_data_dir().parent().and_then(Path::parent).map(Path::to_path_buf).unwrap_or_default();
    let exe = std::env::current_exe().ok();
    let place = policy::place(exe.as_deref(), &local_app_data, opts.dev_build, data_dir_given);
    setting(data_dir, place)
}

/// The release a stored manifest names; the manifest was verified when it was stored, the file is checked against
/// its hash before anything is started.
fn release_of(m: &Manifest) -> Option<Release> {
    manifest::decode(&manifest::encode(m)).ok()
}

/// The very first thing of a start, before any window: a downloaded installer that waited through a session's end
/// is installed now, and it starts the new version. `true`: the installer runs, this process ends at once. Counted
/// in the record first (rule 4: at most [`policy::MAX_START_INSTALLS`] starts), so a start that comes back to this
/// version does not loop; a record that cannot be written starts nothing.
pub(super) fn pending_at_start(opts: &UpdateOptions, data_dir: &Path, data_dir_given: bool) -> bool {
    let Some(current) = Version::parse(opts.version) else { return false };
    let file = data_dir.join(record::FILE);
    let record = read_record(&file);
    if record.pending.is_none() {
        return false;
    }
    let Setting { place, .. } = placed(opts, data_dir, data_dir_given);
    let mut updater = Updater::new(current, record, place);
    // A second installer would run into the first one, and this copy's own executable is in the first one's way. Only
    // while the record still waits for a newer version: the start the installer makes at its end goes on.
    if updater.record().pending.is_some() && instance::installing(data_dir) {
        log("update: the waiting installer already runs; it starts the new version");
        return true;
    }
    let Some(release) = updater.pending_to_install().and_then(release_of) else {
        log("update: a waiting installer in the record, but not for this start; left to the run");
        return false;
    };
    let Some(setup) = ft_update_win::check::verified_file(&installer::folder(data_dir), &release) else {
        log(&format!("update: the waiting installer {} is not whole; left to the run", release.version));
        return false;
    };
    let _ = updater.pending_start_begun();
    if write_record(&file, &record::encode(updater.record())).is_err() {
        log("update: the start count could not be written; the waiting installer is left to the run");
        return false;
    }
    let log_file = installer::log_file(data_dir);
    leave_note(data_dir, &release.version, Follows::Unasked);
    // Held over the start of the installer, then given to it: other starts meanwhile leave it alone.
    let mark = instance::begin_install(data_dir);
    #[cfg(not(feature = "desktop-tests"))]
    let started = match ft_update_win::installer::start(&setup, &log_file) {
        Ok(setup) => {
            log(&format!("update: installer {} started at start (process {}); it starts the new version", release.version, setup.id()));
            hand_mark(mark, &setup);
            true
        }
        Err(e) => {
            log(&format!("update: the waiting installer {} could not be started ({e})", release.version));
            false
        }
    };
    #[cfg(feature = "desktop-tests")]
    let started = {
        log(&format!("update: installer {} would start at start (test build)", release.version));
        // The desktop tests' stand-in for the installer's process.
        if let Some(pid) = std::env::var("FT_TEST_INSTALLER").ok().and_then(|v| v.parse().ok()) {
            use std::os::windows::io::{FromRawHandle, OwnedHandle};
            use windows::Win32::System::Threading::{OpenProcess, PROCESS_DUP_HANDLE};
            // SAFETY: a process of the test's own, which outlives this start; the handle is owned once.
            let stand_in = unsafe { OpenProcess(PROCESS_DUP_HANDLE, false, pid).map(|h| OwnedHandle::from_raw_handle(h.0)) };
            if let Ok(p) = stand_in {
                hand_mark(mark, &p);
            }
        }
        hand_in(data_dir, "install-at-start", &format!("{}\t{}", setup.display(), installer::args(&log_file).join("\t")))
    };
    if !started {
        take_note_back(data_dir);
    }
    started
}

/// The mark of a running installer goes to the installer just started.
fn hand_mark(mark: Option<instance::Installing>, setup: &impl std::os::windows::io::AsHandle) {
    if !mark.is_some_and(|m| m.hand_to(setup).is_ok()) {
        log("update: the installer could not be marked as running; another start may start it again");
    }
}

/// Reads `update.json`, places this copy, resumes a waiting installer, and starts the clock with one tick now (the
/// check at start, decision 20). Called once, before the message loop, after the pages' hooks are installed.
pub(super) fn start(opts: UpdateOptions, data_dir: &Path, data_dir_given: bool, hwnd: HWND) {
    let _ = VERSION.set(opts.version);
    let Some(current) = Version::parse(opts.version) else {
        log(&format!("update: the program's version {:?} is not MAJOR.MINOR.PATCH; no update check", opts.version));
        return;
    };
    let file = data_dir.join(record::FILE);
    let record = read_record(&file);
    let Setting { place, timing, tick, releases, key } = placed(&opts, data_dir, data_dir_given);
    let folder = installer::folder(data_dir);
    let gone = ft_update_win::check::remove_partials(&folder);
    if gone > 0 {
        log(&format!("update: {gone} partial download(s) removed"));
    }
    log(&format!(
        "update: version {current}, {}, 自动检查更新 {}, 自动安装更新（闲置或退出时） {}, last check {:?}, waiting {:?}, key {}",
        match place {
            Place::Installed => "an installed copy",
            Place::Elsewhere => "not an installed copy",
            Place::Development => "a development build: no network",
        },
        on_off(record.switches.auto_check),
        on_off(record.switches.install_on_exit),
        record.last_check,
        record.pending.as_ref().map(|m| m.version.clone()),
        if key.is_some() { "present" } else { "none" }
    ));
    let mut updater = Updater::with_timing(current, record, place, timing);
    let verified = updater.record().pending.as_ref().and_then(release_of).and_then(|r| ft_update_win::check::verified_file(&folder, &r));
    let resumed = updater.resume(verified);
    let live = Live {
        updater,
        clock: Instant::now(),
        releases,
        user_agent: manifest::user_agent(opts.version),
        key,
        data_dir: data_dir.to_path_buf(),
        file,
        hwnd: hwnd.0 as isize,
        mailbox: Arc::new(Mutex::new(Vec::new())),
        working: false,
        worker: None,
        cancel: Arc::new(AtomicBool::new(false)),
    };
    LIVE.with(|l| *l.borrow_mut() = Some(live));
    run(resumed);
    // SAFETY: a timer on our own window; it goes with the window.
    if unsafe { SetTimer(Some(hwnd), UPDATE_TIMER, tick, None) } == 0 {
        log("update: the timer could not be set; checks on their own will not run");
    }
    tick_now();
}

/// What the update runs with: the one setting of a normal build, or a test build's overrides.
struct Setting {
    place: Place,
    timing: Timing,
    tick: u32,
    /// `None`: nothing reaches a network (a development build, a test build without a server of the test's own).
    releases: Option<String>,
    key: Option<[u8; 64]>,
}

/// A normal build: the one address, unless 03's gate found a development build, which reaches nothing.
#[cfg(not(feature = "desktop-tests"))]
fn setting(_data_dir: &Path, place: Place) -> Setting {
    let releases = (place != Place::Development).then(|| manifest::RELEASES.to_string());
    Setting { place, timing: Timing::default(), tick: TICK_MS, releases, key: PUBLIC_KEY }
}

/// A test build: no network unless the test file ([`TEST_FILE`]) names a loopback server; its other lines are
/// taken as they are, a line that is not one of them is logged.
#[cfg(feature = "desktop-tests")]
fn setting(data_dir: &Path, _place: Place) -> Setting {
    let mut s = Setting { place: Place::Development, timing: Timing::default(), tick: TICK_MS, releases: None, key: PUBLIC_KEY };
    let Ok(text) = std::fs::read_to_string(data_dir.join(TEST_FILE)) else {
        log(&format!("update: no {TEST_FILE}: a test build reaches no network"));
        return s;
    };
    let mut installed = false;
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        match line.split_once('\t').unwrap_or((line, "")) {
            ("url", url) if is_loopback(url) => s.releases = Some(url.to_string()),
            ("url", _) => log(&format!("update: {TEST_FILE}: the url is not a loopback address; refused, no network")),
            ("key", hex) => match ft_update_core::hex::decode(hex).and_then(|v| <[u8; 64]>::try_from(v).ok()) {
                Some(k) => s.key = Some(k),
                None => log(&format!("update: {TEST_FILE}: the key is not 64 bytes of hex; the build's own stays")),
            },
            ("fast", _) => {
                s.timing = FAST;
                s.tick = FAST_TICK_MS;
            }
            ("installed", _) => installed = true,
            _ => log(&format!("update: {TEST_FILE}: a line not understood")),
        }
    }
    if s.releases.is_some() {
        s.place = if installed { Place::Installed } else { Place::Elsewhere };
    }
    log(&format!("update: {TEST_FILE} read; the test's server, key or clock stand in; network {}", if s.releases.is_some() { "to the test's server" } else { "none" }));
    s
}

/// `http://127.x.x.x[:port]/...` or `http://localhost[:port]/...`, the only addresses a test build may reach.
#[cfg(feature = "desktop-tests")]
fn is_loopback(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("http://") else { return false };
    let host = rest.split(['/', '?', ':']).next().unwrap_or("");
    host.eq_ignore_ascii_case("localhost") || host.starts_with("127.")
}

/// Test builds only: what would have been started, written to the data folder's `desk-handed.txt` the way
/// `pr9::hand` does, for a moment with no app yet (the install at start).
#[cfg(feature = "desktop-tests")]
fn hand_in(data_dir: &Path, kind: &str, what: &str) -> bool {
    use std::io::Write;
    let line = format!("{kind}\t{}\n", what.replace('\\', "\\\\").replace('\n', "\\n"));
    std::fs::OpenOptions::new().create(true).append(true).open(data_dir.join("desk-handed.txt")).and_then(|mut f| f.write_all(line.as_bytes())).is_ok()
}

fn on_off(b: bool) -> &'static str {
    if b { "on" } else { "off" }
}

fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Runs `f` on the policy and returns its steps; nothing of the app is called while the state is borrowed.
fn drive(f: impl FnOnce(&mut Updater, u64) -> Vec<Step>) -> Vec<Step> {
    let now = now_secs();
    LIVE.with(|l| l.borrow_mut().as_mut().map(|live| f(&mut live.updater, now))).unwrap_or_default()
}

/// The timer: anything a thread brought back first, then the policy's tick.
pub(super) fn tick() {
    drain();
    tick_now();
}

fn tick_now() {
    let uptime = super::with(|a| a.start.elapsed().as_secs()).unwrap_or(0);
    run(drive(|u, now| u.tick(now, uptime)));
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
    run_for(steps, true);
}

/// `asked`: an installer among the steps is one the person asked for with 重新启动以更新.
fn run_for(steps: Vec<Step>, asked: bool) {
    for step in steps {
        match step {
            Step::Check => start_check(),
            Step::Download(release) => start_download(release),
            Step::Install(release, file) => install(&release.version, &file, asked),
            Step::InstallTimedOut => {
                if !SESSION_ENDING.load(Ordering::SeqCst) {
                    super::with(|a| a.plugins.resume());
                }
            }
            Step::InstallAtExit(release, file) => install_at_exit(&release.version, &file),
            Step::Save => {
                let _ = save();
            }
            Step::Notify(text) => super::show_notice(&text),
            Step::Refresh => refresh(),
        }
    }
    arm_idle_timer();
}

/// Separate from the minute timer. Recomputing the remaining wait also handles a switch
/// edit, a check that held the ready file, and a stale WM_TIMER after cancellation.
fn arm_idle_timer() {
    let Some((hwnd, wait)) = LIVE.with(|l| {
        let mut state = l.borrow_mut();
        let live = state.as_mut()?;
        let wait = live.updater.idle_wait(live.clock.elapsed(), ft_update_win::crypto::random_u32);
        Some((HWND(live.hwnd as *mut _), wait))
    }) else { return };
    // SAFETY: a dedicated timer on our own message window, with no callback.
    unsafe {
        match wait {
            Some(d) if !SESSION_ENDING.load(Ordering::SeqCst) => {
                if SetTimer(Some(hwnd), IDLE_TIMER, (d.as_millis() as u32).max(1), None) == 0 {
                    log("update: could not set idle timer");
                }
            }
            _ => { let _ = KillTimer(Some(hwnd), IDLE_TIMER); }
        }
    }
}

pub(super) fn idle_tick() {
    if SESSION_ENDING.load(Ordering::SeqCst) {
        return;
    }
    let steps = LIVE.with(|l| {
        let mut state = l.borrow_mut();
        let Some(live) = state.as_mut() else { return Vec::new() };
        live.updater.idle_tick(now_secs(), live.clock.elapsed(), activity)
    });
    run_for(steps, false);
}

fn activity() -> Activity {
    unsafe extern "system" fn hidden(hwnd: HWND, _: LPARAM) -> BOOL {
        // SAFETY: a visibility query on the handle being enumerated.
        BOOL::from(!unsafe { IsWindowVisible(hwnd) }.as_bool())
    }

    let Some((shown, action, plugin)) = super::with(|a| {
        (a.surface.shown().is_some(), a.session.has_pending_actions() || a.pending_take.is_some(), a.plugins.busy())
    }) else { return Activity::default() };
    let h = super::handles();
    let mut last = LASTINPUTINFO { cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    // SAFETY: synchronous queries, no retained pointers. Enumerate our UI thread for menus,
    // dialogs and tool windows too. The screenshot helper owns a hidden top-level control
    // window for its lifetime (ft-screenshot's control_window), including between frames.
    unsafe {
        let window = shown || settings::open_window().is_some() || super::notes::holds_update()
            || [h.input, h.history, h.notice].into_iter().any(|w| IsWindowVisible(w).as_bool())
            || !EnumThreadWindows(GetCurrentThreadId(), Some(hidden), LPARAM(0)).as_bool();
        let screenshot = FindWindowW(w!("FinalTools.Screenshot"), None).is_ok();
        let input = GetLastInputInfo(&mut last).as_bool().then(|| (GetTickCount(), last.dwTime));
        Activity { input, window, action, plugin, screenshot }
    }
}

/// The pages and the input window's bar follow the state, and a test build writes it.
fn refresh() {
    settings::more::refresh();
    super::gui::refresh();
    super::renew::program_moved();
    super::write_test_state();
}

/// The releases address, or the arrival that stands for a step refused: this build reaches nothing (rule 2).
fn endpoint(refused: impl FnOnce() -> Arrived) -> Option<String> {
    let releases = LIVE.with(|l| l.borrow().as_ref().and_then(|live| live.releases.clone()));
    if releases.is_none() {
        log("update: a network step in a build that reaches nothing: refused");
        LIVE.with(|l| {
            if let Some(live) = l.borrow_mut().as_mut() {
                live.mailbox.lock().unwrap_or_else(|e| e.into_inner()).push(refused());
            }
        });
    }
    releases
}

/// The check on a thread of its own; its outcome comes back through the mailbox.
fn start_check() {
    let Some(releases) = endpoint(|| Arrived::Checked(CheckOutcome::Unreachable, "no network in this build".into())) else {
        return;
    };
    let Some((url, agent, key, mailbox, hwnd)) = LIVE.with(|l| {
        let mut l = l.borrow_mut();
        let live = l.as_mut()?;
        if live.working {
            return None;
        }
        live.working = true;
        Some((manifest::manifest_url(&releases), live.user_agent.clone(), live.key, live.mailbox.clone(), live.hwnd))
    }) else {
        return;
    };
    let work = move || {
        let done = ft_update_win::check::check(&url, &agent, key.as_ref());
        deliver(&mailbox, hwnd, Arrived::Checked(done.outcome, done.detail));
    };
    match std::thread::Builder::new().name("ft-update-check".into()).spawn(work) {
        Ok(handle) => keep_worker(handle),
        Err(e) => {
            log(&format!("update: the check thread could not start ({e})"));
            LIVE.with(|l| {
                if let Some(live) = l.borrow_mut().as_mut() {
                    live.working = false;
                    live.mailbox.lock().unwrap_or_else(|e| e.into_inner()).push(Arrived::Checked(CheckOutcome::Unreachable, "no thread".into()));
                }
            });
        }
    }
}

fn keep_worker(handle: JoinHandle<()>) {
    LIVE.with(|l| {
        if let Some(live) = l.borrow_mut().as_mut() {
            live.worker = Some(handle);
        }
    });
}

/// The Windows session is ending: from here on no installer is started, not at exit and not by a button; the file
/// waits in the record for the next start.
pub(super) fn session_ending() {
    if !SESSION_ENDING.swap(true, Ordering::SeqCst) {
        log("update: the Windows session ends; no installer is started; a downloaded file waits for the next start");
    }
}

/// The person's 退出, before the windows go: a downloaded file is installed as FinalTools exits when
/// 自动安装更新（闲置或退出时） is on, never while the Windows session is ending.
pub(super) fn at_exit() {
    if SESSION_ENDING.load(Ordering::SeqCst) {
        return;
    }
    run(drive(|u, _| u.at_exit()));
}

/// At exit: a download under way is stopped and its thread given [`STOP_WITHIN`] to end, then every partial file
/// goes. Nothing else of the update is touched; the next run reads `update.json` as it was last written.
pub(super) fn stop() {
    let Some((cancel, worker, folder)) = LIVE.with(|l| {
        let mut l = l.borrow_mut();
        let live = l.as_mut()?;
        Some((live.cancel.clone(), live.worker.take(), installer::folder(&live.data_dir)))
    }) else {
        return;
    };
    cancel.store(true, Ordering::SeqCst);
    if let Some(handle) = worker {
        let until = Instant::now() + STOP_WITHIN;
        while !handle.is_finished() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(20));
        }
        if handle.is_finished() {
            let _ = handle.join();
        } else {
            log("update: a transfer did not stop in time; left to the process's end");
        }
    }
    let gone = ft_update_win::check::remove_partials(&folder);
    if gone > 0 {
        log(&format!("update: {gone} partial download(s) removed at exit"));
    }
}

/// How long the exit waits for a transfer to stop.
const STOP_WITHIN: Duration = Duration::from_secs(2);

/// The download on a thread of its own, into the data folder's `updates`.
fn start_download(release: Release) {
    let Some(releases) = endpoint(|| Arrived::Downloaded(Err(DownloadFailure::Fetch), "no network in this build".into())) else {
        return;
    };
    let Some((url, agent, folder, mailbox, hwnd, cancel)) = LIVE.with(|l| {
        let mut l = l.borrow_mut();
        let live = l.as_mut()?;
        if live.working {
            return None;
        }
        live.working = true;
        Some((manifest::installer_url(&releases, &release.version), live.user_agent.clone(), installer::folder(&live.data_dir), live.mailbox.clone(), live.hwnd, live.cancel.clone()))
    }) else {
        return;
    };
    let work = move || {
        let done = ft_update_win::check::download(&url, &agent, &release, &folder, &cancel);
        deliver(&mailbox, hwnd, Arrived::Downloaded(done.outcome, done.detail));
    };
    match std::thread::Builder::new().name("ft-update-download".into()).spawn(work) {
        Ok(handle) => keep_worker(handle),
        Err(e) => {
            log(&format!("update: the download thread could not start ({e})"));
            LIVE.with(|l| {
                if let Some(live) = l.borrow_mut().as_mut() {
                    live.working = false;
                    live.mailbox.lock().unwrap_or_else(|e| e.into_inner()).push(Arrived::Downloaded(Err(DownloadFailure::Fetch), "no thread".into()));
                }
            });
        }
    }
}

/// On the thread: the result into the mailbox, then a post to the window; a failed post is picked up by the next
/// mailbox drain.
fn deliver(mailbox: &Mutex<Vec<Arrived>>, hwnd: isize, arrived: Arrived) {
    mailbox.lock().unwrap_or_else(|e| e.into_inner()).push(arrived);
    // SAFETY: posting a message with no pointers to the launcher window.
    let _ = unsafe { PostMessageW(Some(HWND(hwnd as *mut _)), WM_UPDATE, WPARAM(0), LPARAM(0)) };
}

/// 重新启动以更新: starts the verified installer silently; it closes FinalTools itself and starts the new version at
/// its end (decision 15). A test build records what it would have started and starts nothing.
fn install(version: &Version, file: &Path, asked: bool) {
    let Some(data_dir) = LIVE.with(|l| l.borrow().as_ref().map(|live| live.data_dir.clone())) else { return };
    let log_file = installer::log_file(&data_dir);
    if SESSION_ENDING.load(Ordering::SeqCst) {
        log(&format!("update: installer {version} not started: the Windows session ends"));
        run(drive(|u, now| u.install_started(now, false)));
        return;
    }
    // 11-notes' REQ-1136 and SAFE-1107: the installer closes this program, so a note that cannot be saved holds an update that
    // nobody asked for, and the person decides about one they did.
    if !(if asked { super::notes::may_update() } else { super::notes::flush(super::FLUSH_WITHIN) }) {
        log(&format!("update: installer {version} not started: a note is not saved"));
        if asked {
            super::renew::called_off();
        }
        run(drive(|u, now| u.install_started(now, false)));
        return;
    }
    leave_note(&data_dir, version, if asked { Follows::Asked } else { Follows::Unasked });
    // The plug-ins that run in the background end by themselves, before they are ended with this program.
    super::with(|a| a.plugins.end_all());
    // As at a start: another start while it runs leaves it alone.
    #[cfg(not(feature = "desktop-tests"))]
    let mark = LIVE.with(|l| l.borrow().as_ref().and_then(|live| instance::begin_install(&live.data_dir)));
    #[cfg(not(feature = "desktop-tests"))]
    let ok = match ft_update_win::installer::start(file, &log_file) {
        Ok(setup) => {
            log(&format!("update: installer {version} started (process {}); FinalTools will be closed by it", setup.id()));
            hand_mark(mark, &setup);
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
    if !ok {
        take_note_back(&data_dir);
        super::with(|a| a.plugins.resume());
    }
    run(drive(|u, now| u.install_started(now, ok)));
}

/// 退出 with a downloaded file: the installer is started silently and told not to start the new version
/// (`/NOSTART=1`); FinalTools goes on exiting, and nothing is reported back. The file stays in the record: should the
/// installer not run, the next start installs it.
fn install_at_exit(version: &Version, file: &Path) {
    let Some(data_dir) = LIVE.with(|l| l.borrow().as_ref().map(|live| live.data_dir.clone())) else { return };
    let log_file = installer::log_file(&data_dir);
    leave_note(&data_dir, version, Follows::Unasked);
    #[cfg(not(feature = "desktop-tests"))]
    match ft_update_win::installer::start_at_exit(file, &log_file) {
        Ok(pid) => log(&format!("update: installer {version} started at exit (process {pid}); it does not start FinalTools")),
        Err(e) => {
            log(&format!("update: the installer {version} could not be started at exit ({e}); it waits for the next start"));
            take_note_back(&data_dir);
        }
    }
    #[cfg(feature = "desktop-tests")]
    {
        log(&format!("update: installer {version} would start at exit (test build)"));
        super::pr9::hand("install-at-exit", &format!("{}\t{}", file.display(), installer::args_at_exit(&log_file).join("\t")));
    }
}

/// `update.json` as the policy holds it; the policy hears whether it was written (rule 3).
fn save() -> std::io::Result<()> {
    let Some((file, text)) = LIVE.with(|l| l.borrow().as_ref().map(|live| (live.file.clone(), record::encode(live.updater.record())))) else {
        return Ok(());
    };
    let r = write_record(&file, &text);
    let ok = r.is_ok();
    LIVE.with(|l| {
        if let Some(live) = l.borrow_mut().as_mut() {
            live.updater.saved(ok);
        }
    });
    r
}

fn write_record(file: &Path, text: &str) -> std::io::Result<()> {
    let r = ft_win_common::files::write_replace(file, text);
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

/// The 常规 page: one switch clicked. The record with the new switch is written first; only then does the policy
/// take the switch (rule 3): a write that fails leaves the switch, the phase and everything else as they were, and
/// the page says so.
pub(super) fn switches_apply(edit: UpdateEdit) -> Result<Switches, String> {
    let not_saved = || settings::general::text::NOT_SAVED.to_string();
    let old = switches_current().ok_or_else(not_saved)?;
    let mut new = old;
    match edit {
        UpdateEdit::AutoCheck(on) => new.auto_check = on,
        UpdateEdit::InstallOnExit(on) => new.install_on_exit = on,
    }
    let Some((file, text)) = LIVE.with(|l| l.borrow().as_ref().map(|live| (live.file.clone(), record::encode(&live.updater.record_with(new))))) else {
        return Err(not_saved());
    };
    if write_record(&file, &text).is_err() {
        return Err(not_saved());
    }
    log(&format!("update: 自动检查更新 {}, 自动安装更新（闲置或退出时） {}", on_off(new.auto_check), on_off(new.install_on_exit)));
    let steps = drive(|u, _| {
        u.saved(true);
        u.set_switches(new)
    });
    run(steps);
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

/// What the input window's bar shows of it (`renew`). Asked for with every frame, also with one drawn while the state is in
/// use: that one does without.
pub(super) fn bar() -> Option<Program> {
    LIVE.with(|l| {
        let state = l.try_borrow().ok()?;
        let live = state.as_ref()?;
        // As much as is in the file so far; the whole is not here before it is checked.
        let so_far = |r: &Release| {
            let part = installer::folder(&live.data_dir).join(format!("{}{}", r.file, installer::PART));
            std::fs::metadata(part).map_or(0, |m| m.len()).min(r.size)
        };
        Some(match live.updater.bar()? {
            Bar::Checking => Program::Checking,
            Bar::Offer { release: r, file } => {
                let (here, all) = match file {
                    Has::Nothing => (0, r.size),
                    Has::Part => (so_far(r), r.size),
                    Has::All => (r.size, r.size),
                };
                Program::Offer { version: r.version.to_string(), here, all }
            }
            Bar::Fetching(r) => Program::Fetching { here: so_far(r), all: r.size },
            Bar::Restarting => Program::Restarting,
        })
    })
}

/// Why the last download or install came to nothing.
pub(super) fn failure() -> Option<String> {
    let now = now_secs();
    LIVE.with(|l| l.borrow().as_ref().filter(|live| live.updater.failed()).map(|live| live.updater.status(now).line))
}

/// The 关于 page: one of its buttons pressed.
pub(super) fn act(act: UpdateAct) -> UpdateNow {
    match act {
        UpdateAct::Check => {
            log("update: 检查更新 clicked");
            run(drive(|u, _| u.check_asked()));
        }
        UpdateAct::Install => {
            log("update: 重新启动以更新 clicked");
            run(drive(|u, now| u.install_asked(now)));
        }
        UpdateAct::OpenPage => {
            let now = now_secs();
            // The page is the browser's business, not a request of this program: a build that reaches nothing still
            // names the real one.
            let url = LIVE.with(|l| l.borrow().as_ref().map(|live| manifest::release_page(live.releases.as_deref().unwrap_or(manifest::RELEASES), live.updater.status(now).page.flatten().as_ref())));
            let Some(url) = url else { return current() };
            let opened = super::with(|a| a.system.clone()).is_some_and(|s| s.open_address(&url) == ft_actions_core::action::Outcome::Done);
            log(&format!("update: 打开下载页面 {}", if opened { "opened" } else { "failed" }));
            let line = if opened { text::OPENED } else { text::OPEN_FAILED };
            return UpdateNow { line: line.to_string(), ..current() };
        }
    }
    current()
}

/// Test builds only: `update\t<自动检查更新>\t<自动安装更新>\t<phase>\t<check button>\t<install button>\t<page button>\t<line>`,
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
                on_off(sw.install_on_exit),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_start_follows_a_recent_click_or_an_update_on_its_own_for_this_version() {
        for (text, by) in [
            ("0.7.0\t1000\n", Some(Follows::Asked)),
            ("0.7.0\t100\n", Some(Follows::Asked)),
            ("0.7.0\t99\n", None),
            ("0.7.0\t1001\n", None),
            ("0.6.0\t1000\n", None),
            ("0.7.0\t1000\tunasked\n", Some(Follows::Unasked)),
            ("0.7.0\t1\tunasked\n", Some(Follows::Unasked)),
            ("0.6.0\t1000\tunasked\n", None),
            ("0.7.0\t1000\tother\n", None),
            ("0.7.0\t1000\tunasked\tmore\n", None),
            ("0.7.0", None),
            ("", None),
        ] {
            assert_eq!(follows(text, "0.7.0", 1000), by, "{text:?}");
        }
    }

    #[test]
    fn the_note_is_read_once() {
        // A folder this test made: one that is there already is somebody's.
        let dir = (0..100)
            .map(|n| std::env::temp_dir().join(format!("ft-update-show-{}-{n}", std::process::id())))
            .find(|dir| std::fs::create_dir(dir).is_ok())
            .expect("a new folder");
        assert_eq!(follows_update("0.7.0", &dir), None);
        for by in [Follows::Asked, Follows::Unasked] {
            leave_note(&dir, &Version::parse("0.7.0").unwrap(), by);
            assert_eq!(follows_update("0.7.0", &dir), Some(by));
            assert_eq!(follows_update("0.7.0", &dir), None);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
