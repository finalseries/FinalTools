//! The hub of PR 9's pages (04-preferences' plan PR-10 and PR-11): 剪贴板历史 (REQ-428, REQ-429), 动作 (REQ-430),
//! 数据 (REQ-431, REQ-432, REQ-437) and 关于 (REQ-436). Each edit is applied against the values the page showed,
//! under the store's generation, as the 常规 page's ([`super::general_apply`]); anything that removes data is
//! confirmed first in a dialog that defaults to 取消 (SAFE-404).
//!
//! It also holds two pieces of state: whether 详细日志 is on, which [`super::trace`] reads, and the clipboard hold.
//! When `clipboard.json` could not be used at start, the engine runs on the defaults but with 最大条数, 保留天数
//! and 图片总量上限 at their range maxima ([`clipfields::held`]), so the reset removes nothing already recorded.
//! The hold ends when 按当前设置整理历史 runs, when one of those three is edited (the removal confirmed first), or
//! when a usable `clipboard.json` arrives from outside.

use std::cell::Cell;
#[cfg(any(test, feature = "desktop-tests"))]
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

#[cfg(not(feature = "desktop-tests"))]
use ft_actions_core::action::Outcome as ActionOutcome;
use ft_actions_core::settings::ActionSettings;
#[cfg(not(feature = "desktop-tests"))]
use ft_actions_win::System as _;
use ft_clip_core::history::Clear;
use ft_clip_core::settings::ClipSettings;
use ft_prefs_core::actionfields::{self, ActionsEdit};
use ft_prefs_core::clipfields::{self, ClipEdit, ClipField};
use ft_prefs_core::diagnostics::{self, readout, ClipCounts, Counts, Facts, Monitor, Os};
use ft_prefs_core::groups::{Group, Holder, Value};
use ft_prefs_core::notice::Report;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Gdi::HFONT;

use crate::settings::more::{self, AboutNow, ClipNow, Clearing, DataNow, Done, Folder, MoreHooks};
use crate::storage::SaveRefusal;
use crate::util::log;

/// 详细日志 (REQ-437): whether [`super::trace`] writes.
static VERBOSE: AtomicBool = AtomicBool::new(false);
/// Test builds: the trace writes whatever 详细日志 says, unless a test asks it to follow the switch ([`start_log`]).
static TRACE_ALWAYS: AtomicBool = AtomicBool::new(false);

thread_local! {
    /// The clipboard group was reset at start and its removals are still held.
    static HELD: Cell<bool> = const { Cell::new(false) };
}

/// The log's file names, in the data folder ([`ft_win_common::util::open_log`]'s).
const LOG: &str = "launcher.log";
const LOG_KEPT: &str = "launcher.log.1";

pub(super) mod text {
    pub use crate::settings::more::text::{FILE_CHANGED, NOT_SAVED};
    pub const NOT_READY: &str = "剪贴板历史还在启动，请稍后再试。";
    pub const REMOVE_TITLE: &str = "移除剪贴板历史";
    pub const REMOVE_OK: &str = "移除";
    pub fn remove(n: usize) -> String {
        format!("按新的设置，将移除 {n} 条剪贴板历史，移除后无法恢复。")
    }
    pub const DEFAULTS_TITLE: &str = "恢复默认搜索引擎";
    pub const DEFAULTS: &str = "搜索引擎列表将恢复为默认的几项，你添加或修改过的搜索引擎都会删除。";
    pub const DEFAULTS_OK: &str = "恢复默认";
    pub const USAGE_TITLE: &str = "清空使用历史";
    pub const USAGE: &str = "将清空最近区和学习记录。自添条目、别名、固定的条目和各项设置都会保留。";
    pub const LOG_TITLE: &str = "清空日志";
    pub const LOG: &str = "将清空日志文件 launcher.log，并删除较早的 launcher.log.1。设置和数据都不受影响。";
    pub const CLEAR_OK: &str = "清空";
    pub const USAGE_DONE: &str = "已清空使用历史。";
    pub fn clipboard_done(n: usize) -> String {
        format!("已移除 {n} 条剪贴板历史。")
    }
    pub const CLIPBOARD_NONE: &str = "剪贴板历史不可用，没有清空。";
    pub const CLIPBOARD_FAILED: &str = "剪贴板历史没能清空，请重试。";
    pub const LOG_DONE: &str = "已清空日志。";
    pub const LOG_FAILED: &str = "日志没能全部清空，请稍后重试。";
    pub const OPEN_FAILED: &str = "无法打开文件夹。";
    pub const COPIED: &str = "已复制诊断信息。";
    pub const COPY_FAILED: &str = "诊断信息没能复制，请重试。";
    pub const LICENCE: &str = "MIT OR Apache-2.0";
}

