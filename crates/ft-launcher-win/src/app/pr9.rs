//! The hub of PR 9's pages (04-preferences' plan PR-10 and PR-11): 剪贴板历史 (REQ-428, REQ-429), 动作 (REQ-430),
//! 数据 (REQ-431, REQ-432, REQ-437) and 关于 (REQ-436). Each edit is applied against the values the page showed,
//! under the store's generation, as the 常规 page's ([`super::general_apply`]); anything that removes data is
//! confirmed first in a dialog that defaults to 取消 (SAFE-404).
//!
//! It also holds two pieces of state: whether 详细日志 is on, which [`super::trace`] reads, and the record of the
//! limits the clipboard engine runs with ([`cliphold`]), kept in `clipboard-hold.json`. The engine starts on the higher
//! of the stored and the recorded limits; stored limits that would remove recorded items and reach the app by any path but the person's
//! confirmed step (a reset, an outside edit, an edit made while it was not running) are held until the removal is
//! confirmed (按当前设置整理历史, or an edit of a limit) or the stored limits remove nothing.

use std::cell::{Cell, RefCell};
use std::sync::Arc;
#[cfg(any(test, feature = "desktop-tests"))]
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use ft_actions_core::action::Outcome as ActionOutcome;
use ft_actions_core::settings::ActionSettings;
#[cfg(not(feature = "desktop-tests"))]
use ft_actions_win::System as _;
use ft_clip_core::history::Clear;
use ft_clip_core::settings::ClipSettings;
use ft_prefs_core::actionfields::{self, ActionsEdit};
use ft_clip_win::engine::Engine;
use ft_prefs_core::clipfields::ClipEdit;
use ft_prefs_core::cliphold::{self, Arrival, Host, Limits, NotDone, Outcome, Record};
use ft_prefs_core::diagnostics::{self, readout, ClipCounts, Counts, Facts, Monitor, Os, ShotCounts};
use ft_prefs_core::groups::{Group, Holder, Value};
use ft_prefs_core::notice::Report;
use ft_prefs_core::prefs::Prefs;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Gdi::HFONT;

use crate::centre::more::{self, AboutNow, ClipNow, Clearing, DataNow, Done, Folder, MoreHooks, Went};
use crate::storage::SaveRefusal;
use crate::util::log;

/// 详细日志 (REQ-437): whether [`super::trace`] writes.
static VERBOSE: AtomicBool = AtomicBool::new(false);
/// Test builds: the trace writes whatever 详细日志 says, unless a test asks it to follow the switch ([`start_log`]).
static TRACE_ALWAYS: AtomicBool = AtomicBool::new(false);

thread_local! {
    /// The record of the limits the engine runs with, as this run last set it ([`cliphold::Record`]).
    static RECORD: Cell<Record> = const { Cell::new(Record::UNKNOWN) };
    /// Inside a change of the 剪贴板历史 page or PR 10's apply: arrivals are reconciled once, at its end.
    static IN_CHANGE: Cell<bool> = const { Cell::new(false) };
    /// What [`hold_from`] read at start, for [`engine_view`]: the data folder, the record (`None`: not known) and
    /// whether the clipboard settings were reset.
    static READ: RefCell<Option<(PathBuf, Option<Record>, bool)>> = const { RefCell::new(None) };
    /// The start [`engine_view`] worked out: for which stored settings, and what the engine starts on.
    static START: Cell<Option<(ClipSettings, ClipSettings)>> = const { Cell::new(None) };
}

/// The log's file names, in the data folder ([`ft_win_common::util::open_log`]'s).
const LOG: &str = "launcher.log";
const LOG_KEPT: &str = "launcher.log.1";
/// 15's folder in the data folder: the records and the recognized text.
const SHOTS: &str = "shots";

pub(super) mod text {
    use ft_common::lang::Text;
    use ft_common::{lang, trf};

