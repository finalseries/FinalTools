//! When a check is due, what its result means, when a found update is downloaded and installed, and what the 关于
//! page says: one state machine, driven by the app with plain numbers (seconds) and answered with steps to run.
//! Nothing here keeps time, reaches a network or starts a program; the app does those and reports back.
//!
//! The behaviour (the owner's decisions 5, 15 and 20 of 2026-12-18): with 自动检查更新 on, a check at start-up and
//! then every [`CHECK_EVERY_SECS`]; a newer verified release is downloaded and verified in the background by an
//! installed copy; 关于 and a notice offer 重新启动以更新, which installs at once (the installer closes FinalTools and
//! starts the new version); automatic installation runs when idle (decision 21), at exit, or
//! at the next start when the session ended instead. A copy that is not installed is told and offered the page.
//!
//! The rules (the review of PR B):
//! 1. No request without consent. A step that reaches the network ([`Step::Check`], [`Step::Download`]) is given only
//!    while 自动检查更新 is on, or as the direct answer to 检查更新 or 重新启动以更新 in this run. With the switch off
//!    nothing follows on its own: no check, no download, no retry; a result that comes back is recorded and shown.
//! 2. Never the real server outside a release. A development or test build is [`Place::Development`]: no step reaches
//!    the network, not even on 检查更新; the page is all it offers.
//! 3. Saved and live state agree. The app writes [`Updater::record_with`] before [`Updater::set_switches`] takes a
//!    switch; every other change of the record comes with a [`Step::Save`]; a write that failed is said on the page
//!    ([`Updater::saved`]).
//! 4. Always a way forward. 检查更新 works from every state that is not under way (a downloaded file waiting
//!    included); what an earlier run stored is dropped at start when it is not newer than this version, and a newer
//!    stored result is offered as a check or the page, never as a button that is not there. Retries on their own are
//!    bounded: a cut download is tried again after [`RETRY_DOWNLOAD_AFTER_SECS`], at most [`MAX_DOWNLOAD_ATTEMPTS`]
//!    times per version and run, then the version is held back until 检查更新; a start begins by installing a waiting
//!    file at most [`MAX_START_INSTALLS`] times; a manifest naming a version no newer than the running one is "up to
//!    date"; one that did not verify is remembered and not downloaded again on its own.
//! 5. [`Step::Install`] answers 重新启动以更新 or an eligible idle poll.
//!    [`Step::InstallAtExit`] comes from [`Updater::at_exit`] alone, and the app asks for it only on the
//!    person's 退出, never while the Windows session is ending.

use std::path::{Path, PathBuf};
use std::time::Duration;

use ft_common::lang::gap;
use ft_common::pathkey::PathKey;

use crate::idle::{Activity, Schedule};
use crate::manifest::{self, Manifest, Release};
use crate::record::{LastResult, Record, Switches};
use crate::text;
use crate::version::Version;

/// How long after start the first check waits: none, the check is part of starting (decision 20).
pub const FIRST_CHECK_AFTER_SECS: u64 = 0;
/// Then every hour (the owner's, 2026-12-29; six hours in decision 20).
pub const CHECK_EVERY_SECS: u64 = 60 * 60;
/// A download that was cut is tried again after this.
pub const RETRY_DOWNLOAD_AFTER_SECS: u64 = 60 * 60;
/// An installer that has not closed FinalTools by then did not run.
pub const INSTALL_TIMEOUT_SECS: u64 = 3 * 60;
/// Downloads on their own of one version in one run; after that many cut transfers the version waits for 检查更新.
pub const MAX_DOWNLOAD_ATTEMPTS: u32 = 3;
/// Starts that begin by installing the waiting file; after that many that came back to this version, the file waits
/// for the button or the exit.
pub const MAX_START_INSTALLS: u32 = 2;

/// The waits, in seconds. [`Timing::default`] is the constants above; a test build may be started with shorter ones,
/// so a desktop test sees a whole flow in seconds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Timing {
    pub first_check: u64,
    pub check_every: u64,
    pub retry_download: u64,
    pub install_timeout: u64,
}

impl Default for Timing {
    fn default() -> Timing {
        Timing { first_check: FIRST_CHECK_AFTER_SECS, check_every: CHECK_EVERY_SECS, retry_download: RETRY_DOWNLOAD_AFTER_SECS, install_timeout: INSTALL_TIMEOUT_SECS }
    }
}

/// Where this copy runs: only an installed copy downloads and installs updates, so two copies never come of one; a
/// development build never reaches the network at all.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// `%LOCALAPPDATA%\Programs\FinalTools\finaltools.exe`, the installer's folder.
    Installed,
    /// A loose copy or a run with `--data-dir`: checks, is told, offers the page; never downloads or installs.
    Elsewhere,
    /// A development build (03's gate) or a test build without a server of the test's own: no check, no download,
    /// nothing that reaches a network; the page is all it offers.
    Development,
}

/// The place of this copy: a development build (03's gate) is [`Place::Development`]; otherwise installed when its
/// executable is the installer's and no other data folder was given.
pub fn place(exe: Option<&Path>, local_app_data: &Path, dev_build: bool, data_dir_given: bool) -> Place {
    if dev_build {
        return Place::Development;
    }
    if data_dir_given {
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
    /// A check under way; `held` is the downloaded file it left, which comes back unless a newer release is found.
    Checking { manual: bool, held: Option<(Release, PathBuf)> },
    /// A newer, verified release is known; nothing downloaded.
    Found(Release),
    /// `manual`: the person pressed the button on a found release, so the file is installed as soon as it is here.
    Downloading { release: Release, manual: bool },
    /// The installer is in `file`, its hash checked: it waits for the button, idle or exit.
    Ready { release: Release, file: PathBuf },
    /// The installer was started at `since`; it closes FinalTools.
    Installing { release: Release, file: PathBuf, since: u64 },
}

/// What the app runs for the policy, in order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    /// Fetch and verify the manifest, then report with [`Updater::checked`].
    Check,
    /// Fetch the installer into the updates folder and check its hash, then report with [`Updater::downloaded`].
    Download(Release),
    /// Start the installer now, then report with [`Updater::install_started`]; it closes FinalTools and starts the
    /// new version.
    Install(Release, PathBuf),
    /// The installer did not close this copy. Resume work suspended for installation.
    InstallTimedOut,
    /// Start the installer as FinalTools exits, told not to start the new version; nothing is reported back.
    InstallAtExit(Release, PathBuf),
    /// Write `update.json`, then report with [`Updater::saved`].
    Save,
    /// Tell the person, once.
    Notify(String),
    /// The 关于 page shows something new.
    Refresh,
}

impl Step {
    /// Whether the step reaches the network.
    pub fn is_network(&self) -> bool {
        matches!(self, Step::Check | Step::Download(_))
    }
}

/// What the 关于 page shows and offers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Status {
    pub line: String,
    pub can_check: bool,
    /// 重新启动以更新: a downloaded file to install, or a found release to download and install.
    pub can_install: bool,
    /// The download page to offer: of this version, or of the latest release when `None`.
    pub page: Option<Option<Version>>,
}

/// What the input window's bar has of the update (立即更新).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bar<'a> {
    /// A check is under way: nothing is offered meanwhile.
    Checking,
    /// 立即更新 installs this one, at once where its file is here, else after its download.
    Offer { release: &'a Release, file: Has },
    /// The person asked for it, and it is on its way.
    Fetching(&'a Release),
    /// The installer closes FinalTools and starts it again.
    Restarting,
}

/// How much there is of the file of a release that is offered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Has {
    Nothing,
    /// It is being fetched unasked.
    Part,
    All,
}

/// The last failure of a download or an install, shown until the next step forward.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Trouble {
    Hash,
    Download,
    DownloadGaveUp,
    Install,
}

/// The downloads on their own in this run of one version.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Tries {
    version: Version,
    downloads: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Updater {
    current: Version,
    record: Record,
    place: Place,
    phase: Phase,
    idle: Option<Schedule>,
    trouble: Option<Trouble>,
    /// No download of this version before this time (a cut download). A check on its own does not shorten the wait.
    retry_download_at: Option<(Version, u64)>,
    tries: Option<Tries>,
    /// The last [`Step::Save`] failed; the page says so until one succeeds.
    unsaved: bool,
    timing: Timing,
}

impl Updater {
    pub fn new(current: Version, record: Record, place: Place) -> Updater {
        Updater::with_timing(current, record, place, Timing::default())
    }