/// The third-party notices `build.rs` wrote (D13).
const NOTICES: &str = include_str!(concat!(env!("OUT_DIR"), "/notices.txt"));

pub(super) fn verbose() -> bool {
    VERBOSE.load(Ordering::Relaxed) || TRACE_ALWAYS.load(Ordering::Relaxed)
}

/// At start: 详细日志 as the preferences say. Test builds trace always, as before, unless `test-verbose-rule.txt` is
/// in the data folder: then the trace follows the switch, as in a normal build.
pub(super) fn start_log(data_dir: &Path, prefs_verbose: bool) {
    VERBOSE.store(prefs_verbose, Ordering::Relaxed);
    let always = cfg!(feature = "desktop-tests") && !data_dir.join("test-verbose-rule.txt").exists();
    TRACE_ALWAYS.store(always, Ordering::Relaxed);
}

/// Preferences accepted from outside: 详细日志 follows, and the 数据 page shows it.
pub(super) fn prefs_changed(verbose: bool) {
    VERBOSE.store(verbose, Ordering::Relaxed);
    more::refresh();
}

/// At start, from the cutoff's report: the clipboard group runs its defaults because its file could not be used.
pub(super) fn hold_from(report: &[(Holder, Report)]) {
    let reset = report.iter().any(|(h, r)| *h == Holder::Group(Group::Clipboard) && matches!(r, Report::Defaults(_)));
    HELD.with(|h| h.set(reset));
    if reset {
        log("clipboard history: the settings were reset; 最大条数, 保留天数 and 图片总量上限 are held until confirmed");
    }
}

pub(super) fn held() -> bool {
    HELD.with(|h| h.get())
}

/// The settings the engine runs on for stored settings `c`: `c`, or `c` with the hold.
pub(super) fn engine_view(c: ClipSettings) -> ClipSettings {
    if held() {
        clipfields::held(&c)
    } else {
        c
    }
}

/// A usable `clipboard.json` arrived from outside: it is what the person wants, hold or not.
pub(super) fn end_hold() {
    if HELD.with(|h| h.replace(false)) {
        log("clipboard history: the hold ended");
    }
}

pub(super) fn install() {
    more::install(MoreHooks {
        clip_current,
        clip_apply,
        actions_current,
        actions_apply,
        data_current,
        clear,
        verbose: set_verbose,
        open,
        copy_diagnostics,
        about,
    });
}

/// The owner, DPI and font of a confirm: over the settings window.
fn dialog_parts() -> (HWND, u32, HFONT) {
    let owner = crate::settings::window().unwrap_or_else(|| super::handles().hwnd);
    let (dpi, font) = super::with(|a| (a.font_dpi, a.font)).unwrap_or((96, HFONT::default()));
    (owner, dpi, font)
}

/// A confirm that defaults to 取消; test builds say it is open in the state file while it is.
fn confirm(title: &str, body: &str, ok: &str) -> bool {
    let (owner, dpi, font) = dialog_parts();
    #[cfg(feature = "desktop-tests")]
    {
        super::with(|a| a.dialog_open = Some(title.to_string()));
        super::write_test_state();
    }
    let yes = crate::dialogs::ask_confirm(owner, title, body, ok, dpi, font);
    #[cfg(feature = "desktop-tests")]
    {
        super::with(|a| a.dialog_open = None);
        super::write_test_state();
    }
    log(&format!("settings: confirm 「{title}」 {}", if yes { "accepted" } else { "cancelled" }));
    yes
}

enum Saved {
    Done,
    Stale,
    Refused,
}