    pub use crate::centre::more::text::{FILE_CHANGED, NOT_SAVED};
    pub const NOT_READY: Text = Text::new("剪贴板历史还在启动，请稍后再试。", "The clipboard history is still starting. Try again later.");
    pub const REMOVE_TITLE: Text = Text::new("移除剪贴板历史", "Remove Clipboard History");
    pub const REMOVE_OK: Text = Text::new("移除", "Remove");
    pub fn remove(n: usize) -> String {
        trf!(zh: ("按新的设置，将移除 {n} 条剪贴板历史，移除后无法恢复。"), en: ("With the new settings, {} will be removed from the clipboard history. You can’t undo this action.", lang::count(n, "item", "items")))
    }
    pub const UNKNOWN: Text = Text::new("剪贴板历史没有在运行，无法得知会移除多少条，这项更改没有进行。", "The clipboard history isn’t running, so FinalTools can’t tell how many items would be removed. No changes were made.");
    pub const ENGINE_REFUSED: Text = Text::new("剪贴板历史没有接受这项更改，设置保持原样。", "The clipboard history couldn’t accept this change. Your settings weren’t changed.");
    pub const BUSY: Text = Text::new("剪贴板历史一直在变化，这项更改没有进行，请稍后再试。", "The clipboard history is changing too often to apply this now. No changes were made. Try again later.");
    pub const NOT_RECORDED: Text = Text::new("没能写入 clipboard-hold.json，这项更改没有进行，请稍后再试。", "The file clipboard-hold.json couldn’t be written, so no changes were made. Try again later.");
    pub const WAITING: Text = Text::new("新的设置已保存，但会移除历史的部分暂未生效：确认“按当前设置整理历史”后才会移除。", "Your new settings were saved, but no history has been removed yet. To remove it, choose “Clean Up History to Match Settings” and confirm.");
    pub fn held(n: usize) -> String {
        trf!(zh: ("FinalTools：剪贴板历史的新设置会移除 {n} 条已有历史，暂未生效。到 设置 › 剪贴板历史 确认整理后才会移除。"), en: ("FinalTools: With the new clipboard history settings, {} would be removed, so they aren’t in effect yet. To apply them, confirm the cleanup in Settings › Clipboard History.", lang::count(n, "existing item", "existing items")))
    }
    pub const DEFAULTS_TITLE: Text = Text::new("恢复默认搜索引擎", "Restore Default Search Engines");
    pub const DEFAULTS: Text = Text::new("搜索引擎列表将恢复为默认的几项，你添加或修改过的搜索引擎都会删除。", "The list will be restored to the default search engines. Any search engines you added or changed will be deleted.");
    pub const DEFAULTS_OK: Text = Text::new("恢复默认", "Restore Defaults");
    pub const USAGE_TITLE: Text = Text::new("清空使用历史", "Clear Usage History");
    pub const USAGE: Text = Text::new("将清空最近区和学习记录。自添条目、别名、固定的条目和各项设置都会保留。", "This clears Recent and everything FinalTools has learned from how you use it. Items you added, aliases, pinned items, and settings are kept.");
    pub const LOG_TITLE: Text = Text::new("清空日志", "Clear Logs");
    pub const LOG: Text = Text::new("将清空日志文件 launcher.log，并删除较早的 launcher.log.1、全部崩溃记录和异常记录。设置和数据都不受影响。", "This clears the log file launcher.log and deletes the older launcher.log.1 and all crash records and problem reports. Your settings and data aren’t affected.");
    pub const CLEAR_OK: Text = Text::new("清空", "Clear");
    pub const USAGE_DONE: Text = Text::new("已清空使用历史。", "Usage history cleared.");
    pub fn clipboard_done(n: usize) -> String {
        trf!(zh: ("已移除 {n} 条剪贴板历史。"), en: ("Removed {} from the clipboard history.", lang::count(n, "item", "items")))
    }
    pub const CLIPBOARD_NONE: Text = Text::new("剪贴板历史不可用，没有清空。", "The clipboard history isn’t available. Nothing was cleared.");
    pub const CLIPBOARD_FAILED: Text = Text::new("剪贴板历史没能清空，请重试。", "The clipboard history couldn’t be cleared. Try again.");
    pub const LOG_DONE: Text = Text::new("已清空日志。", "Logs cleared.");
    pub const LOG_FAILED: Text = Text::new("日志没能全部清空，请稍后重试。", "Some logs couldn’t be cleared. Try again later.");
    pub const OPEN_FAILED: Text = Text::new("无法打开文件夹。", "The folder couldn’t be opened.");
    pub const COPIED: Text = Text::new("已复制诊断信息。", "Diagnostics copied.");
    pub const COPY_FAILED: Text = Text::new("诊断信息没能复制，请重试。", "The diagnostics couldn’t be copied. Try again.");
    pub const PAGE_OPENED: Text = Text::new("已在浏览器里打开。", "Opened in your browser.");
    pub const PAGE_FAILED: Text = Text::new("无法打开浏览器。", "The browser couldn’t be opened.");
    pub const LICENCE: &str = env!("CARGO_PKG_LICENSE");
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

fn record_file(data_dir: &Path) -> PathBuf {
    data_dir.join(cliphold::FILE)
}

/// The record `clipboard-hold.json` holds; `None` when it is missing, cannot be read or is not a valid record.
fn read_record(data_dir: &Path) -> Option<Record> {
    cliphold::decode(std::fs::read_to_string(record_file(data_dir)).ok().as_deref())
}

/// At start, before the engine: reads the record of the limits it ran with (not known: no file, unreadable, damaged,
/// another format, out of range). [`engine_view`] works out the start from it.
pub(super) fn hold_from(data_dir: &Path, report: &[(Holder, Report)]) {
    let read = read_record(data_dir);
    RECORD.with(|c| c.set(read.unwrap_or(Record::UNKNOWN)));
    START.with(|c| c.set(None));
    let reset = report.iter().any(|(h, r)| *h == Holder::Group(Group::Clipboard) && matches!(r, Report::Defaults(_)));
    READ.with(|c| *c.borrow_mut() = Some((data_dir.to_path_buf(), read, reset)));
}

/// Whether a clipboard history may be there at this start (S2): only a folder verified absent (`try_exists` answering
/// `Ok(false)`) is a first run; an error counts as a history. Test builds: a seed about to be written is a history.
fn history_there(data_dir: &Path) -> bool {
    let folder = !matches!(ft_clip_win::store::clipboard_dir(data_dir).try_exists(), Ok(false));
    folder || (cfg!(feature = "desktop-tests") && data_dir.join("test-clip-seed.txt").exists())
}

/// The limits the engine runs with: the engine's, or the record's while it is not attached.
fn applied() -> Limits {
    super::with(|a| a.history.engine.clone()).flatten().map_or_else(|| RECORD.with(|c| c.get()).applied, |e| Limits::of(&e.settings()))
}

/// Whether the stored clipboard settings are held: lower than the applied limits in some bound.
pub(super) fn held() -> bool {
    super::with(|a| a.clip).is_some_and(|c| cliphold::held(&c, applied()))
}

/// The settings the engine starts on for stored settings `c` (R1, S2): on a first run (no history folder) `c`, whatever
/// record survives; otherwise each limit at the higher of `c`'s and the record's, an unknown record the range maxima. Worked out once
/// per start: the record is written first whenever it differs from the one read (a failed write is tried again at
/// each reconcile, which reads the file again).
pub(super) fn engine_view(c: ClipSettings) -> ClipSettings {
    if let Some((_, s)) = START.with(|x| x.get()).filter(|(asked, _)| *asked == c) {
        return s;
    }
    let Some((dir, read, reset)) = READ.with(|x| x.borrow().clone()) else {
        return cliphold::start(c, None, true).0;
    };
    let history = history_there(&dir);
    let (s, r) = cliphold::start(c, read, history);
    RECORD.with(|x| x.set(r));
    START.with(|x| x.set(Some((c, s))));
    let l = r.applied;
    log(&format!(
        "clipboard history: starts on {} items, {} days, {} bytes of images ({}){}",
        l.max_items,
        l.retention_days,
        l.image_total,
        match (read, history) {
            (_, false) => "no history yet: the stored limits",
            (Some(_), true) => "the higher of the stored and the recorded limits",
            (None, true) => "no record: the range maxima",
        },
        if reset { "; the settings were reset" } else { "" }
    ));
    if read != Some(r) {
        let _ = write_record(&dir, r);
    }
    s
}

/// Writes the record; when that fails, removes the file (S1): an absent record reads as unknown, which starts on the
/// range maxima over a history and asks before anything goes, so a failed write never leaves an older, lower record to
/// be believed at the next start. Either way a failure is tried again at the next check.
fn write_record(data_dir: &Path, r: Record) -> bool {
    let file = record_file(data_dir);
    let Err(e) = ft_win_common::files::write_replace(&file, &cliphold::encode(r)) else { return true };
    match std::fs::remove_file(&file) {
        Ok(()) => log(&format!("clipboard history: {} not written ({e}); removed, tried again at the next check", cliphold::FILE)),
        Err(g) if g.kind() == std::io::ErrorKind::NotFound => log(&format!("clipboard history: {} not written ({e}); tried again at the next check", cliphold::FILE)),
        Err(g) => log(&format!("clipboard history: {} neither written ({e}) nor removed ({g}); tried again at the next check", cliphold::FILE)),
    }
    false
}

/// The app as [`cliphold`]'s host, on `engine` (the attached one, or one being attached).
struct App {
    engine: Option<Arc<Engine>>,
}

impl App {
    fn now() -> App {
        App { engine: super::with(|a| a.history.engine.clone()).flatten() }
    }
}

impl Host for App {
    fn latest(&mut self) -> Option<(ClipSettings, u64)> {
        // The generation first, then what was accepted up to it: a save under it cannot overwrite a later one.
        let seen = super::with(|a| a.store.accepted(Group::Clipboard))?;
        super::drain_mailboxes();
        Some((super::with(|a| a.clip)?, seen))
    }