    /// The record as read from `update.json`, with what is not newer than `current` dropped (rule 4): after an
    /// upgrade the stored result, the held-back version, the notice and the waiting installer all name a version this
    /// copy is or has passed.
    pub fn with_timing(current: Version, mut record: Record, place: Place, timing: Timing) -> Updater {
        let newer = |s: &str| Version::parse(s).is_some_and(|v| v > current);
        if matches!(&record.last_result, Some(LastResult::Found { version }) if !newer(version)) {
            record.last_result = record.last_check.map(|_| LastResult::UpToDate);
        }
        if !record.failed_version.as_deref().is_some_and(newer) {
            record.failed_version = None;
        }
        if !record.notified.as_deref().is_some_and(newer) {
            record.notified = None;
        }
        if !record.pending.as_ref().is_some_and(|m| newer(&m.version)) {
            record.pending = None;
            record.pending_minimum = None;
            record.pending_starts = 0;
        }
        Updater { current, record, place, phase: Phase::Idle, idle: None, trouble: None, retry_download_at: None, tries: None, unsaved: false, timing }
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

    // -------------------------------------------------------------------------------------------------- the start

    /// The installer a start installs before anything else: the waiting one, in an installed copy, newer than this
    /// version, not begun too often (rule 4). The app checks the file against it, then calls
    /// [`Updater::pending_start_begun`] and starts the installer, which starts the new version.
    pub fn pending_to_install(&self) -> Option<&Manifest> {
        if self.place != Place::Installed || !self.record.switches.install_on_exit || self.record.pending_starts >= MAX_START_INSTALLS {
            return None;
        }
        self.record.pending.as_ref()
    }

    /// A start begins installing the waiting file: counted, so a start that comes back here does not do it forever.
    pub fn pending_start_begun(&mut self) -> Vec<Step> {
        self.record.pending_starts += 1;
        vec![Step::Save]
    }

    /// A normal start with a waiting installer in the record: `verified` is its file when the app found it whole and
    /// matching, which makes this run [`Phase::Ready`] again; otherwise the record forgets it.
    pub fn resume(&mut self, verified: Option<PathBuf>) -> Vec<Step> {
        let Some(m) = self.record.pending.clone() else { return Vec::new() };
        let release = manifest::decode(&manifest::encode(&m)).ok();
        match (self.place, verified, release) {
            (Place::Installed, Some(file), Some(release)) => {
                self.phase = Phase::Ready { release, file };
                vec![Step::Refresh]
            }
            _ => {
                self.record.pending = None;
                self.record.pending_minimum = None;
                self.record.pending_starts = 0;
                vec![Step::Save, Step::Refresh]
            }
        }
    }

    // ----------------------------------------------------------------------------------------------- the switches

    /// Whether downloads happen on their own: 自动检查更新 on, in an installed copy (rule 1, decision 20).
    fn automatic(&self) -> bool {
        self.record.switches.auto_check && self.place == Place::Installed
    }

    /// The tries of this run for `version`; another version's are forgotten.
    fn tries_for(&mut self, version: Version) -> &mut Tries {
        if self.tries.is_none_or(|t| t.version != version) {
            self.tries = Some(Tries { version, downloads: 0 });
        }
        self.tries.get_or_insert(Tries { version, downloads: 0 })
    }

    fn downloads_of(&self, version: Version) -> u32 {
        self.tries.filter(|t| t.version == version).map_or(0, |t| t.downloads)
    }

    /// The record as it will be with these switches: what the app writes to `update.json` before
    /// [`Updater::set_switches`] (rule 3). A write that fails changes nothing here.
    pub fn record_with(&self, s: Switches) -> Record {
        Record { switches: s, ..self.record.clone() }
    }

    /// A switch changed on the 常规 page, its record written already ([`Updater::record_with`]); a found release is
    /// downloaded when checks were just switched on.
    pub fn set_switches(&mut self, s: Switches) -> Vec<Step> {
        if s == self.record.switches {
            return Vec::new();
        }
        self.record.switches = s;
        let mut steps = self.auto_download(None);
        steps.push(Step::Refresh);
        steps
    }

    /// The app reports every [`Step::Save`]: a failed write is said on the page until one succeeds.
    pub fn saved(&mut self, ok: bool) {
        self.unsaved = !ok;
    }

    // ------------------------------------------------------------------------------------------------- the clock

    /// The found release goes to download when that is automatic here, no retry wait holds it and the tries of this
    /// run are not used up.
    fn auto_download(&mut self, now: Option<u64>) -> Vec<Step> {
        let Phase::Found(r) = &self.phase else { return Vec::new() };
        if !self.automatic() || self.downloads_of(r.version) >= MAX_DOWNLOAD_ATTEMPTS {
            return Vec::new();
        }
        if let (Some((version, at)), Some(now)) = (self.retry_download_at, now) {
            if version == r.version && now < at {
                return Vec::new();
            }
        }
        let r = r.clone();
        self.phase = Phase::Downloading { release: r.clone(), manual: false };
        vec![Step::Download(r)]
    }

    /// Whether a check on its own is due: the switch on, not a development build, nothing under way, the start wait
    /// over, the last check [`Timing::check_every`] old or absent.
    fn check_due(&self, now: u64, uptime: u64) -> bool {
        if self.place == Place::Development || !self.record.switches.auto_check || uptime < self.timing.first_check {
            return false;
        }
        if !matches!(self.phase, Phase::Idle | Phase::Found(_) | Phase::Ready { .. }) {
            return false;
        }
        match self.record.last_check {
            None => true,
            Some(t) => now >= t.saturating_add(self.timing.check_every) || now < t,
        }
    }

    /// Leaves the phase for a check, keeping a downloaded file to come back to.
    fn start_check(&mut self, manual: bool) {
        let held = match std::mem::replace(&mut self.phase, Phase::Idle) {
            Phase::Ready { release, file } => Some((release, file)),
            _ => None,
        };
        self.phase = Phase::Checking { manual, held };
    }

    /// Once a minute or so, and once right after start: `now` in seconds since the epoch, `uptime` since the program
    /// started.
    pub fn tick(&mut self, now: u64, uptime: u64) -> Vec<Step> {
        let mut steps = Vec::new();
        if let Phase::Installing { release, file, since } = &self.phase {
            if now >= since.saturating_add(self.timing.install_timeout) {
                // The installer did not close FinalTools: whatever it did, this copy goes on; the file waits.
                let (r, f) = (release.clone(), file.clone());
                self.phase = Phase::Ready { release: r, file: f };
                self.trouble = Some(Trouble::Install);
                steps.push(Step::InstallTimedOut);
                steps.push(Step::Refresh);
            }
        }
        steps.extend(self.auto_download(Some(now)));
        if self.check_due(now, uptime) {
            self.start_check(false);
            steps.push(Step::Check);
        }
        steps
    }

    // ----------------------------------------------------------------------------------------------- the buttons

    /// 检查更新: one check now, unless one is under way, a download or an install is, or this is a development build;
    /// a version that was held back is forgiven (and that written) and the tries of this run forgotten.
    pub fn check_asked(&mut self) -> Vec<Step> {
        if self.place == Place::Development || !matches!(self.phase, Phase::Idle | Phase::Found(_) | Phase::Ready { .. }) {
            return Vec::new();
        }
        let forgiven = self.record.failed_version.take().is_some();
        self.trouble = None;
        self.tries = None;
        self.retry_download_at = None;
        self.start_check(true);
        let mut steps = vec![Step::Check, Step::Refresh];
        if forgiven {
            // Rule 3: the record changed, so it is written.
            steps.insert(0, Step::Save);
        }
        steps
    }

    /// 重新启动以更新, or 立即更新: the downloaded file is installed now; a found release is downloaded and then installed, and
    /// one that is on its way unasked is the person's from here on.
    pub fn install_asked(&mut self, now: u64) -> Vec<Step> {
        if self.place != Place::Installed {
            return Vec::new();
        }
        match self.phase.clone() {
            Phase::Found(r) => {
                self.trouble = None;
                self.phase = Phase::Downloading { release: r.clone(), manual: true };
                vec![Step::Download(r), Step::Refresh]
            }
            Phase::Downloading { release, manual: false } => {
                // It began on its own, and is counted as such should it be cut (rule 4).
                self.tries_for(release.version).downloads += 1;
                self.phase = Phase::Downloading { release, manual: true };
                vec![Step::Refresh]
            }
            Phase::Ready { release, file } => {
                self.trouble = None;
                self.phase = Phase::Installing { release: release.clone(), file: file.clone(), since: now };
                vec![Step::Install(release, file), Step::Refresh]
            }
            _ => Vec::new(),
        }
    }

    /// Keep the same deadline across rechecks and switch edits. A failed installer waits for
    /// explicit intervention or exit instead of restarting every five seconds.
    pub fn idle_wait(&mut self, elapsed: Duration, draw: impl FnMut() -> Option<u32>) -> Option<Duration> {
        let Phase::Ready { release, .. } = &self.phase else { return None };
        if self.place != Place::Installed || self.trouble == Some(Trouble::Install) {
            return None;
        }
        if self.idle.is_none() {
            let urgent = self.record.pending_minimum.as_deref().and_then(Version::parse)
                .is_some_and(|minimum| self.current < minimum && minimum <= release.version);
            self.idle = Schedule::start(elapsed, urgent, draw);
        }
        self.record.switches.install_on_exit.then_some(self.idle?.wait(elapsed))
    }

    /// A stale timer must never install a different release, start a download or override a switch.
    pub fn idle_tick(&mut self, now: u64, elapsed: Duration, sample: impl FnOnce() -> Activity) -> Vec<Step> {
        if self.place == Place::Installed && self.record.switches.install_on_exit
            && matches!(self.phase, Phase::Ready { .. }) && self.trouble != Some(Trouble::Install)
            && self.idle.as_mut().is_some_and(|s| s.poll(elapsed, sample))
        {
            return self.install_asked(now);
        }
        Vec::new()
    }

    /// The person's 退出 (never a session ending) with automatic installation enabled.
    pub fn at_exit(&self) -> Vec<Step> {
        match &self.phase {
            Phase::Ready { release, file } if self.record.switches.install_on_exit && self.place == Place::Installed => vec![Step::InstallAtExit(release.clone(), file.clone())],
            _ => Vec::new(),
        }
    }

    // ----------------------------------------------------------------------------------------------- the reports

    /// The check's result.
    pub fn checked(&mut self, now: u64, outcome: CheckOutcome) -> Vec<Step> {
        let Phase::Checking { manual, held } = std::mem::replace(&mut self.phase, Phase::Idle) else { return Vec::new() };
        self.record.last_check = Some(now);
        let mut steps = Vec::new();
        let mut back = held;
        match outcome {
            CheckOutcome::Found(r) if r.version <= self.current => self.record.last_result = Some(LastResult::UpToDate),
            CheckOutcome::Found(r) if self.record.failed_version.as_deref() == Some(r.version.to_string().as_str()) => {
                self.record.last_result = Some(LastResult::Unverifiable);
            }
            CheckOutcome::Found(r) => {
                self.record.last_result = Some(LastResult::Found { version: r.version.to_string() });
                // A signed minimum can also arrive on a recheck of the very same installer.
                if let Some((held, _)) = back.as_mut().filter(|(held, _)| held.signed == r.signed) {
                    held.minimum.clone_from(&r.minimum);
                    let minimum = r.minimum.as_ref().map(|m| m.version.to_string());
                    if minimum != self.record.pending_minimum {
                        self.record.pending_minimum = minimum;
                        self.idle = None;
                    }
                }
                if back.as_ref().is_none_or(|(held, _)| r.version > held.version) {
                    // A verified newer release (newer than a file that waits, too): an older failure no longer
                    // matters.
                    back = None;
                    self.trouble = None;
                    self.phase = Phase::Found(r.clone());
                    let downloading = self.auto_download(Some(now));
                    let told = self.record.notified.as_deref() == Some(r.version.to_string().as_str());
                    if downloading.is_empty() && !manual && !told && self.place != Place::Installed {
                        self.record.notified = Some(r.version.to_string());
                        steps.push(Step::Notify(text::notice(&r.version)));
                    }
                    steps.extend(downloading);
                }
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
        if let Some((release, file)) = back {
            self.phase = Phase::Ready { release, file };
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
                self.idle = None;
                self.trouble = None;
                self.record.pending = Some(release.to_manifest());
                self.record.pending_minimum = release.minimum.as_ref().map(|m| m.version.to_string());
                self.record.pending_starts = 0;
                if manual {
                    self.phase = Phase::Installing { release: release.clone(), file: file.clone(), since: now };
                    return vec![Step::Save, Step::Install(release, file), Step::Refresh];
                }
                self.phase = Phase::Ready { release: release.clone(), file };
                let mut steps = vec![Step::Save];
                if self.record.notified.as_deref() != Some(release.version.to_string().as_str()) {
                    self.record.notified = Some(release.version.to_string());
                    steps.push(Step::Notify(text::notice_ready(&release.version)));
                }
                steps.push(Step::Refresh);
                steps
            }
            Err(DownloadFailure::Hash) => {
                self.record.failed_version = Some(release.version.to_string());
                self.phase = Phase::Idle;
                self.trouble = Some(Trouble::Hash);
                vec![Step::Save, Step::Refresh]
            }
            Err(DownloadFailure::Fetch) => {
                if !manual {
                    let downloads = {
                        let tries = self.tries_for(release.version);
                        tries.downloads += 1;
                        tries.downloads
                    };
                    if downloads >= MAX_DOWNLOAD_ATTEMPTS {
                        // Enough on its own: held back until 检查更新, as a version that did not verify.
                        self.record.failed_version = Some(release.version.to_string());
                        self.phase = Phase::Idle;
                        self.trouble = Some(Trouble::DownloadGaveUp);
                        return vec![Step::Save, Step::Refresh];
                    }
                }
                self.retry_download_at = Some((release.version, now.saturating_add(self.timing.retry_download)));
                self.phase = Phase::Found(release);
                self.trouble = Some(Trouble::Download);
                vec![Step::Refresh]
            }
        }
    }

    /// Whether the installer process started. It closes FinalTools itself; see [`Updater::tick`] for one that does not.
    pub fn install_started(&mut self, now: u64, ok: bool) -> Vec<Step> {
        let Phase::Installing { release, file, .. } = self.phase.clone() else { return Vec::new() };
        if ok {
            self.trouble = None;
            self.phase = Phase::Installing { release, file, since: now };
        } else {
            self.phase = Phase::Ready { release, file };
            self.trouble = Some(Trouble::Install);
        }
        vec![Step::Refresh]
    }

    // ------------------------------------------------------------------------------------------------- the page

    /// Whether a found or downloaded release is known, for the status and the page link.
    fn known(&self) -> Option<&Release> {
        match &self.phase {
            Phase::Found(r) | Phase::Downloading { release: r, .. } | Phase::Ready { release: r, .. } | Phase::Installing { release: r, .. } => Some(r),
            Phase::Checking { held: Some((r, _)), .. } => Some(r),
            Phase::Idle | Phase::Checking { held: None, .. } => None,
        }
    }

    /// What the input window's bar shows of it: a release that can be installed here, and what became of a press on it.
    pub fn bar(&self) -> Option<Bar<'_>> {
        match &self.phase {
            _ if self.place != Place::Installed => None,
            Phase::Checking { .. } => Some(Bar::Checking),
            Phase::Found(r) => Some(Bar::Offer { release: r, file: Has::Nothing }),
            Phase::Downloading { release: r, manual: false } => Some(Bar::Offer { release: r, file: Has::Part }),
            Phase::Ready { release: r, .. } => Some(Bar::Offer { release: r, file: Has::All }),
            Phase::Downloading { release: r, manual: true } => Some(Bar::Fetching(r)),
            Phase::Installing { .. } => Some(Bar::Restarting),
            Phase::Idle => None,
        }
    }

    /// The last download or install did not come to anything; [`Updater::status`] says why.
    pub fn failed(&self) -> bool {
        self.trouble.is_some()
    }

    /// What the 关于 page shows now.
    pub fn status(&self, now: u64) -> Status {
        if self.place == Place::Development {
            return Status { line: text::DEV_BUILD.to_string(), can_check: false, can_install: false, page: Some(None) };
        }
        let installed = self.place == Place::Installed;
        let known = self.known().map(|r| r.version);
        let mut line = match &self.phase {
            Phase::Checking { .. } => text::CHECKING.to_string(),
            Phase::Downloading { release, .. } => text::downloading(&release.version),
            Phase::Ready { release, .. } => text::ready(&release.version, self.record.switches.install_on_exit),
            Phase::Installing { release, .. } => text::installing(&release.version),
            Phase::Found(r) => {
                let mut s = text::found(&r.version) + gap();
                if !installed {
                    s.push_str(text::NOT_INSTALLED.s());
                } else if self.automatic() && self.downloads_of(r.version) < MAX_DOWNLOAD_ATTEMPTS {
                    s.push_str(text::AUTO_SOON.s());
                } else {
                    s.push_str(text::CLICK_TO_INSTALL.s());
                }
                s
            }
            Phase::Idle => match self.record.last_result.as_ref() {
                None => text::NEVER.to_string(),
                Some(LastResult::UpToDate) => text::up_to_date(now.saturating_sub(self.record.last_check.unwrap_or(now))),
                Some(LastResult::Found { version }) => text::found_before(&Version::parse(version).unwrap_or(self.current)),
                Some(LastResult::Unreachable) => text::UNREACHABLE.to_string(),
                Some(LastResult::Http { status }) => text::failed_http(*status),
                Some(LastResult::Unverifiable) if crate::key::PUBLIC_KEY.is_none() => text::NO_KEY.to_string(),
                Some(LastResult::Unverifiable) => text::UNVERIFIABLE.to_string(),
            },
        };
        if let Some(t) = self.trouble {
            line = match t {
                Trouble::Hash => text::HASH_FAILED.to_string(),
                Trouble::DownloadGaveUp => text::DOWNLOAD_GAVE_UP.to_string(),
                Trouble::Download => format!("{}{}{}", text::DOWNLOAD_FAILED, gap(), line),
                Trouble::Install => text::INSTALL_FAILED.to_string(),
            };
        }
        if self.unsaved {
            line = format!("{}{}{}", text::RECORD_NOT_SAVED, gap(), line);
        }
        let can_check = matches!(self.phase, Phase::Idle | Phase::Found(_) | Phase::Ready { .. });
        let page = match (&self.phase, self.record.last_result.as_ref(), self.trouble) {
            _ if known.is_some() => Some(known),
            (_, _, Some(Trouble::Hash | Trouble::DownloadGaveUp)) | (_, Some(LastResult::Unverifiable), _) => Some(self.record.failed_version.as_deref().and_then(Version::parse)),
            (Phase::Idle, Some(LastResult::Found { version }), _) => Some(Version::parse(version)),
            _ => None,
        };
        Status { line, can_check, can_install: installed && matches!(self.phase, Phase::Found(_) | Phase::Ready { .. }), page }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ft_common::lang::{with, Lang};
    use crate::{base64, hex};

    const EVERY: u64 = CHECK_EVERY_SECS;
    const HOUR: u64 = RETRY_DOWNLOAD_AFTER_SECS;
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

    fn on(auto_check: bool, install_on_exit: bool) -> Switches {
        Switches { auto_check, install_on_exit }
    }

    fn file() -> PathBuf {
        PathBuf::from(r"C:\d\updates\FinalTools-0.1.1-Setup.exe")
    }

    /// Runs the clock from `from` to `until` seconds of uptime, a tick a minute; the steps with their uptime.
    fn run(u: &mut Updater, from: u64, until: u64) -> Vec<(u64, Step)> {
        let mut out = Vec::new();
        let mut t = from;
        while t <= until {
            for s in u.tick(T0 + t, t) {
                out.push((t, s));
            }
            t += 60;
        }
        out
    }

    /// An installed copy that found 0.1.1 at its start check and downloaded it: ready, waiting.
    fn ready_waiting() -> Updater {
        let mut u = fresh(Place::Installed);
        assert_eq!(u.tick(T0, 0), vec![Step::Check], "the check is part of starting");
        assert_eq!(u.checked(T0 + 1, CheckOutcome::Found(release("0.1.1"))), vec![Step::Save, Step::Download(release("0.1.1")), Step::Refresh], "downloaded in the background, no notice yet");
        assert_eq!(u.status(T0 + 1).line, "正在下载 0.1.1…");
        let steps = u.downloaded(T0 + 10, Ok(file()));
        assert_eq!(steps, vec![Step::Save, Step::Notify(text::notice_ready(&v("0.1.1"))), Step::Refresh]);
        assert_eq!(u.phase(), &Phase::Ready { release: release("0.1.1"), file: file() });
        u
    }

    #[test]
    fn place_is_installed_only_for_the_installers_executable() {
        let lad = Path::new(r"C:\Users\p\AppData\Local");
        let exe = Path::new(r"C:\Users\p\AppData\Local\Programs\FinalTools\finaltools.exe");
        assert_eq!(place(Some(exe), lad, false, false), Place::Installed);
        assert_eq!(place(Some(Path::new(r"c:\users\P\appdata\local\programs\finaltools\FINALTOOLS.EXE")), lad, false, false), Place::Installed, "the case does not count");
        assert_eq!(place(Some(Path::new(r"C:\Users\p\Downloads\finaltools.exe")), lad, false, false), Place::Elsewhere);
        assert_eq!(place(Some(exe), lad, true, false), Place::Development, "a development build");
        assert_eq!(place(Some(exe), lad, true, true), Place::Development, "a development build, whatever else");
        assert_eq!(place(Some(exe), lad, false, true), Place::Elsewhere, "another data folder");
        assert_eq!(place(None, lad, false, false), Place::Elsewhere);
    }

    #[test]
    fn the_first_check_is_at_start_then_every_hour() {
        let mut u = fresh(Place::Installed);
        assert_eq!(u.tick(T0, 0), vec![Step::Check], "at start");
        assert_eq!(u.phase(), &Phase::Checking { manual: false, held: None });
        assert!(u.tick(T0 + 60, 60).is_empty(), "nothing while the check runs");
        assert_eq!(u.checked(T0 + 10, CheckOutcome::None), vec![Step::Save, Step::Refresh]);
        assert_eq!(u.record().last_check, Some(T0 + 10));
        assert_eq!(u.record().last_result, Some(LastResult::UpToDate));
        assert_eq!(u.status(T0 + 70).line, "已是最新版本（1 分钟前检查）。");
        let steps = run(&mut u, 120, 10 + EVERY - 60);
        assert!(steps.is_empty(), "{steps:?}");
        assert_eq!(u.tick(T0 + 10 + EVERY, 10 + EVERY), vec![Step::Check]);
    }

    #[test]
    fn a_recent_check_from_an_earlier_run_waits_for_its_hour() {
        let record = Record { last_check: Some(T0 - 1200), ..Record::default() };
        let mut u = Updater::new(v("0.1.0"), record, Place::Installed);
        assert!(u.tick(T0, 0).is_empty(), "checked twenty minutes ago: not at this start");
        assert!(run(&mut u, 60, EVERY - 1260).is_empty());
        assert_eq!(u.tick(T0 + EVERY - 1200, EVERY - 1200), vec![Step::Check]);
        // A clock set back: the stored time lies in the future, which counts as long ago.
        let mut u = Updater::new(v("0.1.0"), Record { last_check: Some(T0 + 10 * EVERY), ..Record::default() }, Place::Installed);
        assert_eq!(u.tick(T0, 0), vec![Step::Check]);
    }

    #[test]
    fn rule_1_with_the_switch_off_no_step_reaches_the_network() {
        let mut u = Updater::new(v("0.1.0"), Record { switches: on(false, true), ..Record::default() }, Place::Installed);
        assert!(run(&mut u, 0, 3 * EVERY).is_empty());
        assert_eq!(u.status(T0).line, text::NEVER);
        // Switched on: the next tick checks.
        assert_eq!(u.set_switches(on(true, true)), vec![Step::Refresh]);
        assert_eq!(u.tick(T0 + 3 * EVERY, 3 * EVERY), vec![Step::Check]);
        // Switched off during the check: the result is recorded and shown, and nothing follows it: no download, no
        // retry, no second check.
        assert_eq!(u.set_switches(on(false, true)), vec![Step::Refresh]);
        assert_eq!(u.checked(T0 + 3 * EVERY + 1, CheckOutcome::Found(release("0.1.1"))), vec![Step::Save, Step::Refresh], "not downloaded, and no notice: the page offers the button");
        assert_eq!(u.phase(), &Phase::Found(release("0.1.1")));
        assert_eq!(u.status(T0 + 3 * EVERY + 1).line, format!("{}{}", text::found(&v("0.1.1")), text::CLICK_TO_INSTALL));
        assert!(run(&mut u, 3 * EVERY + 60, 5 * EVERY).is_empty(), "no download and no check while off");
        // The button is the person's: it downloads; a cut download is not retried on its own while off.
        assert_eq!(u.install_asked(T0 + 5 * EVERY), vec![Step::Download(release("0.1.1")), Step::Refresh]);
        assert_eq!(u.downloaded(T0 + 5 * EVERY, Err(DownloadFailure::Fetch)), vec![Step::Refresh]);
        assert!(run(&mut u, 5 * EVERY + 60, 7 * EVERY).is_empty());
        assert_eq!(u.install_asked(T0 + 7 * EVERY), vec![Step::Download(release("0.1.1")), Step::Refresh]);
        assert_eq!(u.downloaded(T0 + 7 * EVERY, Ok(file())), vec![Step::Save, Step::Install(release("0.1.1"), file()), Step::Refresh], "asked by hand: installed as soon as it is here");
        assert!(matches!(u.phase(), Phase::Installing { .. }));
    }

    #[test]
    fn rule_1_a_manual_check_with_the_switch_off_downloads_nothing_on_its_own() {
        let mut u = Updater::new(v("0.1.0"), Record { switches: on(false, true), ..Record::default() }, Place::Installed);
        assert_eq!(u.check_asked(), vec![Step::Check, Step::Refresh]);
        assert_eq!(u.checked(T0, CheckOutcome::Found(release("0.1.1"))), vec![Step::Save, Step::Refresh], "told on the page, not downloaded");
        assert!(u.status(T0).can_install);
        // Checks switched on again later: the found release is downloaded at once.
        assert_eq!(u.set_switches(on(true, true)), vec![Step::Download(release("0.1.1")), Step::Refresh]);
    }

    #[test]
    fn rule_2_a_development_build_reaches_nothing_even_when_asked() {
        let mut u = Updater::new(v("0.1.0"), Record { switches: on(true, true), last_result: Some(LastResult::Found { version: "0.1.1".into() }), last_check: Some(T0), pending: Some(release("0.1.1").to_manifest()), ..Record::default() }, Place::Development);
        assert!(u.pending_to_install().is_none(), "nothing is installed at start either");
        assert_eq!(u.resume(Some(file())), vec![Step::Save, Step::Refresh], "a waiting file is forgotten, not resumed");
        assert!(run(&mut u, 0, 3 * EVERY).is_empty());
        assert!(u.check_asked().is_empty() && u.install_asked(T0).is_empty() && u.at_exit().is_empty());
        assert_eq!(u.set_switches(on(true, false)), vec![Step::Refresh]);
        let s = u.status(T0 + 3 * EVERY);
        assert_eq!(s.line, text::DEV_BUILD);
        assert!(!s.can_check && !s.can_install);
        assert_eq!(s.page, Some(None), "the latest release's page is offered");
    }

    #[test]
    fn rule_3_the_record_to_save_is_known_before_the_switch_takes_effect() {
        let mut u = Updater::new(v("0.1.0"), Record { switches: on(false, true), ..Record::default() }, Place::Installed);
        u.check_asked();
        u.checked(T0, CheckOutcome::Found(release("0.1.1")));
        let before = u.clone();
        let to_save = u.record_with(on(true, true));
        assert_eq!(to_save.switches, on(true, true));
        assert_eq!(u, before, "asking for the record changes nothing: a failed write leaves the switch, the phase and the steps as they were");
        assert_eq!(u.status(T0).line, format!("{}{}", text::found(&v("0.1.1")), text::CLICK_TO_INSTALL));
        // The write succeeded: now the switch takes effect, and the found release goes to download.
        assert_eq!(u.set_switches(on(true, true)), vec![Step::Download(release("0.1.1")), Step::Refresh]);
        assert_eq!(u.record(), &to_save);
        assert!(u.set_switches(on(true, true)).is_empty(), "the same again: nothing");
        // A save of the policy's own that failed is said until one succeeds.
        let mut u = fresh(Place::Installed);
        u.check_asked();
        u.checked(T0, CheckOutcome::None);
        u.saved(false);
        assert_eq!(u.status(T0).line, format!("{}{}", text::RECORD_NOT_SAVED, text::up_to_date(0)));
        assert_eq!(with(Lang::En, || u.status(T0).line), "The update status couldn’t be saved. FinalTools is up to date (checked just now).");
        u.saved(true);
        assert_eq!(u.status(T0).line, text::up_to_date(0));
    }

    #[test]
    fn rule_4_after_an_upgrade_the_stored_result_is_dropped_at_start() {
        // 0.1.0 found 0.1.1, downloaded it, told about it, held it back once; now 0.1.1 runs.
        let stored = Record {
            last_check: Some(T0),
            last_result: Some(LastResult::Found { version: "0.1.1".into() }),
            failed_version: Some("0.1.1".into()),
            notified: Some("0.1.1".into()),
            pending: Some(release("0.1.1").to_manifest()),
            pending_starts: 1,
            ..Record::default()
        };
        let u = Updater::new(v("0.1.1"), stored.clone(), Place::Installed);
        assert_eq!(u.record().last_result, Some(LastResult::UpToDate));
        assert_eq!(u.record().failed_version, None);
        assert_eq!(u.record().notified, None);
        assert_eq!((u.record().pending.clone(), u.record().pending_starts), (None, 0), "the installer that brought this version is not installed again");
        assert!(u.pending_to_install().is_none());
        let s = u.status(T0 + 60);
        assert_eq!(s.line, "已是最新版本（1 分钟前检查）。");
        assert_eq!(s.page, None);
        // Still on 0.1.0: everything stored stays.
        let u = Updater::new(v("0.1.0"), stored.clone(), Place::Installed);
        assert_eq!(u.record(), &stored);
        // Past it: 0.2.0 drops it too; a result with no check time drops to nothing.
        let u = Updater::new(v("0.2.0"), Record { last_check: None, ..stored }, Place::Installed);
        assert_eq!(u.record().last_result, None);
        assert_eq!(u.status(T0).line, text::NEVER);
    }

    #[test]
    fn rule_4_ready_allows_a_recheck_and_a_cached_result_offers_the_check_and_the_page() {
        // What an earlier run found is shown at start with the check and the page, never with the button.
        let u = Updater::new(v("0.1.0"), Record { last_check: Some(T0), last_result: Some(LastResult::Found { version: "0.1.1".into() }), ..Record::default() }, Place::Installed);
        let s = u.status(T0 + 10);
        assert_eq!(s.line, "上次检查发现新版本 0.1.1。点击「检查更新」确认后可安装。");
        assert!(s.can_check && !s.can_install, "not until this run has verified it");
        assert_eq!(s.page, Some(Some(v("0.1.1"))));
        assert!(!s.line.contains(text::INSTALL.s()), "no button is named that is not there");
        // A downloaded file waiting: the person may check again; the file comes back unless something newer is found.
        let mut u = ready_waiting();
        assert!(u.status(T0 + 10).can_check);
        assert_eq!(u.check_asked(), vec![Step::Check, Step::Refresh]);
        assert_eq!(u.status(T0 + 20).page, Some(Some(v("0.1.1"))), "the page stays while checking");
        assert_eq!(u.checked(T0 + 20, CheckOutcome::Found(release("0.1.1"))), vec![Step::Save, Step::Refresh]);
        assert_eq!(u.phase(), &Phase::Ready { release: release("0.1.1"), file: file() }, "the same release: the file waits on");
        assert_eq!(u.check_asked(), vec![Step::Check, Step::Refresh]);
        assert_eq!(u.checked(T0 + 30, CheckOutcome::Unreachable), vec![Step::Save, Step::Refresh]);
        assert_eq!(u.phase(), &Phase::Ready { release: release("0.1.1"), file: file() }, "a failed check: the file waits on");
        assert_eq!(u.status(T0 + 30).line, text::ready(&v("0.1.1"), true));
        // The hourly check runs from Ready too, and a newer release replaces the waiting file.
        assert_eq!(u.tick(T0 + 30 + EVERY, EVERY), vec![Step::Check]);
        assert_eq!(u.checked(T0 + 31 + EVERY, CheckOutcome::Found(release("0.1.2"))), vec![Step::Save, Step::Download(release("0.1.2")), Step::Refresh]);
        // The same from Found in every place that checks at all.
        for place in [Place::Installed, Place::Elsewhere] {
            let mut u = Updater::new(v("0.1.0"), Record { switches: on(false, true), ..Record::default() }, place);
            u.check_asked();
            u.checked(T0, CheckOutcome::Found(release("0.1.1")));
            assert_eq!(u.phase(), &Phase::Found(release("0.1.1")), "{place:?}");
            assert!(u.status(T0).can_check, "{place:?}");
            assert_eq!(u.check_asked(), vec![Step::Check, Step::Refresh], "{place:?}");
        }
    }

    #[test]
    fn rule_4_automatic_retries_are_bounded() {
        // Downloads: hourly, three times, then the version waits for 检查更新.
        let mut u = fresh(Place::Installed);
        u.tick(T0, 0);
        assert_eq!(u.checked(T0 + 1, CheckOutcome::Found(release("0.1.1"))), vec![Step::Save, Step::Download(release("0.1.1")), Step::Refresh]);
        let mut t = 1;
        for attempt in 1..MAX_DOWNLOAD_ATTEMPTS {
            assert_eq!(u.downloaded(T0 + t, Err(DownloadFailure::Fetch)), vec![Step::Refresh], "attempt {attempt}");
            assert_eq!(u.status(T0 + t).line, format!("{}发现新版本 0.1.1。将在后台自动下载。", text::DOWNLOAD_FAILED));
            assert_eq!(with(Lang::En, || u.status(T0 + t).line), "The update couldn’t be downloaded. Version 0.1.1 is available. It will be downloaded in the background.");
            for at in (t + 60..t + HOUR).step_by(60) {
                // The checks go on meanwhile, and find the same release.
                let steps = u.tick(T0 + at, at);
                if !steps.is_empty() {
                    assert_eq!(steps, vec![Step::Check], "attempt {attempt}: no download for an hour");
                    assert_eq!(u.checked(T0 + at, CheckOutcome::Found(release("0.1.1"))), vec![Step::Save, Step::Refresh], "attempt {attempt}: nor for a check");
                }
            }
            t += HOUR;
            assert_eq!(u.tick(T0 + t, t), vec![Step::Download(release("0.1.1"))], "attempt {attempt}");
        }
        assert_eq!(u.downloaded(T0 + t, Err(DownloadFailure::Fetch)), vec![Step::Save, Step::Refresh], "the last try");
        assert_eq!(u.phase(), &Phase::Idle);
        assert_eq!(u.record().failed_version.as_deref(), Some("0.1.1"));
        let s = u.status(T0 + t);
        assert_eq!(s.line, text::DOWNLOAD_GAVE_UP);
        assert!(s.can_check && !s.can_install);
        assert_eq!(s.page, Some(Some(v("0.1.1"))));
        assert!(run(&mut u, t + 60, t + 3 * EVERY).into_iter().all(|(_, s)| s == Step::Check), "only the hourly checks");
        // The next check finds it again: held back, no download.
        assert_eq!(u.checked(T0 + t + 3 * EVERY, CheckOutcome::Found(release("0.1.1"))), vec![Step::Save, Step::Refresh]);
        assert_eq!(u.phase(), &Phase::Idle);
        // 检查更新 forgives (and writes that) and counts afresh.
        assert_eq!(u.check_asked(), vec![Step::Save, Step::Check, Step::Refresh]);
        assert_eq!(u.checked(T0 + t + 3 * EVERY + 1, CheckOutcome::Found(release("0.1.1"))), vec![Step::Save, Step::Download(release("0.1.1")), Step::Refresh]);
        assert_eq!(u.downloaded(T0 + t + 3 * EVERY + 2, Err(DownloadFailure::Fetch)), vec![Step::Refresh], "counted from one again");

        // Starts that begin by installing the waiting file: twice, then it waits for the button or the exit.
        let saved = ready_waiting().record().clone();
        assert_eq!(saved.pending, Some(release("0.1.1").to_manifest()));
        let mut record = saved;
        for start in 1..=MAX_START_INSTALLS {
            let mut u = Updater::new(v("0.1.0"), record.clone(), Place::Installed);
            assert_eq!(u.pending_to_install(), Some(&release("0.1.1").to_manifest()), "start {start}");
            assert_eq!(u.pending_start_begun(), vec![Step::Save]);
            record = u.record().clone();
            assert_eq!(record.pending_starts, start);
        }
        let mut u = Updater::new(v("0.1.0"), record.clone(), Place::Installed);
        assert!(u.pending_to_install().is_none(), "no third start into the installer");
        assert_eq!(u.resume(Some(file())), vec![Step::Refresh], "the file still waits for the button or the exit");
        assert!(u.status(T0).can_install);
        assert_eq!(u.at_exit(), vec![Step::InstallAtExit(release("0.1.1"), file())]);
    }

    #[test]
    fn idle_requires_ready_and_the_saved_switch_and_reuses_the_button() {
        let mut u = ready_waiting();
        let t = Duration::from_secs;
        assert_eq!(u.idle_wait(t(1), || Some(10)), Some(t(10)));
        u.check_asked();
        assert!(u.idle_tick(T0, t(11), || panic!()).is_empty());
        u.checked(T0, CheckOutcome::Unreachable);
        u.set_switches(on(false, false));
        assert_eq!(u.idle_wait(t(11), || panic!()), None);
        assert!(u.idle_tick(T0, t(11), || panic!()).is_empty());
        assert!(u.at_exit().is_empty());
        assert!(Updater::new(u.current, u.record.clone(), Place::Installed).pending_to_install().is_none());
        u.set_switches(on(false, true));
        assert_eq!(u.idle_wait(t(11), || panic!()), Some(t(0)));
        let idle = || Activity { input: Some((300_000, 0)), ..Activity::default() };
        assert_eq!(u.idle_tick(T0, t(11), idle), vec![Step::Install(release("0.1.1"), file()), Step::Refresh]);
        assert!(u.idle_tick(T0, t(20), idle).is_empty());
        u.install_started(T0, false);
        assert_eq!(u.idle_wait(t(21), || panic!()), None);
        assert!(u.idle_tick(T0, t(22), idle).is_empty());
    }

    #[test]
    fn recheck_applies_a_new_minimum_only_to_the_same_installer() {
        let mut u = ready_waiting();
        let t = Duration::from_secs;
        assert_eq!(u.idle_wait(t(0), || Some(600)), Some(t(600)));
        let mut r = release("0.1.1");
        r.minimum = Some(Box::new(manifest::Minimum { version: r.version, signature: [0; 64] }));
        let mut different = r.clone();
        different.signed.push(0);
        u.check_asked();
        u.checked(T0, CheckOutcome::Found(different));
        assert_eq!(u.idle_wait(t(1), || panic!()), Some(t(599)));
        u.check_asked();
        u.checked(T0, CheckOutcome::Found(r));
        assert_eq!(u.idle_wait(t(2), || panic!()), Some(t(0)));
    }

    #[test]
    fn only_below_minimum_skips_delay_and_still_needs_idle() {
        for (minimum, delay) in [("0.0.9", 42), ("0.1.0", 42), ("0.1.1", 0)] {
            let mut u = fresh(Place::Installed);
            let mut r = release("0.1.1");
            r.minimum = Some(Box::new(manifest::Minimum { version: v(minimum), signature: [0; 64] }));
            u.tick(T0, 0);
            u.checked(T0, CheckOutcome::Found(r));
            u.downloaded(T0, Ok(file()));
            assert_eq!(u.idle_wait(Duration::ZERO, || Some(42)), Some(Duration::from_secs(delay)));
            assert!(u.idle_tick(T0, Duration::ZERO, Activity::default).is_empty());
            let mut resumed = Updater::new(u.current, u.record.clone(), Place::Installed);
            resumed.resume(Some(file()));
            assert_eq!(resumed.idle_wait(Duration::ZERO, || Some(42)), Some(Duration::from_secs(delay)));
        }
    }

    #[test]
    fn rule_5_without_an_idle_signal_only_the_button_or_exit_installs() {
        let mut u = ready_waiting();
        // Hours pass: the file waits; nothing starts on its own.
        assert!(run(&mut u, 60, EVERY - 60).is_empty());
        let s = u.status(T0 + 100);
        assert_eq!(s.line, "0.1.1 已下载。等待闲置或退出时自动安装。点击「重新启动以更新」立即安装。");
        assert!(s.can_check && s.can_install);
        assert_eq!(s.page, Some(Some(v("0.1.1"))));
        // The exit installs it, told not to start the new version; with automatic installation off it does not.
        assert_eq!(u.at_exit(), vec![Step::InstallAtExit(release("0.1.1"), file())]);
        u.set_switches(on(true, false));
        assert_eq!(u.status(T0 + 100).line, "0.1.1 已下载。点击「重新启动以更新」安装。");
        assert!(u.at_exit().is_empty());
        // The button installs now.
        assert_eq!(u.install_asked(T0 + 200), vec![Step::Install(release("0.1.1"), file()), Step::Refresh]);
        assert_eq!(u.status(T0 + 200).line, "正在安装 0.1.1，FinalTools 将重新启动。");
        assert!(!u.status(T0 + 200).can_check && !u.status(T0 + 200).can_install);
        assert!(u.at_exit().is_empty(), "the installer's own close of FinalTools starts no second installer");
        assert_eq!(u.install_started(T0 + 201, true), vec![Step::Refresh]);
        assert_eq!(u.phase(), &Phase::Installing { release: release("0.1.1"), file: file(), since: T0 + 201 });
        // The installer should have closed this copy; when it has not after the timeout, the file waits again.
        assert!(u.tick(T0 + 201 + INSTALL_TIMEOUT_SECS - 1, 500).is_empty());
        assert_eq!(u.tick(T0 + 201 + INSTALL_TIMEOUT_SECS, 500), vec![Step::InstallTimedOut, Step::Refresh]);
        assert!(u.tick(T0 + 202 + INSTALL_TIMEOUT_SECS, 501).is_empty());
        assert_eq!(u.status(T0 + 400).line, text::INSTALL_FAILED);
        assert_eq!(u.phase(), &Phase::Ready { release: release("0.1.1"), file: file() });
        assert!(u.status(T0 + 400).can_check && u.status(T0 + 400).can_install);
        // A start that failed: the file waits, the button works again without another download.
        assert_eq!(u.install_asked(T0 + 500), vec![Step::Install(release("0.1.1"), file()), Step::Refresh]);
        assert_eq!(u.install_started(T0 + 500, false), vec![Step::Refresh]);
        assert_eq!(u.status(T0 + 500).line, text::INSTALL_FAILED);
        assert_eq!(u.phase(), &Phase::Ready { release: release("0.1.1"), file: file() });
        // A loose copy never installs: no button, no exit install.
        let mut u = Updater::new(v("0.1.0"), Record { pending: Some(release("0.1.1").to_manifest()), ..Record::default() }, Place::Elsewhere);
        assert!(u.pending_to_install().is_none());
        assert_eq!(u.resume(Some(file())), vec![Step::Save, Step::Refresh]);
        assert_eq!(u.record().pending, None);
        assert!(u.install_asked(T0).is_empty() && u.at_exit().is_empty());
    }

    #[test]
    fn a_waiting_file_is_installed_at_the_next_start_or_resumed() {
        let saved = ready_waiting().record().clone();
        // The session ended before the exit could install: the next start installs before anything else.
        let mut u = Updater::new(v("0.1.0"), saved.clone(), Place::Installed);
        assert_eq!(u.pending_to_install(), Some(&release("0.1.1").to_manifest()));
        assert_eq!(u.pending_start_begun(), vec![Step::Save]);
        assert_eq!(u.record().pending_starts, 1);
        // The file is not what the manifest says any more (or gone): forgotten, and the check finds it again.
        let mut u = Updater::new(v("0.1.0"), saved.clone(), Place::Installed);
        assert_eq!(u.resume(None), vec![Step::Save, Step::Refresh]);
        assert_eq!(u.record().pending, None);
        assert_eq!(u.phase(), &Phase::Idle);
        assert_eq!(u.status(T0).line, text::found_before(&v("0.1.1")));
        // Whole and matching, in a run that did not install it (the app chose not to, or could not): ready again,
        // told nothing twice.
        let mut u = Updater::new(v("0.1.0"), saved, Place::Installed);
        assert_eq!(u.resume(Some(file())), vec![Step::Refresh]);
        assert_eq!(u.phase(), &Phase::Ready { release: release("0.1.1"), file: file() });
        assert_eq!(u.record().notified.as_deref(), Some("0.1.1"));
    }

    #[test]
    fn a_manifest_no_newer_than_this_version_is_up_to_date() {
        for same_or_older in ["0.1.0", "0.0.9", "0.0.10"] {
            let mut u = fresh(Place::Installed);
            u.tick(T0, 0);
            assert_eq!(u.checked(T0 + 1, CheckOutcome::Found(release(same_or_older))), vec![Step::Save, Step::Refresh], "{same_or_older}");
            assert_eq!(u.record().last_result, Some(LastResult::UpToDate), "{same_or_older}");
            assert_eq!(u.phase(), &Phase::Idle);
        }
    }

    #[test]
    fn a_loose_copy_is_told_once_and_offered_the_page_only() {
        let mut u = fresh(Place::Elsewhere);
        u.tick(T0, 0);
        let steps = u.checked(T0 + 1, CheckOutcome::Found(release("0.1.1")));
        assert_eq!(steps, vec![Step::Save, Step::Notify("FinalTools 有新版本 0.1.1，可在设置的「关于」页查看。".into()), Step::Refresh]);
        assert_eq!(u.record().notified.as_deref(), Some("0.1.1"), "remembered in the record, so a restart does not tell again");
        let s = u.status(T0 + 1);
        assert_eq!(s.line, "发现新版本 0.1.1。此副本不是用安装程序安装的，不会自动安装更新。");
        assert!(!s.can_install && s.can_check);
        assert_eq!(s.page, Some(Some(v("0.1.1"))));
        assert!(u.install_asked(T0).is_empty());
        // Found stays; nothing is downloaded; the next check tells nobody twice.
        assert!(run(&mut u, 60, EVERY - 60).is_empty());
        assert_eq!(u.tick(T0 + 1 + EVERY, 1 + EVERY), vec![Step::Check]);
        assert_eq!(u.checked(T0 + 2 + EVERY, CheckOutcome::Found(release("0.1.1"))), vec![Step::Save, Step::Refresh]);
        assert_eq!(u.phase(), &Phase::Found(release("0.1.1")));
        // A newer one still: told again.
        u.tick(T0 + 2 + 2 * EVERY, 2 + 2 * EVERY);
        assert_eq!(u.checked(T0 + 3 + 2 * EVERY, CheckOutcome::Found(release("0.1.2")))[1], Step::Notify(text::notice(&v("0.1.2"))));
        // A manual check that finds it tells nothing: the person is looking at the page.
        let mut u = fresh(Place::Elsewhere);
        assert_eq!(u.check_asked(), vec![Step::Check, Step::Refresh]);
        assert_eq!(u.status(T0).line, text::CHECKING);
        assert!(!u.status(T0).can_check);
        assert_eq!(u.checked(T0, CheckOutcome::Found(release("0.1.1"))), vec![Step::Save, Step::Refresh]);
    }

    #[test]
    fn a_restart_does_not_announce_the_version_again() {
        // An installed copy: the notice comes with the download; a new run from the saved record finds 0.1.1 again,
        // downloads it again (the file on disk is taken as it is by the app) and says nothing.
        let saved = ready_waiting().record().clone();
        let mut u = Updater::new(v("0.1.0"), Record { pending: None, ..saved.clone() }, Place::Installed);
        assert_eq!(u.tick(T0 + 10 + EVERY, 0), vec![Step::Check]);
        assert_eq!(u.checked(T0 + 11 + EVERY, CheckOutcome::Found(release("0.1.1"))), vec![Step::Save, Step::Download(release("0.1.1")), Step::Refresh]);
        assert_eq!(u.downloaded(T0 + 12 + EVERY, Ok(file())), vec![Step::Save, Step::Refresh], "no second notice");
        // A loose copy: told at Found, once across runs.
        let mut u = fresh(Place::Elsewhere);
        u.tick(T0, 0);
        u.checked(T0 + 1, CheckOutcome::Found(release("0.1.1")));
        let mut u = Updater::new(v("0.1.0"), u.record().clone(), Place::Elsewhere);
        assert_eq!(u.tick(T0 + 1 + EVERY, 0), vec![Step::Check]);
        assert_eq!(u.checked(T0 + 2 + EVERY, CheckOutcome::Found(release("0.1.1"))), vec![Step::Save, Step::Refresh]);
        assert_eq!(u.checked(T0, CheckOutcome::None), vec![], "not checking: ignored");
        u.tick(T0 + 2 + 2 * EVERY, EVERY);
        assert_eq!(u.checked(T0 + 3 + 2 * EVERY, CheckOutcome::Found(release("0.1.2")))[1], Step::Notify(text::notice(&v("0.1.2"))), "0.1.2 is new to it");
    }

    #[test]
    fn the_button_on_a_found_release_downloads_then_installs() {
        let mut u = Updater::new(v("0.1.0"), Record { switches: on(false, true), ..Record::default() }, Place::Installed);
        u.check_asked();
        u.checked(T0, CheckOutcome::Found(release("0.1.1")));
        assert_eq!(u.install_asked(T0), vec![Step::Download(release("0.1.1")), Step::Refresh]);
        assert_eq!(u.status(T0).line, "正在下载 0.1.1…");
        assert!(u.install_asked(T0).is_empty() && u.check_asked().is_empty(), "nothing twice");
        assert!(u.tick(T0 + 60, 60).is_empty());
        assert_eq!(u.downloaded(T0 + 5, Ok(file())), vec![Step::Save, Step::Install(release("0.1.1"), file()), Step::Refresh]);
        assert_eq!(u.record().pending, Some(release("0.1.1").to_manifest()), "remembered: a start after a session end installs it");
        assert_eq!(u.status(T0 + 5).line, "正在安装 0.1.1，FinalTools 将重新启动。");
        assert_eq!(u.install_started(T0 + 6, true), vec![Step::Refresh]);
        assert_eq!(u.phase(), &Phase::Installing { release: release("0.1.1"), file: file(), since: T0 + 6 });
    }

    #[test]
    fn a_press_while_it_is_fetched_unasked_makes_it_the_persons() {
        let mut u = fresh(Place::Installed);
        assert_eq!(u.bar(), None, "nothing is known yet");
        u.tick(T0, 0);
        assert_eq!(u.bar(), Some(Bar::Checking));
        u.checked(T0 + 1, CheckOutcome::Found(release("0.1.1")));
        assert_eq!(u.bar(), Some(Bar::Offer { release: &release("0.1.1"), file: Has::Part }));
        assert_eq!(u.install_asked(T0 + 2), vec![Step::Refresh], "not fetched twice");
        assert_eq!(u.bar(), Some(Bar::Fetching(&release("0.1.1"))));
        assert_eq!(u.downloaded(T0 + 3, Ok(file())), vec![Step::Save, Step::Install(release("0.1.1"), file()), Step::Refresh]);
        assert_eq!((u.bar(), u.failed()), (Some(Bar::Restarting), false));
        u.install_started(T0 + 4, false);
        assert_eq!((u.bar(), u.failed()), (Some(Bar::Offer { release: &release("0.1.1"), file: Has::All }), true), "it can be tried again");
    }

    #[test]
    fn one_that_was_taken_over_and_cut_still_counts_as_one_of_its_own() {
        let mut u = fresh(Place::Installed);
        u.tick(T0, 0);
        u.checked(T0, CheckOutcome::Found(release("0.1.1")));
        let mut now = T0;
        for n in 1..=MAX_DOWNLOAD_ATTEMPTS {
            u.install_asked(now);
            assert_eq!(u.downloaded(now, Err(DownloadFailure::Fetch)), vec![Step::Refresh]);
            now += HOUR;
            let again = u.auto_download(Some(now));
            assert_eq!(!again.is_empty(), n < MAX_DOWNLOAD_ATTEMPTS, "after {n}");
        }
        assert_eq!(u.bar(), Some(Bar::Offer { release: &release("0.1.1"), file: Has::Nothing }), "the button stays");
        assert!(u.status(now).line.contains(text::INSTALL.s()), "and nothing is said to come on its own");
    }

    #[test]
    fn the_bar_offers_nothing_to_a_copy_that_cannot_install_it() {
        for place in [Place::Elsewhere, Place::Development] {
            let mut u = fresh(place);
            u.tick(T0, 0);
            assert_eq!(u.bar(), None, "{place:?}: plug-ins need not wait for its check");
            u.checked(T0, CheckOutcome::Found(release("0.1.1")));
            assert_eq!(u.bar(), None, "{place:?}");
        }
    }

    #[test]
    fn what_did_not_verify_is_not_retried_on_its_own() {
        let mut u = fresh(Place::Installed);
        u.tick(T0, 0);
        assert_eq!(u.checked(T0 + 1, CheckOutcome::Unverifiable { version: Some(v("0.1.1")) }), vec![Step::Save, Step::Refresh]);
        assert_eq!(u.record().failed_version.as_deref(), Some("0.1.1"));
        let s = u.status(T0 + 1);
        assert_eq!(s.line, if crate::key::PUBLIC_KEY.is_none() { text::NO_KEY } else { text::UNVERIFIABLE });
        assert_eq!(s.page, Some(Some(v("0.1.1"))));
        assert!(!s.can_install);
        // The next check brings a verified 0.1.1 (the owner fixed the manifest): still held back, it failed once.
        u.tick(T0 + 1 + EVERY, 1 + EVERY);
        assert_eq!(u.checked(T0 + 2 + EVERY, CheckOutcome::Found(release("0.1.1"))), vec![Step::Save, Step::Refresh]);
        assert_eq!(u.phase(), &Phase::Idle);
        assert_eq!(u.record().last_result, Some(LastResult::Unverifiable));
        // A newer version is not held back by it.
        u.tick(T0 + 2 + 2 * EVERY, 2 + 2 * EVERY);
        assert_eq!(u.checked(T0 + 3 + 2 * EVERY, CheckOutcome::Found(release("0.1.2"))), vec![Step::Save, Step::Download(release("0.1.2")), Step::Refresh]);
        // 检查更新 forgives: the person asked.
        let mut u = fresh(Place::Installed);
        u.tick(T0, 0);
        u.checked(T0 + 1, CheckOutcome::Unverifiable { version: Some(v("0.1.1")) });
        assert_eq!(u.check_asked(), vec![Step::Save, Step::Check, Step::Refresh]);
        assert_eq!(u.record().failed_version, None);
        assert_eq!(u.checked(T0 + 20, CheckOutcome::Found(release("0.1.1"))), vec![Step::Save, Step::Download(release("0.1.1")), Step::Refresh]);
        // A body with no version at all: remembered as unverifiable, nothing to hold back.
        let mut u = fresh(Place::Installed);
        u.check_asked();
        u.checked(T0, CheckOutcome::Unverifiable { version: None });
        assert_eq!(u.record().failed_version, None);
        assert_eq!(u.status(T0).page, Some(None), "the latest release's page");
    }

    #[test]
    fn a_wrong_hash_holds_the_version_back_and_a_cut_download_waits_an_hour() {
        let mut u = fresh(Place::Installed);
        u.tick(T0, 0);
        u.checked(T0 + 1, CheckOutcome::Found(release("0.1.1")));
        assert_eq!(u.downloaded(T0 + 10, Err(DownloadFailure::Fetch)), vec![Step::Refresh]);
        assert_eq!(u.status(T0 + 10).line, format!("{}发现新版本 0.1.1。将在后台自动下载。", text::DOWNLOAD_FAILED));
        assert!(run(&mut u, 60, 10 + HOUR - 60).is_empty(), "no download for an hour");
        assert_eq!(u.tick(T0 + 10 + HOUR, 4000), vec![Step::Download(release("0.1.1"))]);
        assert_eq!(u.downloaded(T0 + 4000, Err(DownloadFailure::Hash)), vec![Step::Save, Step::Refresh]);
        assert_eq!(u.record().failed_version.as_deref(), Some("0.1.1"));
        assert_eq!(u.record().pending, None, "nothing waits");
        assert_eq!(u.phase(), &Phase::Idle);
        let s = u.status(T0 + 4000);
        assert_eq!(s.line, text::HASH_FAILED);
        assert_eq!(s.page, Some(Some(v("0.1.1"))));
        assert!(s.can_check && !s.can_install);
        // The next check, due by now, finds the same version: held back, no download.
        assert_eq!(u.tick(T0 + 4060, 4060), vec![Step::Check]);
        assert_eq!(u.checked(T0 + 4061, CheckOutcome::Found(release("0.1.1"))), vec![Step::Save, Step::Refresh]);
        assert_eq!(u.phase(), &Phase::Idle);
        assert!(run(&mut u, 4120, 4061 + EVERY - 60).is_empty(), "no download on its own");
        assert_eq!(u.status(T0 + 4061 + EVERY).line, text::HASH_FAILED, "what went wrong stays on the page until the person acts");
    }

    #[test]
    fn a_check_on_its_own_does_not_shorten_the_wait_after_a_cut_download() {
        let cut = || {
            let mut u = fresh(Place::Installed);
            u.tick(T0, 0);
            u.checked(T0, CheckOutcome::Found(release("0.1.1")));
            assert_eq!(u.downloaded(T0 + 1800, Err(DownloadFailure::Fetch)), vec![Step::Refresh], "cut half an hour in");
            assert_eq!(u.tick(T0 + EVERY, EVERY), vec![Step::Check]);
            u
        };
        let mut u = cut();
        assert_eq!(u.checked(T0 + EVERY + 1, CheckOutcome::Found(release("0.1.1"))), vec![Step::Save, Step::Refresh], "the same release waits on");
        assert!(run(&mut u, EVERY + 60, 1800 + HOUR - 60).is_empty());
        assert_eq!(u.tick(T0 + 1800 + HOUR, 1800 + HOUR), vec![Step::Download(release("0.1.1"))]);
        // Another release does not wait for it, and neither does the person.
        assert_eq!(cut().checked(T0 + EVERY + 1, CheckOutcome::Found(release("0.1.2"))), vec![Step::Save, Step::Download(release("0.1.2")), Step::Refresh]);
        let mut u = cut();
        u.checked(T0 + EVERY + 1, CheckOutcome::Found(release("0.1.1")));
        u.check_asked();
        assert_eq!(u.checked(T0 + EVERY + 2, CheckOutcome::Found(release("0.1.1"))), vec![Step::Save, Step::Download(release("0.1.1")), Step::Refresh]);
    }

    #[test]
    fn a_successful_retry_clears_the_old_failure() {
        // A cut download, then one that arrives: the failure text is gone.
        let mut u = fresh(Place::Installed);
        u.tick(T0, 0);
        u.checked(T0 + 1, CheckOutcome::Found(release("0.1.1")));
        u.downloaded(T0 + 10, Err(DownloadFailure::Fetch));
        assert!(u.status(T0 + 10).line.starts_with(text::DOWNLOAD_FAILED.s()));
        u.tick(T0 + 10 + HOUR, 4000);
        u.downloaded(T0 + 4000, Ok(file()));
        assert_eq!(u.status(T0 + 4000).line, text::ready(&v("0.1.1"), true));
        // A failed start, then one that starts.
        u.install_asked(T0 + 4100);
        u.install_started(T0 + 4100, false);
        assert_eq!(u.status(T0 + 4100).line, text::INSTALL_FAILED);
        u.install_asked(T0 + 4200);
        assert_eq!(u.status(T0 + 4200).line, text::installing(&v("0.1.1")));
        u.install_started(T0 + 4200, true);
        assert_eq!(u.status(T0 + 4200).line, text::installing(&v("0.1.1")));
        // A hash failure, then a check that finds a newer release.
        let mut u = Updater::new(v("0.1.0"), Record { switches: on(false, true), ..Record::default() }, Place::Installed);
        u.check_asked();
        u.checked(T0, CheckOutcome::Found(release("0.1.1")));
        u.install_asked(T0);
        u.downloaded(T0, Err(DownloadFailure::Hash));
        assert_eq!(u.status(T0).line, text::HASH_FAILED);
        u.check_asked();
        u.checked(T0 + 10, CheckOutcome::Found(release("0.1.2")));
        assert_eq!(u.status(T0 + 10).line, format!("{}{}", text::found(&v("0.1.2")), text::CLICK_TO_INSTALL));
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
    }

    // ------------------------------------------------------------------------------------------ the random sequences

    /// A small linear congruential generator: the same sequences every run, no dependency.
    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            self.0 >> 33
        }

        fn below(&mut self, n: u64) -> u64 {
            self.next() % n
        }

        fn chance(&mut self, percent: u64) -> bool {
            self.below(100) < percent
        }
    }