/// One save of `group` under generation `seen`, as [`super::general_apply`] saves: on a first Stale, the outside
/// change is drained and the save tried once more if `still` holds over the values as they are then.
fn save(group: Group, mut seen: u64, value: &Value, still: impl Fn(&super::App) -> bool) -> Saved {
    for attempt in 0..2 {
        let Some(r) = super::with(|a| a.store.save_unless_accepted_since(value.clone(), seen)) else { return Saved::Refused };
        match r {
            Ok(()) => return Saved::Done,
            Err(SaveRefusal::Stale { now }) if attempt == 0 => {
                log(&format!("settings: {} changed under an edit; tried again", group.file()));
                seen = now;
                super::drain_mailboxes();
                if !super::with(|a| still(a)).unwrap_or(false) {
                    return Saved::Stale;
                }
            }
            Err(SaveRefusal::Stale { .. }) => {
                super::drain_mailboxes();
                return Saved::Stale;
            }
            Err(SaveRefusal::Refused(e)) => {
                log(&format!("settings: {} not saved ({e:?})", group.file()));
                return Saved::Refused;
            }
        }
    }
    Saved::Stale
}

// 剪贴板历史

fn clip_current() -> Option<ClipNow> {
    let stored = super::with(|a| a.clip)?;
    Some(ClipNow { stored, held: held() })
}

/// Whether the engine, moved to `target`, removes anything the person did not confirm: `Ok(true)` to go on.
fn confirm_removal(target: ClipSettings) -> Result<bool, String> {
    let engine = super::with(|a| a.history.engine.clone()).flatten();
    let n = match engine {
        Some(e) => e.would_remove(target).ok_or_else(|| text::NOT_READY.to_string())?,
        // Still starting (or taken by a shown history): the count is unknown.
        None if super::with(|a| a.engine_start.is_some()).unwrap_or(false) => return Err(text::NOT_READY.to_string()),
        // No engine runs, so no history: nothing to remove.
        None => 0,
    };
    log(&format!("settings: the clipboard settings change would remove {n} items"));
    Ok(n == 0 || confirm(text::REMOVE_TITLE, &text::remove(n), text::REMOVE_OK))
}

/// Whether `edit` is one the hold concerns: it runs the dry run against the settings without the hold.
fn ends_hold(edit: ClipEdit) -> bool {
    match edit {
        ClipEdit::Tidy => true,
        ClipEdit::Number(f, _) => matches!(f, ClipField::MaxItems | ClipField::RetentionDays | ClipField::ImageTotal),
        ClipEdit::Record(_) | ClipEdit::DefaultTake(_) => false,
    }
}

fn clip_apply(edit: ClipEdit, base: ClipSettings) -> Done<ClipNow> {
    let now = || clip_current().unwrap_or(ClipNow { stored: base, held: held() });
    let refused = |reason: &str| Done::Refused { reason: reason.to_string(), now: now() };
    let Some(seen) = super::with(|a| a.store.accepted(Group::Clipboard)) else { return refused(text::NOT_SAVED) };
    super::drain_mailboxes();
    let Some(current) = super::with(|a| a.clip) else { return refused(text::NOT_SAVED) };
    if current != base {
        log("settings: a 剪贴板历史 edit was made on values that had changed; nothing written");
        return Done::Stale(now());
    }
    let next = edit.apply(&current);
    let tidy = edit == ClipEdit::Tidy;
    if next == current && !(tidy && held()) {
        return Done::Same(now());
    }
    // REQ-429: what the engine runs on after the edit, counted before anything is written.
    let ending = held() && ends_hold(edit);
    let target = if held() && !ending { clipfields::held(&next) } else { next };
    match confirm_removal(target) {
        Err(reason) => return refused(&reason),
        Ok(false) => return Done::Cancelled(now()),
        Ok(true) => {}
    }
    // The confirm's own messages may have brought an outside change.
    super::drain_mailboxes();
    if super::with(|a| a.clip != base).unwrap_or(true) {
        return Done::Stale(now());
    }
    if next != current {
        let seen = super::with(|a| a.store.accepted(Group::Clipboard)).unwrap_or(seen);
        match save(Group::Clipboard, seen, &Value::Clipboard(next), |a| a.clip == base) {
            Saved::Done => {}
            Saved::Stale => return Done::Stale(now()),
            Saved::Refused => return refused(text::NOT_SAVED),
        }
    }
    if ending {
        end_hold();
    }
    super::history_settings_saved(next);
    Done::Applied(now())
}

// 动作