    fn running(&mut self) -> Option<ClipSettings> {
        self.engine.as_ref().map(|e| e.settings())
    }

    fn count(&mut self, s: ClipSettings) -> Option<usize> {
        let n = self.engine.as_ref()?.would_remove(s)?;
        log(&format!("settings: the clipboard settings change would remove {n} items"));
        Some(n)
    }

    fn ask(&mut self, n: usize) -> bool {
        confirm(text::REMOVE_TITLE.s(), &text::remove(n), text::REMOVE_OK.s())
    }

    fn apply_if(&mut self, s: ClipSettings, agreed: usize) -> Option<Result<(), usize>> {
        match self.engine.as_ref()?.set_settings_if(s, agreed) {
            Ok(r) => Some(r),
            Err(r) => {
                log(&format!("clipboard settings not applied: {r:?}"));
                None
            }
        }
    }

    fn save(&mut self, s: ClipSettings, generation: u64) -> cliphold::Saved {
        let Some(r) = super::with(|a| a.store.save_unless_accepted_since(Value::Clipboard(s), generation)) else { return cliphold::Saved::Refused };
        match r {
            Ok(()) => {
                // The app takes it at once, as a hand edit's (the link brings the same value again later); the engine
                // gets it from the change's reconcile, not from this arrival (IN_CHANGE).
                super::history_settings_saved(s);
                cliphold::Saved::Done
            }
            Err(SaveRefusal::Stale { .. }) => {
                log("settings: clipboard.json changed under an edit; nothing written");
                super::drain_mailboxes();
                cliphold::Saved::Stale
            }
            Err(SaveRefusal::Refused(e)) => {
                log(&format!("settings: clipboard.json not saved ({e:?})"));
                cliphold::Saved::Refused
            }
        }
    }

    fn record(&self) -> Record {
        RECORD.with(|c| c.get())
    }

    fn written(&self) -> bool {
        data_dir().is_some_and(|d| read_record(&d) == Some(RECORD.with(|c| c.get())))
    }

