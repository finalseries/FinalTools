//! When a check is due, what its result means, when a found update is downloaded and installed, and what the 关于
//! page says: one state machine, driven by the app with plain numbers (seconds) and answered with steps to run.
//! Nothing here keeps time, reaches a network or starts a program; the app does those and reports back.
//!
//! The rules (plan.md sections 4 and 5, the owner's decisions 5, 6 and 15):
//! - A check on its own only while 自动检查更新 is on: 3 minutes after start when the last check is older than a day
//!   or there was none, then once a day. Off means no step that reaches the network, ever. 检查更新 on 关于 is one check
//!   on demand, and a retry of a version that did not verify.
//! - A manifest naming a version no newer than the running one is "up to date"; one that did not verify is remembered
//!   and not downloaded again on its own.
//! - A found update is downloaded on its own only with 发现新版本时自动安装 on and only in an installed copy; it is
//!   installed only when FinalTools is not in use and the person has been idle for a while. 立即安装 downloads and
//!   installs right away. Otherwise the person is told once per found version.
//! - A download whose hash is wrong is deleted and that version is not retried on its own; a download cut is retried
//!   an hour later; an installer that did not close FinalTools within [`INSTALL_TIMEOUT_SECS`] counts as failed.

use std::path::{Path, PathBuf};

use ft_common::pathkey::PathKey;

use crate::manifest::Release;
use crate::record::{LastResult, Record, Switches};
use crate::text;
use crate::version::Version;

/// How long after start the first check waits.
pub const FIRST_CHECK_AFTER_SECS: u64 = 3 * 60;
pub const CHECK_EVERY_SECS: u64 = 24 * 60 * 60;
/// How long the person must have been idle (no keyboard or mouse input) before an automatic install.
pub const IDLE_BEFORE_INSTALL_SECS: u64 = 2 * 60;
/// A download that was cut is tried again after this.
pub const RETRY_DOWNLOAD_AFTER_SECS: u64 = 60 * 60;
/// An installer that has not closed FinalTools by then did not run.
pub const INSTALL_TIMEOUT_SECS: u64 = 3 * 60;

/// The waits, in seconds. [`Timing::default`] is the five constants above; a test build may be started with shorter
/// ones, so a desktop test sees a whole flow in seconds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Timing {
    pub first_check: u64,
    pub check_every: u64,
    pub idle_before_install: u64,
    pub retry_download: u64,
    pub install_timeout: u64,
}

impl Default for Timing {
    fn default() -> Timing {
        Timing {
            first_check: FIRST_CHECK_AFTER_SECS,
            check_every: CHECK_EVERY_SECS,
            idle_before_install: IDLE_BEFORE_INSTALL_SECS,
            retry_download: RETRY_DOWNLOAD_AFTER_SECS,
            install_timeout: INSTALL_TIMEOUT_SECS,
        }
    }
}

/// Where this copy runs: only an installed copy installs updates on its own, so two copies never come of one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// `%LOCALAPPDATA%\Programs\FinalTools\finaltools.exe`, the installer's folder.
    Installed,
    /// A loose copy, a development build or a run with `--data-dir`.
    Elsewhere,
}

/// The place of this copy: installed when its executable is the installer's and it is neither a development build
/// (03's gate) nor a run on another data folder.
pub fn place(exe: Option<&Path>, local_app_data: &Path, dev_build: bool, data_dir_given: bool) -> Place {
    if dev_build || data_dir_given {
        return Place::Elsewhere;
    }
    let Some(exe) = exe else { return Place::Elsewhere };
    let installed = local_app_data.join("Programs").join("FinalTools").join("finaltools.exe");
    if PathKey::from_windows_path(&exe.to_string_lossy()) == PathKey::from_windows_path(&installed.to_string_lossy()) {
        Place::Installed
    } else {
        Place::Elsewhere
    }
}

/// What a check came back with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CheckOutcome {
    /// A verified manifest (whatever version it names; the policy compares).
    Found(Release),
    /// No manifest: the project has no release yet (404).
    None,
    /// No connection, no name, a timeout, a cut.
    Unreachable,
    /// Another status than 200 or 404.
    Http(u32),
    /// The body was not a manifest, or its signature did not verify; the version when the body named one.
    Unverifiable { version: Option<Version> },
    /// This build carries no public key: nothing can be verified.
    NoKey,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DownloadFailure {
    /// The file's SHA-256 is not the manifest's; the file is gone.
    Hash,
    /// The transfer failed; nothing kept.
    Fetch,
}