fn actions_current() -> Option<ActionSettings> {
    super::with(|a| a.session.action_settings().clone())
}

fn actions_apply(edit: &ActionsEdit, base: &ActionSettings) -> Done<ActionSettings> {
    let now = || actions_current().unwrap_or_else(|| base.clone());
    let Some(seen) = super::with(|a| a.store.accepted(Group::Actions)) else {
        return Done::Refused { reason: text::NOT_SAVED.to_string(), now: now() };
    };
    super::drain_mailboxes();
    let Some(current) = actions_current() else { return Done::Refused { reason: text::NOT_SAVED.to_string(), now: now() } };
    if current != *base {
        log("settings: a 动作 edit was made on values that had changed; nothing written");
        return Done::Stale(current);
    }
    let next = match actionfields::apply(&current, edit) {
        Ok(n) => n,
        Err(r) => return Done::Refused { reason: r.text(), now: current },
    };
    if next == current {
        return Done::Same(current);
    }
    if *edit == ActionsEdit::DefaultEngines && !confirm(text::DEFAULTS_TITLE, text::DEFAULTS, text::DEFAULTS_OK) {
        return Done::Cancelled(now());
    }
    let base = base.clone();
    match save(Group::Actions, seen, &Value::Actions(next.clone()), move |a| *a.session.action_settings() == base) {
        Saved::Done => {}
        Saved::Stale => return Done::Stale(now()),
        Saved::Refused => return Done::Refused { reason: text::NOT_SAVED.to_string(), now: now() },
    }
    super::apply_action_settings(next);
    Done::Applied(now())
}

// 数据

fn data_dir() -> Option<PathBuf> {
    super::with(|a| a.store.dir().to_path_buf())
}

fn size_of(p: &Path) -> u64 {
    std::fs::metadata(p).map_or(0, |m| m.len())
}

fn clip_readouts() -> Option<(ClipCounts, u64, u64)> {
    let engine = super::with(|a| a.history.engine.clone()).flatten()?;
    let r = engine.readouts()?;
    Some((ClipCounts { total: r.total, text: r.text, image: r.image, files: r.files, pinned: r.pinned }, r.image_bytes, r.disk_bytes))
}

fn counts(clip: Option<ClipCounts>) -> Option<Counts> {
    super::with(|a| Counts::of(a.session.user(), &a.prefs, a.session.action_settings(), clip))
}

fn data_current() -> DataNow {
    let Some(dir) = data_dir() else { return DataNow::default() };
    let clip = clip_readouts();
    let c = counts(clip.map(|(k, _, _)| k)).unwrap_or_default();
    let usage = super::with(|a| diagnostics::usage_bytes(a.session.user())).unwrap_or(0);
    let files: u64 = Group::ALL.iter().map(|g| size_of(&dir.join(g.file()))).sum::<u64>()
        + size_of(&dir.join(ft_launcher_core::persist::USER_DATA_FILE)).saturating_sub(usage);
    let log_bytes = size_of(&dir.join(LOG)) + size_of(&dir.join(LOG_KEPT));
    DataNow {
        dir: dir.display().to_string(),
        settings: readout::settings(&c, files),
        usage: readout::usage(&c, usage),
        clipboard: readout::clipboard(clip),
        log: readout::log(log_bytes),
        verbose: super::with(|a| a.prefs.verbose_log).unwrap_or(false),
    }
}