    fn store_record(&mut self, r: Record) -> bool {
        let before = RECORD.with(|c| c.replace(r));
        if before.told != r.told {
            match r.told {
                Some(l) => log(&format!("clipboard history: held, {} items, {} days, {} bytes of images stored", l.max_items, l.retention_days, l.image_total)),
                None => log("clipboard history: nothing held"),
            }
        }
        data_dir().is_some_and(|d| write_record(&d, r))
    }

    fn tell(&mut self, n: usize) {
        super::show_reminder(&text::held(n));
    }
}

/// T3 on `host` for the stored settings as they are, unless a change is under way (it reconciles at its end).
fn reconcile_on(host: &mut App) -> Option<Arrival> {
    if IN_CHANGE.with(|c| c.get()) {
        return None;
    }
    let c = super::with(|a| a.clip)?;
    let r = cliphold::reconcile(host, c, false);
    match r {
        Arrival::Refused => log("clipboard history: the engine refused the stored settings; it keeps what it runs on"),
        Arrival::NotRecorded => log("clipboard history: a raise waits until the record can be written"),
        _ => {}
    }
    Some(r)
}

fn reconcile() {
    let _ = reconcile_on(&mut App::now());
}

/// Stored clipboard settings reached the app (an outside edit, a save of the history hotkey): reconciled (T3). The
/// pages show the outcome.
pub(super) fn arrive(_c: ClipSettings) {
    reconcile();
    more::refresh();
}

/// The started engine is being attached: reconciled at once, also when the stored settings give what it started on,
/// so a record that differs is written and a hold shows (T3).
pub(super) fn attached(engine: &Arc<Engine>, _started: ClipSettings) {
    let _ = reconcile_on(&mut App { engine: Some(engine.clone()) });
    // 数据 and 剪贴板历史 read the engine once it is the history's, after this message (G2-10).
    crate::centre::post_more_refresh();
}

/// One change through [`cliphold::change`], with arrivals in between reconciled once at its end.
fn change(edit: impl Fn(&ClipSettings) -> ClipSettings, base: ClipSettings, tidy: bool, host: &mut impl Host) -> Outcome {
    IN_CHANGE.with(|c| c.set(true));
    let out = cliphold::change(host, base, edit, tidy, None);
    IN_CHANGE.with(|c| c.set(false));
    out
}

/// What 04's PR 10 calls to apply clipboard settings the person agreed to elsewhere (an import, a restore of the
/// defaults): `count` is the number of items its own confirm named. It goes through the engine's one step like a page
/// edit: stored first, then applied through the engine's one step with `count`, then recorded in
/// `clipboard-hold.json`. A count that moved is not applied and the earlier stored settings are put back:
/// [`Agreed::Recount`] gives the new one to ask again with. On [`Agreed::Applied`] the settings are stored, in force
/// and recorded, and nothing is held.
pub(crate) fn apply_agreed(new: ClipSettings, count: usize) -> Agreed {
    struct NoAsk {
        app: App,
        moved: Option<usize>,
    }
    impl Host for NoAsk {
        fn latest(&mut self) -> Option<(ClipSettings, u64)> {
            self.app.latest()
        }
        fn running(&mut self) -> Option<ClipSettings> {
            self.app.running()
        }
        fn count(&mut self, s: ClipSettings) -> Option<usize> {
            self.app.count(s)
        }
        fn ask(&mut self, n: usize) -> bool {
            self.moved = Some(n);
            false
        }
        fn apply_if(&mut self, s: ClipSettings, agreed: usize) -> Option<Result<(), usize>> {
            self.app.apply_if(s, agreed)
        }
        fn save(&mut self, s: ClipSettings, generation: u64) -> cliphold::Saved {
            self.app.save(s, generation)
        }
        fn record(&self) -> Record {
            self.app.record()
        }
        fn written(&self) -> bool {
            self.app.written()
        }
        fn store_record(&mut self, r: Record) -> bool {
            self.app.store_record(r)
        }
        fn tell(&mut self, n: usize) {
            self.app.tell(n)
        }
    }
    let Some(base) = super::with(|a| a.clip) else { return Agreed::NotDone(text::NOT_SAVED.s()) };
    let mut host = NoAsk { app: App::now(), moved: None };
    IN_CHANGE.with(|c| c.set(true));
    let out = cliphold::change(&mut host, base, |_| new, false, Some(count));
    IN_CHANGE.with(|c| c.set(false));
    more::refresh();
    match out {
        Outcome::Applied(_) | Outcome::Same => Agreed::Applied,
        Outcome::Cancelled => host.moved.map_or(Agreed::NotDone(text::BUSY.s()), Agreed::Recount),
        Outcome::Stale => Agreed::NotDone(text::FILE_CHANGED.s()),
        Outcome::NotDone(why) => Agreed::NotDone(not_done_text(why)),
        Outcome::Waiting => Agreed::NotDone(text::WAITING.s()),
    }
}

/// How many items `new` would remove now, for PR 10's confirm; `None` when that cannot be had.
pub(crate) fn removal_count(new: ClipSettings) -> Option<usize> {
    App::now().count(new)
}

/// What came of [`apply_agreed`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Agreed {
    Applied,
    /// The count moved since the person agreed: ask again with this one.
    Recount(usize),
    NotDone(&'static str),
}

fn not_done_text(why: NotDone) -> &'static str {
    match why {
        NotDone::Unknown if super::with(|a| a.engine_start.is_some()).unwrap_or(false) => text::NOT_READY.s(),
        NotDone::Unknown => text::UNKNOWN.s(),
        NotDone::Refused => text::ENGINE_REFUSED.s(),
        NotDone::NotSaved => text::NOT_SAVED.s(),
        NotDone::Busy => text::BUSY.s(),
        NotDone::NotRecorded => text::NOT_RECORDED.s(),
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
        backup,
        export_notes: || super::notes::export_all(dialog_parts().0).map(str::to_string),
        update_current: super::update::current,
        update_act: super::update::act,
        crashes: super::crashes::current,
        crash_act: super::crashes::act,
        crash_notice: |on| set_switch(on, |p| &mut p.crash_notice),
        feedback,
    });
}