/// Where the update stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Phase {
    Idle,
    Checking { manual: bool },
    /// A newer, verified release is known; nothing downloaded.
    Found(Release),
    Downloading { release: Release, manual: bool },
    /// The installer is in `file`, its hash checked.
    Ready { release: Release, file: PathBuf, manual: bool },
    /// The installer was started at `since`; it closes FinalTools.
    Installing { release: Release, since: u64 },
}

/// What the app runs for the policy, in order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    /// Fetch and verify the manifest, then report with [`Updater::checked`].
    Check,
    /// Fetch the installer into the updates folder and check its hash, then report with [`Updater::downloaded`].
    Download(Release),
    /// Start the installer, then report with [`Updater::install_started`].
    Install(Release, PathBuf),
    /// Write `update.json`.
    Save,
    /// Tell the person, once.
    Notify(String),
    /// The 关于 page shows something new.
    Refresh,
}

/// What the 关于 page shows and offers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Status {
    pub line: String,
    pub can_check: bool,
    pub can_install: bool,
    /// The download page to offer: of this version, or of the latest release when `None`.
    pub page: Option<Option<Version>>,
}

/// The last failure of a download or an install, shown until the next step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Trouble {
    Hash,
    Download,
    Install,
}

#[derive(Debug)]
pub struct Updater {
    current: Version,
    record: Record,
    place: Place,
    phase: Phase,
    trouble: Option<Trouble>,
    /// The version the person was told about in this run.
    notified: Option<Version>,
    /// No download of the found release before this time (a cut download).
    retry_download_at: Option<u64>,
    timing: Timing,
}

impl Updater {
    pub fn new(current: Version, record: Record, place: Place) -> Updater {
        Updater::with_timing(current, record, place, Timing::default())
    }

    pub fn with_timing(current: Version, record: Record, place: Place, timing: Timing) -> Updater {
        Updater { current, record, place, phase: Phase::Idle, trouble: None, notified: None, retry_download_at: None, timing }
    }

    pub fn timing(&self) -> Timing {
        self.timing
    }

    pub fn current(&self) -> Version {
        self.current
    }

    pub fn record(&self) -> &Record {
        &self.record
    }

    pub fn switches(&self) -> Switches {
        self.record.switches
    }

    pub fn place(&self) -> Place {
        self.place
    }

    pub fn phase(&self) -> &Phase {
        &self.phase
    }

    /// A switch changed on the 常规 page (or in the file): saved; a found release is downloaded when automatic
    /// install was just allowed.
    pub fn set_switches(&mut self, s: Switches) -> Vec<Step> {
        if s == self.record.switches {
            return Vec::new();
        }
        self.record.switches = s;
        let mut steps = vec![Step::Save];
        steps.extend(self.auto_download(None));
        steps.push(Step::Refresh);
        steps
    }

    /// The found release goes to download when automatic install is on and allowed here, and no retry wait holds it.
    fn auto_download(&mut self, now: Option<u64>) -> Vec<Step> {
        let Phase::Found(r) = &self.phase else { return Vec::new() };
        if !(self.record.switches.auto_install && self.place == Place::Installed) {
            return Vec::new();
        }
        if let (Some(at), Some(now)) = (self.retry_download_at, now) {
            if now < at {
                return Vec::new();
            }
        }
        let r = r.clone();
        self.phase = Phase::Downloading { release: r.clone(), manual: false };
        vec![Step::Download(r)]
    }

    /// Whether a check on its own is due: the switch on, nothing under way, the start wait over, the last check a day
    /// old or absent.
    fn check_due(&self, now: u64, uptime: u64) -> bool {
        if !self.record.switches.auto_check || uptime < self.timing.first_check {
            return false;
        }
        if !matches!(self.phase, Phase::Idle | Phase::Found(_)) {
            return false;
        }
        match self.record.last_check {
            None => true,
            Some(t) => now >= t.saturating_add(self.timing.check_every) || now < t,
        }
    }

    /// Once a minute or so: `now` in seconds since the epoch, `uptime` since the program started, `user_idle` since
    /// the last keyboard or mouse input, `in_use` when a window of FinalTools shows or something of it runs.
    pub fn tick(&mut self, now: u64, uptime: u64, user_idle: u64, in_use: bool) -> Vec<Step> {
        let mut steps = Vec::new();
        if let Phase::Installing { since, .. } = &self.phase {
            if now >= since.saturating_add(self.timing.install_timeout) {
                // The installer did not close FinalTools: whatever it did, this copy goes on.
                self.phase = Phase::Idle;
                self.trouble = Some(Trouble::Install);
                steps.push(Step::Refresh);
            }
        }
        if let Phase::Ready { release, file, manual: false } = &self.phase {
            if self.record.switches.auto_install && self.place == Place::Installed && !in_use && user_idle >= self.timing.idle_before_install {
                let (r, f) = (release.clone(), file.clone());
                steps.push(Step::Install(r, f));
                return steps;
            }
        }
        steps.extend(self.auto_download(Some(now)));
        if self.check_due(now, uptime) {
            self.phase = Phase::Checking { manual: false };
            steps.push(Step::Check);
        }
        steps
    }