/// Empties the log: `launcher.log` is cut to nothing through a handle of its own, and `launcher.log.1` goes. The
/// log thread opened `launcher.log` to append, so its next line lands at the end of the emptied file.
pub(super) fn clear_log(dir: &Path) -> std::io::Result<()> {
    let log = dir.join(LOG);
    if log.exists() {
        std::fs::OpenOptions::new().write(true).open(&log)?.set_len(0)?;
    }
    match std::fs::remove_file(dir.join(LOG_KEPT)) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

fn clear(what: Clearing) -> (String, bool) {
    match what {
        Clearing::Usage => {
            if !confirm(text::USAGE_TITLE, text::USAGE, text::CLEAR_OK) {
                return (String::new(), false);
            }
            // 01's REQ-58, as its window menu's 清空历史 does.
            super::dispatch(super::Event::Command(super::Command::ClearHistory));
            log("settings: usage history cleared");
            (text::USAGE_DONE.to_string(), true)
        }
        Clearing::Clipboard => {
            let Some(engine) = super::with(|a| a.history.engine.clone()).flatten() else {
                return (text::CLIPBOARD_NONE.to_string(), false);
            };
            let (owner, dpi, font) = dialog_parts();
            #[cfg(feature = "desktop-tests")]
            {
                super::with(|a| a.dialog_open = Some("清空剪贴板历史".to_string()));
                super::write_test_state();
            }
            // 02's own dialog: pinned items stay unless 同时移除置顶项 is ticked.
            let answer = crate::dialogs::ask_clear(owner, super::clear_question(None), dpi, font);
            #[cfg(feature = "desktop-tests")]
            {
                super::with(|a| a.dialog_open = None);
                super::write_test_state();
            }
            let Some(pinned_too) = answer else { return (String::new(), false) };
            match engine.clear(Clear { kind: None, pinned_too }) {
                Ok(n) => {
                    log(&format!("settings: clipboard history cleared ({n} items, pinned too: {pinned_too})"));
                    (text::clipboard_done(n), true)
                }
                Err(r) => {
                    log(&format!("settings: clipboard history not cleared ({r:?})"));
                    (text::CLIPBOARD_FAILED.to_string(), false)
                }
            }
        }
        Clearing::Log => {
            if !confirm(text::LOG_TITLE, text::LOG, text::CLEAR_OK) {
                return (String::new(), false);
            }
            let Some(dir) = data_dir() else { return (text::LOG_FAILED.to_string(), false) };
            // What was waiting reaches the file first, so the clear takes it too.
            crate::util::flush_log(std::time::Duration::from_secs(1));
            match clear_log(&dir) {
                Ok(()) => {
                    log("settings: the log was cleared");
                    (text::LOG_DONE.to_string(), true)
                }
                Err(e) => {
                    log(&format!("settings: the log was not cleared ({e})"));
                    (text::LOG_FAILED.to_string(), false)
                }
            }
        }
    }
}

/// 详细日志: saved in `preferences.json`; `None` when saved.
fn set_verbose(on: bool) -> Option<String> {
    let seen = super::with(|a| a.store.accepted(Group::Preferences))?;
    super::drain_mailboxes();
    let p = super::with(|a| {
        let mut p = a.prefs.clone();
        p.verbose_log = on;
        p
    })?;
    if p.verbose_log == super::with(|a| a.prefs.verbose_log)? {
        return None;
    }
    match save(Group::Preferences, seen, &Value::Preferences(p.clone()), |_| true) {
        Saved::Done => {
            let p = super::with(|a| {
                a.prefs.verbose_log = on;
                a.prefs.clone()
            })?;
            VERBOSE.store(p.verbose_log, Ordering::Relaxed);
            log(&format!("log: 详细日志 {}", if on { "on" } else { "off" }));
            None
        }
        Saved::Stale => Some(text::FILE_CHANGED.to_string()),
        Saved::Refused => Some(text::NOT_SAVED.to_string()),
    }
}

/// Test builds: what a seam was handed, a line in `desk-handed.txt` in the data folder; nothing opens and the
/// clipboard is not written.
#[cfg(feature = "desktop-tests")]
fn hand(kind: &str, what: &str) -> bool {
    let Some(dir) = data_dir() else { return false };
    let line = format!("{kind}\t{}\n", what.replace('\\', "\\\\").replace('\n', "\\n"));
    std::fs::OpenOptions::new().create(true).append(true).open(dir.join("desk-handed.txt")).and_then(|mut f| f.write_all(line.as_bytes())).is_ok()
}

fn open(_folder: Folder) -> String {
    // The log is written in the data folder, so both buttons open it.
    let Some(dir) = data_dir() else { return text::OPEN_FAILED.to_string() };
    #[cfg(feature = "desktop-tests")]
    let opened = hand("open", &dir.display().to_string());
    #[cfg(not(feature = "desktop-tests"))]
    let opened = super::with(|a| a.system.clone()).is_some_and(|s| s.open_folder(&dir) == ActionOutcome::Done);
    if opened {
        String::new()
    } else {
        log("settings: the data folder could not be opened");
        text::OPEN_FAILED.to_string()
    }
}

/// The running Windows version: the product version of `kernel32.dll`, which ships with Windows. VerQueryValueW's
/// root block `\` gives the file's VS_FIXEDFILEINFO, whose dwProductVersionMS and dwProductVersionLS are "the binary
/// version number of the product with which this file was distributed" (Microsoft Learn, VS_FIXEDFILEINFO). Unlike
/// GetVersionEx, it does not depend on the program's manifest.
fn os_version() -> Os {
    use windows::core::w;
    use windows::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW, VS_FIXEDFILEINFO};
    let file = w!("kernel32.dll");
    // SAFETY: the buffer is sized by the system's own answer, and the fixed info read stays inside it.
    unsafe {
        let n = GetFileVersionInfoSizeW(file, None);
        if n == 0 {
            return Os::default();
        }
        let mut buf = vec![0u8; n as usize];
        if GetFileVersionInfoW(file, None, n, buf.as_mut_ptr().cast()).is_err() {
            return Os::default();
        }
        let mut info: *mut core::ffi::c_void = std::ptr::null_mut();
        let mut len = 0u32;
        if !VerQueryValueW(buf.as_ptr().cast(), w!("\\"), &mut info, &mut len).as_bool()
            || info.is_null()
            || (len as usize) < std::mem::size_of::<VS_FIXEDFILEINFO>()
        {
            return Os::default();
        }
        let f = &*(info as *const VS_FIXEDFILEINFO);
        Os::new(f.dwProductVersionMS >> 16, f.dwProductVersionMS & 0xFFFF, f.dwProductVersionLS >> 16, f.dwProductVersionLS & 0xFFFF, "")
    }
}