/// 04's PR 10: a backup button of the 数据 page, its confirms owned by the settings window like the page's own.
fn backup(b: more::Backup) -> more::BackupLine {
    let (owner, _, _) = dialog_parts();
    let ask = match b {
        more::Backup::Export => super::BackupAsk::Export,
        more::Backup::Import => super::BackupAsk::Import,
        more::Backup::Restore => super::BackupAsk::Restore,
    };
    super::backup_ui(ask, owner, confirm)
}

/// The owner, DPI and font of a confirm: over the settings window.
fn dialog_parts() -> (HWND, u32, HFONT) {
    let owner = crate::centre::open_window().unwrap_or_else(|| super::handles().hwnd);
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
    // T3 as the page opens or refreshes: a hold whose count fell to zero ends, a record not written is written.
    reconcile();
    let stored = super::with(|a| a.clip)?;
    Some(ClipNow { stored, held: held() })
}

fn clip_apply(edit: ClipEdit, base: ClipSettings) -> Done<ClipNow> {
    let out = change(|s| edit.apply(s), base, edit == ClipEdit::Tidy, &mut App::now());
    let now = clip_current().unwrap_or(ClipNow { stored: base, held: held() });
    match out {
        Outcome::Applied(_) => Done::Applied(now),
        Outcome::Same => Done::Same(now),
        Outcome::Cancelled => Done::Cancelled(now),
        Outcome::Stale => {
            log("settings: a 剪贴板历史 edit was made on values that had changed; nothing written");
            Done::Stale(now)
        }
        Outcome::NotDone(why) => Done::Refused { reason: not_done_text(why).to_string(), now },
        Outcome::Waiting => Done::Refused { reason: text::WAITING.to_string(), now },
    }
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
        // S3: the row the edit was built from is not at its index any more.
        Err(actionfields::Refusal::Stale) => {
            log("settings: a 动作 edit named a row that had changed; nothing written");
            return Done::Stale(current);
        }
        Err(r) => return Done::Refused { reason: r.text(), now: current },
    };
    if next == current {
        return Done::Same(current);
    }
    if *edit == ActionsEdit::DefaultEngines && !confirm(text::DEFAULTS_TITLE.s(), text::DEFAULTS.s(), text::DEFAULTS_OK.s()) {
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

/// What the files in this folder and under it take; nothing when there is no such folder.
fn folder_bytes(dir: &Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(dir) else { return 0 };
    entries
        .flatten()
        .map(|e| match e.metadata() {
            Ok(m) if m.is_dir() => folder_bytes(&e.path()),
            Ok(m) if m.is_file() => m.len(),
            _ => 0,
        })
        .sum()
}

/// `None` while they are not searched.
fn shot_counts() -> Option<ShotCounts> {
    let now = crate::centre::shots_now().filter(|n| n.choice.on)?;
    Some(ShotCounts { shots: now.counts.shots, films: now.counts.films, pictures: now.counts.pictures, read: now.read })
}

fn clip_readouts() -> Option<(ClipCounts, u64, u64)> {
    let engine = super::with(|a| a.history.engine.clone()).flatten()?;
    let r = engine.readouts()?;
    Some((ClipCounts { total: r.total, text: r.text, image: r.image, files: r.files, pinned: r.pinned }, r.image_bytes, r.disk_bytes))
}

fn counts(clip: Option<ClipCounts>) -> Option<Counts> {
    let notes = super::notes::facts().map(|n| n.counts);
    let shots = shot_counts();
    super::with(|a| Counts::of(a.session.user(), &a.prefs, a.session.action_settings(), clip, notes, shots))
}

/// What the index of the file search holds; none in a program that has none.
fn files_reading() -> Option<String> {
    use crate::files::Health;
    use ft_files_core::wire::State;
    Some(match super::files::current()?.health {
        Health::Running(s) if s.state != State::NoFolder => readout::files(s.names, s.disk),
        Health::Starting => ft_common::tr!("正在启动", "Starting").to_string(),
        Health::Running(_) | Health::Stopped(_) => ft_common::tr!("已停止", "Stopped").to_string(),
        Health::Off => ft_common::tr!("没有开启", "Off").to_string(),
    })
}

fn data_current() -> DataNow {
    // T3 as the page opens or refreshes.
    reconcile();
    let Some(dir) = data_dir() else { return DataNow::default() };
    let clip = clip_readouts();
    let c = counts(clip.map(|(k, _, _)| k)).unwrap_or_default();
    let usage = super::with(|a| diagnostics::usage_bytes(a.session.user())).unwrap_or(0);
    let files: u64 = Group::ALL.iter().map(|g| size_of(&dir.join(g.file()))).sum::<u64>()
        + size_of(&dir.join(ft_launcher_core::persist::USER_DATA_FILE)).saturating_sub(usage);
    let logs: Vec<PathBuf> = [LOG, LOG_KEPT].iter().map(|n| dir.join(n)).filter(|p| p.is_file()).collect();
    let (crashes, crash_bytes) = super::crashes::count();
    let (troubles, trouble_bytes) = super::health::count();
    let log_bytes: u64 = logs.iter().map(|p| size_of(p)).sum::<u64>() + crash_bytes + trouble_bytes;
    let notes = super::notes::facts();
    super::notes::count_size();
    DataNow {
        dir: dir.display().to_string(),
        settings: readout::settings(&c, files),
        usage: readout::usage(&c, usage),
        clipboard: readout::clipboard(clip),
        files: files_reading(),
        notes: readout::notes(c.notes, notes.and_then(|n| n.size)),
        exporting_notes: notes.map(|n| n.exporting),
        shots: crate::centre::shots_now().map(|_| readout::shots(c.shots, folder_bytes(&dir.join(SHOTS)))),
        log: readout::log(logs.len(), log_bytes, crashes, troubles),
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

fn clear(what: Clearing) -> Went {
    let cancelled = Ok(String::new());
    match what {
        Clearing::Usage => {
            if !confirm(text::USAGE_TITLE.s(), text::USAGE.s(), text::CLEAR_OK.s()) {
                return cancelled;
            }
            // 01's REQ-58, as its window menu's 清空历史 does.
            super::dispatch(super::Event::Command(super::Command::ClearHistory));
            log("settings: usage history cleared");
            Ok(text::USAGE_DONE.to_string())
        }
        Clearing::Clipboard => {
            let Some(engine) = super::with(|a| a.history.engine.clone()).flatten() else {
                return Err(text::CLIPBOARD_NONE.to_string());
            };
            let (owner, dpi, font) = dialog_parts();
            #[cfg(feature = "desktop-tests")]
            {
                super::with(|a| a.dialog_open = Some(ft_common::tr!("清空剪贴板历史", "Clear Clipboard History").to_string()));
                super::write_test_state();
            }
            // 02's own dialog: pinned items stay unless 同时移除置顶项 is ticked.
            let answer = crate::dialogs::ask_clear(owner, super::clear_question(None), dpi, font);
            #[cfg(feature = "desktop-tests")]
            {
                super::with(|a| a.dialog_open = None);
                super::write_test_state();
            }
            let Some(pinned_too) = answer else { return cancelled };
            match engine.clear(Clear { kind: None, pinned_too }) {
                Ok(n) => {
                    log(&format!("settings: clipboard history cleared ({n} items, pinned too: {pinned_too})"));
                    // T3 after a clear: a hold with nothing left to remove ends.
                    reconcile();
                    Ok(text::clipboard_done(n))
                }
                Err(r) => {
                    log(&format!("settings: clipboard history not cleared ({r:?})"));
                    Err(text::CLIPBOARD_FAILED.to_string())
                }
            }
        }
        Clearing::Log => {
            if !confirm(text::LOG_TITLE.s(), text::LOG.s(), text::CLEAR_OK.s()) {
                return cancelled;
            }
            let Some(dir) = data_dir() else { return Err(text::LOG_FAILED.to_string()) };
            // What happens from here on is not of what was to be cleared.
            let then = ft_common::health::Moment::border();
            // What was waiting reaches the file first, so the clear takes it too.
            crate::util::flush_log(std::time::Duration::from_secs(1));
            let crashes = super::crashes::clear() & super::health::clear(then);
            match clear_log(&dir) {
                Ok(()) if !crashes => Err(text::LOG_FAILED.to_string()),
                Ok(()) => {
                    log("settings: the log was cleared");
                    Ok(text::LOG_DONE.to_string())
                }
                Err(e) => {
                    log(&format!("settings: the log was not cleared ({e})"));
                    Err(text::LOG_FAILED.to_string())
                }
            }
        }
    }
}

/// 详细日志 (REQ-437).
fn set_verbose(on: bool) -> Option<String> {
    let failed = set_switch(on, |p| &mut p.verbose_log);
    if failed.is_none() {
        VERBOSE.store(on, Ordering::Relaxed);
        log(&format!("log: 详细日志 {}", if on { "on" } else { "off" }));
    }
    failed
}

/// A switch saved in `preferences.json`; `None` when saved. Built on the preferences as accepted under the
/// generation it is saved with; a stale save is built again on the newer ones once, as the 常规 page's (H4).
fn set_switch(on: bool, switch: fn(&mut Prefs) -> &mut bool) -> Option<String> {
    let mut seen = super::with(|a| a.store.accepted(Group::Preferences))?;
    super::drain_mailboxes();
    for attempt in 0..2 {
        let saved = super::with(|a| {
            let mut p = a.prefs.clone();
            if std::mem::replace(switch(&mut p), on) == on {
                return Ok(p);
            }
            a.store.save_unless_accepted_since(Value::Preferences(p.clone()), seen).map(|()| p)
        })?;
        match saved {
            Ok(p) => {
                super::with(|a| a.prefs = p);
                return None;
            }
            Err(SaveRefusal::Stale { now }) if attempt == 0 => {
                log("settings: preferences.json changed under a switch; merged again");
                seen = now;
                super::drain_mailboxes();
            }
            Err(SaveRefusal::Stale { .. }) => {
                super::drain_mailboxes();
                return Some(text::FILE_CHANGED.to_string());
            }
            Err(SaveRefusal::Refused(e)) => {
                log(&format!("settings: preferences not saved ({e:?})"));
                return Some(text::NOT_SAVED.to_string());
            }
        }
    }
    Some(text::FILE_CHANGED.to_string())
}

/// Test builds: what a seam was handed, a line in `desk-handed.txt` in the data folder; nothing opens and the
/// clipboard is not written.
#[cfg(feature = "desktop-tests")]
pub(super) fn hand(kind: &str, what: &str) -> bool {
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

/// The version of Windows as it says it of itself; zeros for what cannot be read. Its files may all be of an earlier build,
/// where an update only switched on what was there.
pub(super) fn windows_version() -> [u32; 4] {
    use windows::core::{w, PCWSTR};
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD, RRF_RT_REG_SZ};
    let key = w!("SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion");
    let number = |name: PCWSTR| {
        let (mut value, mut size) = (0u32, std::mem::size_of::<u32>() as u32);
        // SAFETY: the value is as large as the call is told.
        let done = unsafe { RegGetValueW(HKEY_LOCAL_MACHINE, key, name, RRF_RT_REG_DWORD, None, Some((&raw mut value).cast()), Some(&mut size)) };
        if done.is_ok() { value } else { 0 }
    };
    let mut text = [0u16; 16];
    let mut size = size_of_val(&text) as u32;
    // SAFETY: the buffer is as large as the call is told.
    let done = unsafe { RegGetValueW(HKEY_LOCAL_MACHINE, key, w!("CurrentBuildNumber"), RRF_RT_REG_SZ, None, Some(text.as_mut_ptr().cast()), Some(&mut size)) };
    let build = String::from_utf16_lossy(&text).trim_end_matches('\0').parse().ok().filter(|_| done.is_ok()).unwrap_or(0);
    [number(w!("CurrentMajorVersionNumber")), number(w!("CurrentMinorVersionNumber")), build, number(w!("UBR"))]
}

fn os_version() -> Os {
    let [major, minor, build, revision] = windows_version();
    Os::new(major, minor, build, revision, "")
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
        // PR B: the program's version, handed over by its binary (this library's own is 0.0.0).
        version: super::update::version(),
        os: os_version(),
        monitors,
        counts: counts(clip)?,
        verbose_log: super::with(|a| a.prefs.verbose_log)?,
    })
}

fn copy_diagnostics() -> Went {
    let Some(f) = facts() else { return Err(text::COPY_FAILED.to_string()) };
    let copied = copy(&diagnostics::text(&f));
    log(&format!("settings: diagnostics {}", if copied { "copied" } else { "not copied" }));
    if copied {
        Ok(text::COPIED.to_string())
    } else {
        Err(text::COPY_FAILED.to_string())
    }
}

/// `body` on the clipboard, for a button of a page.
pub(super) fn copy(body: &str) -> bool {
    #[cfg(feature = "desktop-tests")]
    let copied = hand("copy", body);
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
            run.copy_text(body) == ActionOutcome::Done
        })
    };
    copied
}