    /// 检查更新: one check now, unless one is under way or an install is; a version that did not verify is forgiven.
    pub fn check_asked(&mut self) -> Vec<Step> {
        if !matches!(self.phase, Phase::Idle | Phase::Found(_)) {
            return Vec::new();
        }
        self.record.failed_version = None;
        self.trouble = None;
        self.phase = Phase::Checking { manual: true };
        vec![Step::Check, Step::Refresh]
    }

    /// The check's result.
    pub fn checked(&mut self, now: u64, outcome: CheckOutcome) -> Vec<Step> {
        let Phase::Checking { manual } = self.phase else { return Vec::new() };
        self.record.last_check = Some(now);
        self.phase = Phase::Idle;
        let mut steps = Vec::new();
        match outcome {
            CheckOutcome::Found(r) if r.version <= self.current => self.record.last_result = Some(LastResult::UpToDate),
            CheckOutcome::Found(r) if self.record.failed_version.as_deref() == Some(r.version.to_string().as_str()) => {
                self.record.last_result = Some(LastResult::Unverifiable);
            }
            CheckOutcome::Found(r) => {
                self.record.last_result = Some(LastResult::Found { version: r.version.to_string() });
                self.phase = Phase::Found(r.clone());
                self.retry_download_at = None;
                let downloading = self.auto_download(Some(now));
                if downloading.is_empty() && !manual && self.notified != Some(r.version) {
                    self.notified = Some(r.version);
                    steps.push(Step::Notify(text::notice(&r.version)));
                }
                steps.extend(downloading);
            }
            CheckOutcome::None => self.record.last_result = Some(LastResult::UpToDate),
            CheckOutcome::Unreachable => self.record.last_result = Some(LastResult::Unreachable),
            CheckOutcome::Http(status) => self.record.last_result = Some(LastResult::Http { status }),
            CheckOutcome::Unverifiable { version } => {
                self.record.last_result = Some(LastResult::Unverifiable);
                self.record.failed_version = version.map(|v| v.to_string());
            }
            CheckOutcome::NoKey => self.record.last_result = Some(LastResult::Unverifiable),
        }
        steps.insert(0, Step::Save);
        steps.push(Step::Refresh);
        steps
    }

    /// The download's result.
    pub fn downloaded(&mut self, now: u64, result: Result<PathBuf, DownloadFailure>) -> Vec<Step> {
        let Phase::Downloading { release, manual } = self.phase.clone() else { return Vec::new() };
        match result {
            Ok(file) => {
                self.phase = Phase::Ready { release: release.clone(), file: file.clone(), manual };
                if manual {
                    return vec![Step::Install(release, file), Step::Refresh];
                }
                vec![Step::Refresh]
            }
            Err(DownloadFailure::Hash) => {
                self.record.failed_version = Some(release.version.to_string());
                self.phase = Phase::Idle;
                self.trouble = Some(Trouble::Hash);
                vec![Step::Save, Step::Refresh]
            }
            Err(DownloadFailure::Fetch) => {
                self.phase = Phase::Found(release);
                self.retry_download_at = Some(now.saturating_add(self.timing.retry_download));
                self.trouble = Some(Trouble::Download);
                vec![Step::Refresh]
            }
        }
    }

    /// 立即安装: the found release is downloaded and installed; a downloaded one is installed.
    pub fn install_asked(&mut self) -> Vec<Step> {
        if self.place != Place::Installed {
            return Vec::new();
        }
        self.trouble = None;
        match self.phase.clone() {
            Phase::Found(r) => {
                self.phase = Phase::Downloading { release: r.clone(), manual: true };
                vec![Step::Download(r), Step::Refresh]
            }
            Phase::Ready { release, file, .. } => {
                self.phase = Phase::Ready { release: release.clone(), file: file.clone(), manual: true };
                vec![Step::Install(release, file), Step::Refresh]
            }
            _ => Vec::new(),
        }
    }

    /// Whether the installer process started. It closes FinalTools itself; see [`Updater::tick`] for one that does not.
    pub fn install_started(&mut self, now: u64, ok: bool) -> Vec<Step> {
        let Phase::Ready { release, file, .. } = self.phase.clone() else { return Vec::new() };
        if ok {
            self.phase = Phase::Installing { release, since: now };
        } else {
            self.phase = Phase::Ready { release, file, manual: false };
            self.trouble = Some(Trouble::Install);
        }
        vec![Step::Refresh]
    }