fn facts() -> Option<Facts> {
    let clip = clip_readouts().map(|(k, _, _)| k);
    let monitors = super::with(|a| {
        a.monitors
            .infos
            .iter()
            .map(|m| Monitor { width: m.bounds.right - m.bounds.left, height: m.bounds.bottom - m.bounds.top, dpi: m.dpi.0, primary: m.primary })
            .collect::<Vec<_>>()
    })?;
    Some(Facts {
        version: env!("CARGO_PKG_VERSION"),
        os: os_version(),
        monitors,
        counts: counts(clip)?,
        verbose_log: super::with(|a| a.prefs.verbose_log)?,
    })
}

fn copy_diagnostics() -> String {
    let Some(f) = facts() else { return text::COPY_FAILED.to_string() };
    let body = diagnostics::text(&f);
    #[cfg(feature = "desktop-tests")]
    let copied = hand("copy", &body);
    #[cfg(not(feature = "desktop-tests"))]
    let copied = {
        // 03's copy path (REQ-331): through 02's engine when it runs, so the copy is collected with the source
        // FinalTools; a direct write only when it failed to start.
        let parts = super::with(|a| (a.system.clone(), a.engine_slot.clone()));
        parts.is_some_and(|(system, engine)| {
            let run = crate::copy::ThisRun {
                base: &*system,
                engine: &engine,
                deadline: std::time::Instant::now() + crate::copy::RUN_WITHIN,
                started: crate::copy::SHOWINGS.load(Ordering::SeqCst),
                seen: &|_| {},
            };
            run.copy_text(&body) == ActionOutcome::Done
        })
    };
    log(&format!("settings: diagnostics {}", if copied { "copied" } else { "not copied" }));
    if copied {
        text::COPIED.to_string()
    } else {
        text::COPY_FAILED.to_string()
    }
}

fn about() -> AboutNow {
    AboutNow { version: env!("CARGO_PKG_VERSION"), licence: text::LICENCE, notices: NOTICES }
}