/// 反馈问题 (REQ-436): the page of a new issue, with nothing filled in.
fn feedback() -> Went {
    let opened = super::with(|a| a.system.clone()).is_some_and(|s| s.open_address(ft_common::crash::NEW_ISSUE) == ActionOutcome::Done);
    log(&format!("settings: 反馈问题 {}", if opened { "opened" } else { "failed" }));
    if opened {
        Ok(text::PAGE_OPENED.to_string())
    } else {
        Err(text::PAGE_FAILED.to_string())
    }
}

fn about() -> AboutNow {
    AboutNow { version: super::update::version(), licence: text::LICENCE, notices: NOTICES }
}

/// Test builds only: when `test-clip-seed.txt` in the data folder holds `n`, `n,days` or `n,days,text`, n text items
/// (`seed-1` to `seed-n`, or `text-1` to `text-n` with a text, a second apart, the last a minute and `days` days ago)
/// are put in the clipboard history's store before the engine opens it, as if copied from another program. No
/// clipboard is written; the file is removed.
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
    // `n`, `n,days` or `n,days,text`: the items that many days older, named after the text.
    let mut parts = text.trim().splitn(3, ',').map(str::trim);
    let Some(Ok(n)) = parts.next().map(str::parse::<i64>) else { return };
    let days = parts.next().and_then(|d| d.parse::<i64>().ok()).unwrap_or(0);
    let name = parts.next().filter(|t| !t.is_empty()).unwrap_or("seed").to_string();
    let mut opened = ft_clip_win::store::FileStore::open(&ft_clip_win::store::clipboard_dir(data_dir), settings);
    let _ = opened.store.put_source(SourceId(1), "seed.exe");
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64);
    for i in 1..=n {
        let text = TextBody::new(format!("{name}-{i}").encode_utf16().collect());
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

    /// The build that Windows shows, which its files need not have.
    #[test]
    fn the_version_of_windows_is_the_one_it_shows() {
        let shown = std::process::Command::new("cmd").args(["/d", "/c", "ver"]).output().unwrap().stdout;
        let version = windows_version().map(|n| n.to_string()).join(".");
        assert!(String::from_utf8_lossy(&shown).contains(&version), "{version}");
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
    fn a_folder_takes_what_is_in_it_and_under_it() {
        let d = temp("folder");
        assert_eq!((folder_bytes(&d), folder_bytes(&d.join(SHOTS))), (0, 0), "empty, and not there");
        std::fs::create_dir_all(d.join("texts")).unwrap();
        std::fs::write(d.join("records"), [0; 10]).unwrap();
        std::fs::write(d.join("texts").join("1"), [0; 7]).unwrap();
        assert_eq!(folder_bytes(&d), 17);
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
    fn with_no_record_the_engine_starts_on_the_maxima_over_a_history_and_on_the_stored_limits_on_a_first_run() {
        // On 66e0966 a missing file read as no hold and the engine started on the stored limits.
        let d = temp("none-record");
        let c = ClipSettings { max_items: 3, retention_days: 1, record: false, ..ClipSettings::default() };
        // S2: no history store yet: the stored limits, and the record written with them, also over a record that
        // survived from a run that stopped before the store was made.
        hold_from(&d, &[]);
        assert_eq!(engine_view(c), c);
        assert_eq!(read_record(&d), Some(Record { applied: Limits::of(&c), told: None }));
        assert!(write_record(&d, Record { applied: Limits::MAX, told: Some(Limits::of(&c)) }));
        hold_from(&d, &[]);
        assert_eq!(engine_view(c), c, "a surviving record does not count without the folder");
        assert_eq!(read_record(&d), Some(Record { applied: Limits::of(&c), told: None }), "told cleared");
        // A history and no record: the range maxima, written first.
        std::fs::create_dir_all(ft_clip_win::store::clipboard_dir(&d)).unwrap();
        for report in [vec![], vec![(Holder::Group(Group::Clipboard), Report::Defaults("clipboard.json.bad".into()))]] {
            std::fs::remove_file(record_file(&d)).unwrap();
            hold_from(&d, &report);
            assert_eq!(engine_view(c), Limits::MAX.on(c));
            assert_eq!(read_record(&d).map(|r| r.applied), Some(Limits::MAX));
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn the_engine_starts_on_the_higher_of_the_stored_and_recorded_limits_and_a_damaged_record_on_the_maxima() {
        let d = temp("record");
        std::fs::create_dir_all(ft_clip_win::store::clipboard_dir(&d)).unwrap();
        let r = Record { applied: Limits { max_items: 2000, retention_days: 3650, image_total: 1 << 30 }, told: None };
        assert!(write_record(&d, r));
        assert_eq!(read_record(&d), Some(r));
        hold_from(&d, &[]);
        let low = ClipSettings { retention_days: 90, ..ClipSettings::default() };
        assert_eq!(engine_view(low).retention_days, 3650, "an offline lowering starts on what the engine ran on");
        assert_eq!(engine_view(low).retention_days, 3650, "worked out once: the same start again");
        assert_eq!(read_record(&d), Some(r), "the record already says so: not written again");
        let high = ClipSettings { retention_days: 3650, max_items: 2000, ..ClipSettings::default() };
        hold_from(&d, &[]);
        assert_eq!(engine_view(high), high, "an unchanged start runs the stored settings (T5)");
        // R1: a stored raise above an older, lower record starts on the stored value and is written first.
        let old = Record { applied: Limits { max_items: 3, ..r.applied }, told: None };
        assert!(write_record(&d, old));
        let ten = ClipSettings { max_items: 10, ..high };
        hold_from(&d, &[]);
        assert_eq!(engine_view(ten).max_items, 10, "the higher of the two");
        assert_eq!(read_record(&d).map(|r| r.applied.max_items), Some(10), "written before the engine starts");
        for damaged in ["{damaged", r#"{"v":1,"held":{"max_items":5,"retention_days":5,"image_total":5}}"#] {
            std::fs::write(record_file(&d), damaged).unwrap();
            hold_from(&d, &[]);
            assert_eq!(engine_view(low), Limits::MAX.on(low), "a damaged record never lowers anything");
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_failed_write_of_the_record_removes_it_and_the_next_start_takes_the_maxima() {
        // S1: an older, lower record must not survive a failed write.
        let d = temp("write-fails");
        std::fs::create_dir_all(ft_clip_win::store::clipboard_dir(&d)).unwrap();
        let old = Record { applied: Limits { max_items: 3, ..Limits::MAX }, told: None };
        assert!(write_record(&d, old));
        // With no name left for the new file the write fails.
        let blocked = || ft_win_common::files::temps(&record_file(&d)).collect::<Vec<_>>();
        blocked().iter().for_each(|t| std::fs::create_dir(t).unwrap());
        assert!(!write_record(&d, Record { applied: Limits::MAX, told: None }));
        assert!(!record_file(&d).exists(), "the older record is removed");
        blocked().iter().for_each(|t| std::fs::remove_dir(t).unwrap());
        let ten = ClipSettings { max_items: 10, ..ClipSettings::default() };
        hold_from(&d, &[]);
        assert_eq!(engine_view(ten), Limits::MAX.on(ten), "unknown over a history: the maxima");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn the_notices_list_packages_and_hold_their_texts() {
        let list: Vec<&str> = NOTICES.lines().take_while(|l| !l.is_empty()).collect();
        assert!(list.iter().any(|l| l.starts_with("windows 0.") && l.ends_with(": MIT OR Apache-2.0")), "{list:?}");
        assert!(list.iter().all(|l| l.is_ascii()), "what this program writes itself has no language");
    }
}