    /// Whether a found or downloaded release is known, for the status and the page link.
    fn known(&self) -> Option<&Release> {
        match &self.phase {
            Phase::Found(r) | Phase::Downloading { release: r, .. } | Phase::Ready { release: r, .. } | Phase::Installing { release: r, .. } => Some(r),
            Phase::Idle | Phase::Checking { .. } => None,
        }
    }

    /// What the 关于 page shows now.
    pub fn status(&self, now: u64) -> Status {
        let installed = self.place == Place::Installed;
        let known = self.known().map(|r| r.version);
        let mut line = match &self.phase {
            Phase::Checking { .. } => text::CHECKING.to_string(),
            Phase::Downloading { release, .. } => text::downloading(&release.version),
            Phase::Ready { release, manual: true, .. } => text::installing(&release.version),
            Phase::Ready { release, manual: false, .. } => text::ready(&release.version),
            Phase::Installing { release, .. } => text::installing(&release.version),
            Phase::Found(r) => {
                let mut s = text::found(&r.version);
                if !installed {
                    s.push_str(text::NOT_INSTALLED);
                } else if self.record.switches.auto_install {
                    s.push_str(text::AUTO_SOON);
                } else {
                    s.push_str(text::CLICK_TO_INSTALL);
                }
                s
            }
            Phase::Idle => match self.record.last_result.as_ref() {
                None => text::NEVER.to_string(),
                Some(LastResult::UpToDate) => text::up_to_date(now.saturating_sub(self.record.last_check.unwrap_or(now))),
                Some(LastResult::Found { version }) => format!("{}{}", text::found(&Version::parse(version).unwrap_or(self.current)), text::CLICK_TO_INSTALL),
                Some(LastResult::Unreachable) => text::UNREACHABLE.to_string(),
                Some(LastResult::Http { status }) => text::failed_http(*status),
                Some(LastResult::Unverifiable) if crate::key::PUBLIC_KEY.is_none() => text::NO_KEY.to_string(),
                Some(LastResult::Unverifiable) => text::UNVERIFIABLE.to_string(),
            },
        };
        if let Some(t) = self.trouble {
            line = match t {
                Trouble::Hash => text::HASH_FAILED.to_string(),
                Trouble::Download => format!("{}{}", text::DOWNLOAD_FAILED, line),
                Trouble::Install => text::INSTALL_FAILED.to_string(),
            };
        }
        let idle = matches!(self.phase, Phase::Idle | Phase::Found(_));
        let page = match (&self.phase, self.record.last_result.as_ref(), self.trouble) {
            _ if known.is_some() => Some(known),
            (_, _, Some(Trouble::Hash)) | (_, Some(LastResult::Unverifiable), _) => Some(self.record.failed_version.as_deref().and_then(Version::parse)),
            (Phase::Idle, Some(LastResult::Found { version }), _) => Some(Version::parse(version)),
            _ => None,
        };
        Status { line, can_check: idle, can_install: installed && matches!(self.phase, Phase::Found(_) | Phase::Ready { .. }), page }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manifest::{self, Manifest};
    use crate::{base64, hex};

    const DAY: u64 = CHECK_EVERY_SECS;
    const T0: u64 = 1_766_000_000;

    fn v(s: &str) -> Version {
        Version::parse(s).unwrap()
    }

    fn release(version: &str) -> Release {
        let m = Manifest { v: 1, version: version.into(), file: format!("FinalTools-{version}-Setup.exe"), size: 100, sha256: hex::encode(&[9; 32]), sig: base64::encode(&[1; 64]) };
        manifest::decode(&manifest::encode(&m)).unwrap()
    }

    fn fresh(place: Place) -> Updater {
        Updater::new(v("0.1.0"), Record::default(), place)
    }

    fn auto_install(place: Place) -> Updater {
        Updater::new(v("0.1.0"), Record { switches: Switches { auto_check: true, auto_install: true }, ..Record::default() }, place)
    }

    /// Runs the clock from `from` to `until` seconds of uptime, a tick a minute, idle and unused; the steps with their
    /// uptime.
    fn run(u: &mut Updater, from: u64, until: u64) -> Vec<(u64, Step)> {
        let mut out = Vec::new();
        let mut t = from;
        while t <= until {
            for s in u.tick(T0 + t, t, 10_000, false) {
                out.push((t, s));
            }
            t += 60;
        }
        out
    }

    #[test]
    fn place_is_installed_only_for_the_installers_executable() {
        let lad = Path::new(r"C:\Users\p\AppData\Local");
        let exe = Path::new(r"C:\Users\p\AppData\Local\Programs\FinalTools\finaltools.exe");
        assert_eq!(place(Some(exe), lad, false, false), Place::Installed);
        assert_eq!(place(Some(Path::new(r"c:\users\P\appdata\local\programs\finaltools\FINALTOOLS.EXE")), lad, false, false), Place::Installed, "the case does not count");
        assert_eq!(place(Some(Path::new(r"C:\Users\p\Downloads\finaltools.exe")), lad, false, false), Place::Elsewhere);
        assert_eq!(place(Some(exe), lad, true, false), Place::Elsewhere, "a development build");
        assert_eq!(place(Some(exe), lad, false, true), Place::Elsewhere, "another data folder");
        assert_eq!(place(None, lad, false, false), Place::Elsewhere);
    }

    #[test]
    fn the_first_check_comes_three_minutes_after_start_then_daily() {
        let mut u = fresh(Place::Installed);
        let steps = run(&mut u, 0, 170);
        assert!(steps.is_empty(), "{steps:?}");
        assert_eq!(u.tick(T0 + 180, 180, 0, true), vec![Step::Check], "due even while in use: a check disturbs nobody");
        assert_eq!(u.phase(), &Phase::Checking { manual: false });
        assert!(u.tick(T0 + 240, 240, 0, false).is_empty(), "nothing while the check runs");
        assert_eq!(u.checked(T0 + 190, CheckOutcome::None), vec![Step::Save, Step::Refresh]);
        assert_eq!(u.record().last_check, Some(T0 + 190));
        assert_eq!(u.record().last_result, Some(LastResult::UpToDate));
        assert_eq!(u.status(T0 + 250).line, "已是最新版本（1 分钟前检查）。");
        let steps = run(&mut u, 300, 190 + DAY - 60);
        assert!(steps.is_empty(), "{steps:?}");
        assert_eq!(u.tick(T0 + 190 + DAY, 190 + DAY, 0, false), vec![Step::Check]);
    }

    #[test]
    fn a_recent_check_from_an_earlier_run_waits_for_the_day_to_pass() {
        let record = Record { last_check: Some(T0 - 3600), ..Record::default() };
        let mut u = Updater::new(v("0.1.0"), record, Place::Installed);
        assert!(run(&mut u, 0, 600).is_empty());
        assert_eq!(u.tick(T0 + DAY - 3600, DAY, 0, false), vec![Step::Check]);
        // A clock set back: the stored time lies in the future, which counts as a day passed.
        let mut u = Updater::new(v("0.1.0"), Record { last_check: Some(T0 + 10 * DAY), ..Record::default() }, Place::Installed);
        assert_eq!(u.tick(T0 + 180, 180, 0, false), vec![Step::Check]);
    }

    #[test]
    fn with_the_switch_off_no_step_reaches_the_network() {
        let mut u = Updater::new(v("0.1.0"), Record { switches: Switches { auto_check: false, auto_install: true }, ..Record::default() }, Place::Installed);
        assert!(run(&mut u, 0, 3 * DAY).is_empty());
        assert_eq!(u.status(T0).line, text::NEVER);
        // Switched on: the next tick checks (the start wait is long over).
        assert_eq!(u.set_switches(Switches { auto_check: true, auto_install: true }), vec![Step::Save, Step::Refresh]);
        assert_eq!(u.tick(T0 + 3 * DAY, 3 * DAY, 0, false), vec![Step::Check]);
        // Switched off during a check: the result is still recorded, and nothing follows it.
        assert_eq!(u.set_switches(Switches { auto_check: false, auto_install: true }), vec![Step::Save, Step::Refresh]);
        assert_eq!(u.checked(T0 + 3 * DAY + 1, CheckOutcome::Found(release("0.1.1"))), vec![Step::Save, Step::Download(release("0.1.1")), Step::Refresh], "automatic install was on: the download runs");
        assert_eq!(u.set_switches(Switches { auto_check: false, auto_install: false }), vec![Step::Save, Step::Refresh]);
        assert_eq!(u.downloaded(T0 + 3 * DAY + 2, Ok(PathBuf::from("x.exe"))), vec![Step::Refresh]);
        assert!(run(&mut u, 3 * DAY + 60, 4 * DAY).is_empty(), "downloaded, but automatic install is off now: it waits for 立即安装");
        assert!(u.status(T0).can_install);
    }

    #[test]
    fn a_manifest_no_newer_than_this_version_is_up_to_date() {
        for same_or_older in ["0.1.0", "0.0.9", "0.0.10"] {
            let mut u = fresh(Place::Installed);
            u.tick(T0 + 180, 180, 0, false);
            assert_eq!(u.checked(T0 + 181, CheckOutcome::Found(release(same_or_older))), vec![Step::Save, Step::Refresh], "{same_or_older}");
            assert_eq!(u.record().last_result, Some(LastResult::UpToDate), "{same_or_older}");
            assert_eq!(u.phase(), &Phase::Idle);
        }
    }

    #[test]
    fn notify_only_tells_once_and_offers_install_and_the_page() {
        let mut u = fresh(Place::Installed);
        u.tick(T0 + 180, 180, 0, false);
        let steps = u.checked(T0 + 181, CheckOutcome::Found(release("0.1.1")));
        assert_eq!(steps, vec![Step::Save, Step::Notify("FinalTools 有新版本 0.1.1，可在设置的「关于」页安装。".into()), Step::Refresh]);
        let s = u.status(T0 + 200);
        assert_eq!(s.line, "发现新版本 0.1.1。点击「立即安装」后 FinalTools 会自动重启。");
        assert!(s.can_check && s.can_install);
        assert_eq!(s.page, Some(Some(v("0.1.1"))));
        // Found stays; nothing is downloaded on its own; the daily check runs again and tells nobody twice.
        assert!(run(&mut u, 240, 180 + DAY - 60).is_empty());
        assert_eq!(u.tick(T0 + 181 + DAY, 181 + DAY, 0, false), vec![Step::Check]);
        assert_eq!(u.checked(T0 + 182 + DAY, CheckOutcome::Found(release("0.1.1"))), vec![Step::Save, Step::Refresh]);
        assert_eq!(u.phase(), &Phase::Found(release("0.1.1")));
        // A newer one still: told again.
        u.tick(T0 + 182 + 2 * DAY, 182 + 2 * DAY, 0, false);
        let steps = u.checked(T0 + 183 + 2 * DAY, CheckOutcome::Found(release("0.1.2")));
        assert_eq!(steps[1], Step::Notify(text::notice(&v("0.1.2"))));
        // A manual check that finds it tells nothing: the person is looking at the page.
        let mut u = fresh(Place::Installed);
        assert_eq!(u.check_asked(), vec![Step::Check, Step::Refresh]);
        assert_eq!(u.status(T0).line, text::CHECKING);
        assert!(!u.status(T0).can_check);
        assert_eq!(u.checked(T0, CheckOutcome::Found(release("0.1.1"))), vec![Step::Save, Step::Refresh]);
    }

    #[test]
    fn install_now_downloads_then_installs_whatever_is_going_on() {
        let mut u = fresh(Place::Installed);
        u.check_asked();
        u.checked(T0, CheckOutcome::Found(release("0.1.1")));
        assert_eq!(u.install_asked(), vec![Step::Download(release("0.1.1")), Step::Refresh]);
        assert_eq!(u.status(T0).line, "正在下载 0.1.1…");
        assert!(u.install_asked().is_empty() && u.check_asked().is_empty(), "nothing twice");
        assert!(u.tick(T0 + 60, 60, 0, true).is_empty());
        let file = PathBuf::from(r"C:\d\updates\FinalTools-0.1.1-Setup.exe");
        assert_eq!(u.downloaded(T0 + 5, Ok(file.clone())), vec![Step::Install(release("0.1.1"), file.clone()), Step::Refresh], "asked by hand: no idle wait, in use or not");
        assert_eq!(u.status(T0 + 5).line, "正在安装 0.1.1，FinalTools 将重新启动。");
        assert_eq!(u.install_started(T0 + 6, true), vec![Step::Refresh]);
        assert_eq!(u.phase(), &Phase::Installing { release: release("0.1.1"), since: T0 + 6 });
        assert!(!u.status(T0 + 7).can_check && !u.status(T0 + 7).can_install);
        // The installer should have closed this copy; when it has not after the timeout, that is a failure.
        assert!(u.tick(T0 + 6 + INSTALL_TIMEOUT_SECS - 1, 500, 0, false).is_empty());
        assert_eq!(u.tick(T0 + 6 + INSTALL_TIMEOUT_SECS, 500, 0, false), vec![Step::Refresh]);
        assert_eq!(u.status(T0 + 400).line, text::INSTALL_FAILED);
        assert_eq!(u.phase(), &Phase::Idle);
        assert_eq!(u.status(T0 + 400).page, Some(Some(v("0.1.1"))), "the page of the version that was found");
        // A failed start keeps the file: 立即安装 again installs without another download.
        let mut u = fresh(Place::Installed);
        u.check_asked();
        u.checked(T0, CheckOutcome::Found(release("0.1.1")));
        u.install_asked();
        u.downloaded(T0, Ok(file.clone()));
        assert_eq!(u.install_started(T0, false), vec![Step::Refresh]);
        assert_eq!(u.status(T0).line, text::INSTALL_FAILED);
        assert!(u.status(T0).can_install);
        assert_eq!(u.install_asked(), vec![Step::Install(release("0.1.1"), file), Step::Refresh]);
    }

    #[test]
    fn automatic_install_waits_until_idle_and_unused() {
        let mut u = auto_install(Place::Installed);
        u.tick(T0 + 180, 180, 0, false);
        assert_eq!(u.checked(T0 + 181, CheckOutcome::Found(release("0.1.1"))), vec![Step::Save, Step::Download(release("0.1.1")), Step::Refresh], "no notice: it installs on its own");
        assert_eq!(u.status(T0 + 181).line, "正在下载 0.1.1…");
        let file = PathBuf::from("f.exe");
        assert_eq!(u.downloaded(T0 + 190, Ok(file.clone())), vec![Step::Refresh]);
        assert_eq!(u.status(T0 + 190).line, "0.1.1 已下载，等待空闲时安装。");
        assert!(u.tick(T0 + 240, 240, 119, false).is_empty(), "idle 119 s: not yet");
        assert!(u.tick(T0 + 300, 300, 1000, true).is_empty(), "idle but in use: not yet");
        assert_eq!(u.tick(T0 + 360, 360, 120, false), vec![Step::Install(release("0.1.1"), file)]);
        // Switched off while waiting: nothing happens on its own; 立即安装 still works.
        let mut u = auto_install(Place::Installed);
        u.tick(T0 + 180, 180, 0, false);
        u.checked(T0 + 181, CheckOutcome::Found(release("0.1.1")));
        u.downloaded(T0 + 190, Ok(PathBuf::from("f.exe")));
        u.set_switches(Switches { auto_check: true, auto_install: false });
        assert!(run(&mut u, 240, 2000).is_empty());
        assert_eq!(u.install_asked(), vec![Step::Install(release("0.1.1"), PathBuf::from("f.exe")), Step::Refresh]);
    }

    #[test]
    fn switching_automatic_install_on_downloads_a_release_already_found() {
        let mut u = fresh(Place::Installed);
        u.tick(T0 + 180, 180, 0, false);
        u.checked(T0 + 181, CheckOutcome::Found(release("0.1.1")));
        assert_eq!(u.status(T0 + 181).line, "发现新版本 0.1.1。点击「立即安装」后 FinalTools 会自动重启。");
        assert_eq!(u.set_switches(Switches { auto_check: true, auto_install: true }), vec![Step::Save, Step::Download(release("0.1.1")), Step::Refresh]);
    }

    #[test]
    fn a_loose_copy_is_told_and_offered_the_page_only() {
        let mut u = auto_install(Place::Elsewhere);
        u.tick(T0 + 180, 180, 0, false);
        let steps = u.checked(T0 + 181, CheckOutcome::Found(release("0.1.1")));
        assert_eq!(steps, vec![Step::Save, Step::Notify(text::notice(&v("0.1.1"))), Step::Refresh], "automatic install is on, but not here");
        let s = u.status(T0 + 181);
        assert_eq!(s.line, "发现新版本 0.1.1。此副本不是用安装程序安装的，不会自动安装更新。");
        assert!(!s.can_install && s.can_check);
        assert_eq!(s.page, Some(Some(v("0.1.1"))));
        assert!(u.install_asked().is_empty());
        assert!(run(&mut u, 240, 3000).is_empty());
    }

    #[test]
    fn what_did_not_verify_is_not_retried_on_its_own() {
        let mut u = fresh(Place::Installed);
        u.tick(T0 + 180, 180, 0, false);
        assert_eq!(u.checked(T0 + 181, CheckOutcome::Unverifiable { version: Some(v("0.1.1")) }), vec![Step::Save, Step::Refresh]);
        assert_eq!(u.record().failed_version.as_deref(), Some("0.1.1"));
        let s = u.status(T0 + 181);
        assert_eq!(s.line, if crate::key::PUBLIC_KEY.is_none() { text::NO_KEY } else { text::UNVERIFIABLE });
        assert_eq!(s.page, Some(Some(v("0.1.1"))));
        assert!(!s.can_install);
        // The next day's check brings a verified 0.1.1 (the owner fixed the manifest): still held back, it failed once.
        u.tick(T0 + 181 + DAY, 181 + DAY, 0, false);
        assert_eq!(u.checked(T0 + 182 + DAY, CheckOutcome::Found(release("0.1.1"))), vec![Step::Save, Step::Refresh]);
        assert_eq!(u.phase(), &Phase::Idle);
        assert_eq!(u.record().last_result, Some(LastResult::Unverifiable));
        // A newer version is not held back by it.
        u.tick(T0 + 182 + 2 * DAY, 182 + 2 * DAY, 0, false);
        assert_eq!(u.checked(T0 + 183 + 2 * DAY, CheckOutcome::Found(release("0.1.2")))[1], Step::Notify(text::notice(&v("0.1.2"))));
        // 检查更新 forgives: the person asked.
        let mut u = fresh(Place::Installed);
        u.tick(T0 + 180, 180, 0, false);
        u.checked(T0 + 181, CheckOutcome::Unverifiable { version: Some(v("0.1.1")) });
        u.check_asked();
        assert_eq!(u.record().failed_version, None);
        assert_eq!(u.checked(T0 + 200, CheckOutcome::Found(release("0.1.1"))), vec![Step::Save, Step::Refresh]);
        assert_eq!(u.phase(), &Phase::Found(release("0.1.1")));
        // A body with no version at all: remembered as unverifiable, nothing to hold back.
        let mut u = fresh(Place::Installed);
        u.check_asked();
        u.checked(T0, CheckOutcome::Unverifiable { version: None });
        assert_eq!(u.record().failed_version, None);
        assert_eq!(u.status(T0).page, Some(None), "the latest release's page");
    }

    #[test]
    fn a_wrong_hash_holds_the_version_back_and_a_cut_download_waits_an_hour() {
        let mut u = auto_install(Place::Installed);
        u.tick(T0 + 180, 180, 0, false);
        u.checked(T0 + 181, CheckOutcome::Found(release("0.1.1")));
        assert_eq!(u.downloaded(T0 + 190, Err(DownloadFailure::Fetch)), vec![Step::Refresh]);
        assert_eq!(u.status(T0 + 190).line, format!("{}发现新版本 0.1.1。将在空闲时自动安装。", text::DOWNLOAD_FAILED));
        assert!(run(&mut u, 240, 190 + RETRY_DOWNLOAD_AFTER_SECS - 60).is_empty(), "no download for an hour");
        assert_eq!(u.tick(T0 + 190 + RETRY_DOWNLOAD_AFTER_SECS, 4000, 0, false), vec![Step::Download(release("0.1.1"))]);
        assert_eq!(u.downloaded(T0 + 4000, Err(DownloadFailure::Hash)), vec![Step::Save, Step::Refresh]);
        assert_eq!(u.record().failed_version.as_deref(), Some("0.1.1"));
        assert_eq!(u.phase(), &Phase::Idle);
        let s = u.status(T0 + 4000);
        assert_eq!(s.line, text::HASH_FAILED);
        assert_eq!(s.page, Some(Some(v("0.1.1"))));
        assert!(s.can_check && !s.can_install);
        assert!(run(&mut u, 4000, 181 + DAY - 60).is_empty(), "no download on its own");
        // The next day's check finds the same version: held back, no download.
        assert_eq!(u.tick(T0 + 181 + DAY, 181 + DAY, 0, false), vec![Step::Check]);
        assert_eq!(u.checked(T0 + 182 + DAY, CheckOutcome::Found(release("0.1.1"))), vec![Step::Save, Step::Refresh]);
        assert_eq!(u.phase(), &Phase::Idle);
        assert_eq!(u.status(T0 + 182 + DAY).line, text::HASH_FAILED, "what went wrong stays on the page until the person acts");
    }

    #[test]
    fn the_status_names_each_failure_of_the_check() {
        let mut u = fresh(Place::Installed);
        for (outcome, want) in [
            (CheckOutcome::Unreachable, text::UNREACHABLE.to_string()),
            (CheckOutcome::Http(429), "上次检查失败：GitHub 返回了 429。".to_string()),
            (CheckOutcome::Http(500), "上次检查失败：GitHub 返回了 500。".to_string()),
            (CheckOutcome::NoKey, if crate::key::PUBLIC_KEY.is_none() { text::NO_KEY } else { text::UNVERIFIABLE }.to_string()),
            (CheckOutcome::None, "已是最新版本（刚刚检查）。".to_string()),
        ] {
            u.check_asked();
            u.checked(T0, outcome.clone());
            assert_eq!(u.status(T0).line, want, "{outcome:?}");
            assert!(u.status(T0).can_check);
        }
        assert_eq!(u.status(T0 + 2 * 3600).line, "已是最新版本（2 小时前检查）。");
        // What an earlier run found is shown at start, with its page, until the next check.
        let u = Updater::new(v("0.1.0"), Record { last_check: Some(T0), last_result: Some(LastResult::Found { version: "0.1.1".into() }), ..Record::default() }, Place::Installed);
        let s = u.status(T0 + 10);
        assert_eq!(s.line, "发现新版本 0.1.1。点击「立即安装」后 FinalTools 会自动重启。");
        assert!(!s.can_install, "not until this run has verified it");
        assert_eq!(s.page, Some(Some(v("0.1.1"))));
    }
}