/// Test builds only: when `test-clip-seed.txt` in the data folder holds `n` or `n,days`, n text items (`seed-1` to
/// `seed-n`, a second apart, the last a minute and `days` days ago) are put in the clipboard history's store before
/// the engine opens it, as if copied from another program. No clipboard is written; the file is removed.
#[cfg(feature = "desktop-tests")]
pub(super) fn seed_history(data_dir: &Path, settings: ClipSettings) {
    use ft_clip_core::capture::{Clipboard, Shape};
    use ft_clip_core::content::{Content, TextBody, TextShape};
    use ft_clip_core::model::{Kind, SourceId, Time};

    struct Seed(TextBody);
    impl Clipboard for Seed {
        fn has(&self, _: &str) -> bool {
            false
        }
        fn data(&self, _: &str) -> Option<Vec<u8>> {
            None
        }
        fn shape(&self) -> Shape {
            Shape { file_paths: 0, bitmap: None, text: Some(TextShape::of(self.0.units())) }
        }
        fn read(&self, kind: Kind) -> Option<Content> {
            (kind == Kind::Text).then(|| Content::Text(self.0.clone()))
        }
        fn source(&self) -> SourceId {
            SourceId(1)
        }
    }

    let file = data_dir.join("test-clip-seed.txt");
    let Ok(text) = std::fs::read_to_string(&file) else { return };
    let _ = std::fs::remove_file(&file);
    // `n`, or `n,days`: the items that many days older.
    let mut parts = text.trim().split(',').map(|p| p.trim().parse::<i64>().ok());
    let (Some(Some(n)), days) = (parts.next(), parts.next().flatten().unwrap_or(0)) else { return };
    let mut opened = ft_clip_win::store::FileStore::open(&ft_clip_win::store::clipboard_dir(data_dir), settings);
    let _ = opened.store.put_source(SourceId(1), "seed.exe");
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64);
    for i in 1..=n {
        let text = TextBody::new(format!("seed-{i}").encode_utf16().collect());
        let at = Time(now - days * 24 * Time::HOUR - 60_000 - (n - i) * 1_000);
        let _ = opened.history.collect(&Seed(text), at, &mut opened.store);
    }
    log(&format!("test: {n} clipboard items seeded, {days} days old"));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("ft-pr9-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn clearing_the_log_empties_it_and_removes_the_kept_file() {
        let d = temp("log");
        std::fs::write(d.join(LOG), "a line\n").unwrap();
        std::fs::write(d.join(LOG_KEPT), "older\n").unwrap();
        // A writer that appends, as the log thread does, keeps its handle across the clear.
        let mut w = std::fs::OpenOptions::new().append(true).open(d.join(LOG)).unwrap();
        clear_log(&d).unwrap();
        assert_eq!(size_of(&d.join(LOG)), 0);
        assert!(!d.join(LOG_KEPT).exists());
        w.write_all(b"next\n").unwrap();
        drop(w);
        assert_eq!(std::fs::read_to_string(d.join(LOG)).unwrap(), "next\n", "the next line lands at the start");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn clearing_a_missing_log_is_fine() {
        let d = temp("none");
        clear_log(&d).unwrap();
        assert!(!d.join(LOG).exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn with_no_reset_the_engine_runs_the_stored_settings_unchanged() {
        let c = ClipSettings { max_items: 3, retention_days: 1, record: false, ..ClipSettings::default() };
        for report in [vec![], vec![(Holder::UserData, Report::Defaults("userdata.json.bad".into()))]] {
            hold_from(&report);
            assert!(!held());
            assert_eq!(engine_view(c), c);
            assert_eq!(engine_view(ClipSettings::default()), ClipSettings::default());
        }
    }

    #[test]
    fn the_hold_follows_a_reset_of_the_clipboard_group_only() {
        hold_from(&[(Holder::Group(Group::Actions), Report::Defaults("actions.json.bad".into()))]);
        assert!(!held());
        hold_from(&[(Holder::Group(Group::Clipboard), Report::Recovered("clipboard.json.bad".into()))]);
        assert!(!held());
        hold_from(&[(Holder::Group(Group::Clipboard), Report::Defaults("clipboard.json.bad".into()))]);
        assert!(held());
        let d = ClipSettings::default();
        assert_eq!(engine_view(d), clipfields::held(&d));
        assert!(ends_hold(ClipEdit::Tidy) && ends_hold(ClipEdit::Number(ClipField::MaxItems, 3)));
        assert!(!ends_hold(ClipEdit::Record(false)) && !ends_hold(ClipEdit::Number(ClipField::TextLimit, 3)));
        end_hold();
        assert_eq!(engine_view(d), d);
    }

    #[test]
    fn the_notices_list_packages_and_hold_their_texts() {
        assert!(NOTICES.starts_with("第三方组件许可声明"), "{}", &NOTICES[..NOTICES.len().min(200)]);
        assert!(NOTICES.contains("windows "), "the windows crate is listed");
    }
}