    const SEQUENCES: u64 = 2000;
    const EVENTS: usize = 60;
    const POOL: [&str; 4] = ["0.0.9", "0.1.0", "0.1.1", "0.1.2"];

    #[derive(Clone, Debug)]
    enum Event {
        Tick,
        Checked(CheckOutcome),
        Downloaded(Result<PathBuf, DownloadFailure>),
        InstallStarted(bool),
        Switches { s: Switches, write_fails: bool },
        CheckAsked,
        InstallAsked,
        /// The person's 退出, then a new run from the saved record: the start may install the waiting file (an
        /// installer that comes back to this version), else the run resumes it when its file is whole.
        Exit { place: Place, file_whole: bool },
        /// A session that ended, or a crash: no exit steps, a new run.
        Restart { place: Place, file_whole: bool },
    }

    fn any_place(rng: &mut Rng) -> Place {
        match rng.below(10) {
            0..=5 => Place::Installed,
            6..=8 => Place::Elsewhere,
            _ => Place::Development,
        }
    }

    fn any_event(rng: &mut Rng) -> Event {
        match rng.below(100) {
            0..=29 => Event::Tick,
            30..=49 => Event::Checked(match rng.below(10) {
                0..=4 => CheckOutcome::Found(release(POOL[rng.below(POOL.len() as u64) as usize])),
                5 => CheckOutcome::None,
                6 => CheckOutcome::Unreachable,
                7 => CheckOutcome::Http(500),
                8 => CheckOutcome::Unverifiable { version: if rng.chance(50) { Some(v("0.1.1")) } else { None } },
                _ => CheckOutcome::NoKey,
            }),
            50..=64 => Event::Downloaded(match rng.below(3) {
                0 => Ok(file()),
                1 => Err(DownloadFailure::Hash),
                _ => Err(DownloadFailure::Fetch),
            }),
            65..=72 => Event::InstallStarted(rng.chance(50)),
            73..=82 => Event::Switches { s: on(rng.chance(60), rng.chance(70)), write_fails: rng.chance(30) },
            83..=89 => Event::CheckAsked,
            90..=94 => Event::InstallAsked,
            95..=97 => Event::Exit { place: any_place(rng), file_whole: rng.chance(70) },
            _ => Event::Restart { place: any_place(rng), file_whole: rng.chance(70) },
        }
    }

    /// What the harness keeps of a run, next to the policy, to check the bounds without reading its insides.
    #[derive(Default)]
    struct Seen {
        /// Downloads on their own in this run, of the one version last tried (another version's tries are forgotten,
        /// as the policy forgets them), and the time of the last download that was cut.
        version: Option<Version>,
        auto_downloads: u32,
        last_cut: Option<(Version, u64)>,
    }

    impl Seen {
        fn of(&mut self, v: Version) -> &mut Seen {
            if self.version != Some(v) {
                *self = Seen { version: Some(v), last_cut: self.last_cut, ..Seen::default() };
            }
            self
        }
    }

    /// How a run ends and the next begins: where the next copy stands, whether the downloaded file is still whole,
    /// and whether the person's 退出 ended the run (else a session end or a crash).
    #[derive(Clone, Copy)]
    struct Again {
        p: Place,
        file_whole: bool,
        exit: bool,
    }

    /// A new run from the saved record: the exit's steps, the start's checks, and the start's or the resume's steps.
    fn new_run(rng: &mut Rng, u: &mut Updater, saved: &mut Record, current: Version, again: Again, ctx: &dyn Fn(Place) -> String) -> Vec<Step> {
        let Again { p, file_whole, exit } = again;
        let mut steps = Vec::new();
        if exit {
            steps = u.at_exit();
            for s in &steps {
                assert!(matches!(s, Step::InstallAtExit(..)), "the exit asks for nothing but the install: {s:?}: {}", ctx(p));
                assert!(u.switches().install_on_exit && matches!(u.phase(), Phase::Ready { .. }), "rule 5: an exit install without the switch or a file: {}", ctx(p));
            }
        }
        *u = Updater::new(current, saved.clone(), p);
        // Rule 4: nothing stale at start, and the start installs the waiting file a bounded number of times.
        for s in [&u.record().failed_version, &u.record().notified] {
            assert!(s.as_deref().and_then(Version::parse).is_none_or(|x| x > current), "rule 4: stale version kept at start: {}", ctx(p));
        }
        assert!(!matches!(&u.record().last_result, Some(LastResult::Found { version }) if Version::parse(version).is_none_or(|x| x <= current)), "rule 4: a stale result kept at start: {}", ctx(p));
        assert!(u.record().pending.as_ref().is_none_or(|m| Version::parse(&m.version).is_some_and(|x| x > current)), "rule 4: a stale installer kept at start: {}", ctx(p));
        let mut begun = 0;
        while u.pending_to_install().is_some() && rng.chance(50) {
            assert_eq!(p, Place::Installed, "a start installs only in an installed copy: {}", ctx(p));
            assert_eq!(u.pending_start_begun(), vec![Step::Save]);
            *saved = u.record().clone();
            *u = Updater::new(current, saved.clone(), p);
            begun += 1;
            assert!(begun <= MAX_START_INSTALLS, "rule 4: start install {begun}: {}", ctx(p));
        }
        let verified = (file_whole && u.record().pending.is_some()).then(file);
        let resumed = u.resume(verified);
        if resumed.contains(&Step::Save) {
            *saved = u.record().clone();
        }
        assert!(u.record() == saved, "the start leaves the record as written: {}", ctx(p));
        steps.extend(resumed);
        steps
    }

    #[test]
    fn rules_1_to_5_hold_over_random_event_sequences() {
        let current = v("0.1.0");
        let not_newer: Vec<Version> = POOL.iter().map(|s| v(s)).filter(|p| *p <= current).collect();
        for seed in 0..SEQUENCES {
            let mut rng = Rng(seed * 7919 + 1);
            let mut place = any_place(&mut rng);
            let mut u = Updater::new(current, Record::default(), place);
            let mut saved = u.record().clone();
            let (mut now, mut uptime) = (T0, 0u64);
            let mut seen = Seen::default();
            let mut trail: Vec<String> = Vec::new();
            for _ in 0..EVENTS {
                let gap = if rng.chance(30) { 0 } else { rng.below(2 * HOUR) };
                now += gap;
                uptime += gap;
                let event = any_event(&mut rng);
                trail.push(format!("{event:?} at +{}", now - T0));
                let ctx = |place: Place| format!("seed {seed}, place {place:?}, trail:\n  {}", trail.join("\n  "));
                let before = u.clone();
                let direct = matches!(event, Event::CheckAsked | Event::InstallAsked);
                let new_run_event = matches!(event, Event::Exit { .. } | Event::Restart { .. });
                let steps = match event.clone() {
                    Event::Tick => u.tick(now, uptime),
                    Event::Checked(o) => u.checked(now, o),
                    Event::Downloaded(r) => u.downloaded(now, r),
                    Event::InstallStarted(ok) => u.install_started(now, ok),
                    Event::Switches { s, write_fails } => {
                        let to_save = u.record_with(s);
                        assert_eq!(u, before, "record_with changed something: {}", ctx(place));
                        if write_fails {
                            Vec::new()
                        } else {
                            saved = to_save.clone();
                            let steps = u.set_switches(s);
                            assert_eq!(u.record(), &to_save, "rule 3: the record is not the one written: {}", ctx(place));
                            steps
                        }
                    }
                    Event::CheckAsked => u.check_asked(),
                    Event::InstallAsked => u.install_asked(now),
                    Event::Exit { place: p, file_whole } | Event::Restart { place: p, file_whole } => {
                        let exit = matches!(event, Event::Exit { .. });
                        let steps = new_run(&mut rng, &mut u, &mut saved, current, Again { p, file_whole, exit }, &ctx);
                        place = p;
                        uptime = 0;
                        seen = Seen::default();
                        steps
                    }
                };
                // Rule 1 and 2: every network step consented, none in a development build.
                for step in steps.iter().filter(|s| s.is_network()) {
                    assert!(place != Place::Development, "rule 2: {step:?} in a development build: {}", ctx(place));
                    assert!(u.switches().auto_check || direct, "rule 1: {step:?} without consent: {}", ctx(place));
                    if let Step::Download(r) = step {
                        assert_eq!(place, Place::Installed, "a download outside an installed copy: {}", ctx(place));
                        if matches!(u.phase(), Phase::Downloading { manual: false, .. }) {
                            let s = seen.of(r.version);
                            s.auto_downloads += 1;
                            let n = s.auto_downloads;
                            assert!(n <= MAX_DOWNLOAD_ATTEMPTS, "rule 4: download {n} on its own of {}: {}", r.version, ctx(place));
                            // The hour between retries on their own; a switch just turned on is the person's doing.
                            if let (Some((cut, at)), false) = (seen.last_cut, matches!(event, Event::Switches { .. })) {
                                if cut == r.version {
                                    assert!(now >= at + RETRY_DOWNLOAD_AFTER_SECS, "rule 4: a retry {} s after the cut: {}", now - at, ctx(place));
                                }
                            }
                        }
                    }
                }
                // Rule 5: an install only for the button (now, or as soon as its download is here), the exit install
                // only at the person's exit.
                for step in &steps {
                    match step {
                        Step::Install(..) => {
                            let button = matches!(event, Event::InstallAsked) || (matches!(event, Event::Downloaded(Ok(_))) && matches!(before.phase(), Phase::Downloading { manual: true, .. }));
                            assert!(button, "rule 5: {step:?} without the button: {}", ctx(place));
                            assert_eq!(place, Place::Installed, "rule 5: an install outside an installed copy: {}", ctx(place));
                        }
                        Step::InstallAtExit(..) => assert!(matches!(event, Event::Exit { .. }), "rule 5: {step:?} not at the exit: {}", ctx(place)),
                        _ => {}
                    }
                }
                // The harness's own bookkeeping of cuts, checks and forgiveness.
                match &event {
                    Event::Downloaded(Err(DownloadFailure::Fetch)) => {
                        if let Phase::Downloading { release, manual: false } = before.phase() {
                            seen.last_cut = Some((release.version, now));
                        }
                    }
                    Event::Switches { .. } | Event::InstallAsked => seen.last_cut = None,
                    Event::CheckAsked if !steps.is_empty() => seen = Seen::default(),
                    _ => {}
                }
                // Rule 3: a changed record comes with a Save (the switches' own path and the start are checked above).
                if !matches!(event, Event::Switches { .. }) && !new_run_event && u.record() != &saved {
                    assert!(steps.contains(&Step::Save), "rule 3: the record changed without a Save: {}", ctx(place));
                }
                if steps.contains(&Step::Save) {
                    saved = u.record().clone();
                }
                // Rule 4: a way forward from every state, no button named that is not there, no stale version.
                let s = u.status(now);
                if place == Place::Development {
                    assert!(!s.can_check && !s.can_install && s.page.is_some() && s.line == text::DEV_BUILD, "rule 2: {s:?}: {}", ctx(place));
                } else {
                    let under_way = matches!(u.phase(), Phase::Checking { .. } | Phase::Downloading { .. } | Phase::Installing { .. });
                    assert!(s.can_check || under_way, "rule 4: no check from {:?}: {}", u.phase(), ctx(place));
                    assert!(!s.line.contains(text::INSTALL.s()) || s.can_install, "rule 4: {} named but not shown: {s:?}: {}", text::INSTALL, ctx(place));
                    assert!(!s.can_install || (place == Place::Installed && matches!(u.phase(), Phase::Found(_) | Phase::Ready { .. })), "the button shown with nothing to install: {s:?}: {}", ctx(place));
                    assert!(!s.line.contains("发现新版本") || s.page.is_some(), "rule 4: a version named without its page: {s:?}: {}", ctx(place));
                    for stale in &not_newer {
                        assert!(!s.line.contains(&text::found(stale)), "rule 4: {stale} named as new: {s:?}: {}", ctx(place));
                    }
                }
            }
        }
    }
}
