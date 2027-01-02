//! PR 9's pages: 剪贴板历史 (02's settings, REQ-428, REQ-429), 动作 (03's settings, REQ-430), 数据 (REQ-431,
//! REQ-432, REQ-437) and 关于 (REQ-436). Each holds no value of its own: what it shows comes from the app through
//! [`MoreHooks`], and an edit goes back through them against the values the page showed, answered with the values as
//! they stand after it. Confirm steps (SAFE-404) are the app's: it asks before anything goes.
//!
//! The page's state lives in `LIVE`, a `RefCell` borrowed only for pure work, never across a call into the app (a
//! confirm it opens runs a message loop, in which the window draws): what a call needs is copied out first.

use ft_common::trf;
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;

use ft_actions_core::settings::ActionSettings;
use ft_actions_core::terminal::Terminal;
use ft_clip_core::settings::ClipSettings;
use ft_common::crash::{Crash, Outcome, Record};
use ft_prefs_core::actionfields::draft::{self, Draft};
use ft_prefs_core::actionfields::{self, ActionsEdit, RowOp, BRING_IN, TERMINALS};
use ft_prefs_core::clipfields::{self, ClipEdit, ClipField, TAKE_MODES};

use super::kit::{self, Event, FieldText, Group, Id, Item, Says, Set, Setting};
use super::page::PageId;
use crate::util::log;

/// The controls' ids.
pub mod ids {
    use super::Id;
    // 剪贴板历史
    pub const RECORD: Id = 1200;
    pub const TIDY: Id = 1202;
    /// The field of `ClipField::ALL[i]` is `CLIP_FIELD + 3 * i`; its reason line one more.
    pub const CLIP_FIELD: Id = 1211;
    pub const TAKE: Id = 1231;
    // 动作
    pub const BRING_IN: Id = 1301;
    pub const ENGINES: Id = 1341;
    pub const ENGINE_NAME: Id = 1343;
    pub const ENGINE_TEMPLATE: Id = 1345;
    pub const ENGINE_REASON: Id = 1346;
    pub const ADD: Id = 1350;
    pub const SAVE: Id = 1351;
    pub const REMOVE: Id = 1352;
    pub const UP: Id = 1353;
    pub const DOWN: Id = 1354;
    pub const TOGGLE: Id = 1355;
    pub const DEFAULTS: Id = 1356;
    pub const TERMINAL: Id = 1361;
    pub const PINNED_BORDER: Id = 1362;
    pub const COMMAND: Id = 1363;
    pub const COMMAND_REASON: Id = 1364;
    // 数据
    pub const OPEN_DIR: Id = 1402;
    pub const SETTINGS_DATA: Id = 1403;
    pub const CLEAR_USAGE: Id = 1405;
    pub const CLEAR_CLIPBOARD: Id = 1407;
    pub const CLEAR_LOG: Id = 1409;
    pub const VERBOSE: Id = 1410;
    // 04's PR 10: the backup's three buttons (REQ-433 to REQ-435).
    pub const EXPORT: Id = 1420;
    pub const IMPORT: Id = 1421;
    pub const RESTORE: Id = 1422;
    // 11's REQ-1138.
    pub const EXPORT_NOTES: Id = 1430;
    pub const FILES: Id = 1431;
    pub const SHOTS: Id = 1432;
    // 关于
    pub const VERSION: Id = 1501;
    pub const LICENCE: Id = 1502;
    pub const NOTICES: Id = 1503;
    pub const COPY_DIAGNOSTICS: Id = 1505;
    pub const OPEN_LOG: Id = 1506;
    // PR B: the update's three buttons (the owner's decision 10 of 2026-12-18).
    pub const CHECK_UPDATE: Id = 1509;
    pub const INSTALL_UPDATE: Id = 1510;
    pub const OPEN_RELEASE: Id = 1511;
    // 崩溃记录 (REQ-456).
    pub const FEEDBACK: Id = 1512;
    pub const CRASH_NOTICE: Id = 1513;
    pub const NO_CRASHES: Id = 1514;
    /// The record that was seen as the `i`th since the page came has the ids from `CRASHES + CRASH_IDS * i`, wherever it
    /// stands by now: its row, then these.
    pub const CRASHES: Id = 1800;
    pub const CRASH_IDS: Id = 8;
    pub const VIEW: Id = 1;
    pub const DELETE: Id = 2;
    pub const REPORT_TEXT: Id = 3;
    pub const HERE_ONLY: Id = 4;
    pub const HAND_OVER: Id = 5;
    pub const COPY_REPORT: Id = 6;
    pub const REPORT: Id = 7;
}

/// The texts of PR 9's pages.
pub mod text {
    use ft_common::lang::Text;

    pub const RECORD: Text = Text::new("记录剪贴板历史", "Record clipboard history");
    pub const RECORD_NOTE: Text = Text::new("关闭后不再记录新的复制，已有的历史照常可以使用。", "When this is off, nothing new is recorded. You can still use the history you have.");
    pub const TIDY: Text = Text::new("按当前设置整理历史", "Clean Up History to Match Settings");
    pub const TIDY_DO: Text = Text::new("整理…", "Clean Up…");
    pub const HELD: Text = Text::new("保存的设置会移除一部分已有的历史，所以还没有生效。确认整理之前，最大条数、保留天数和图片总量上限按原来的值运行。", "Your saved settings would remove some clipboard history, so they aren’t in effect yet. The maximum number of items, days to keep, and total image limit keep their previous values until you confirm the cleanup.");
    pub const TAKE: Text = Text::new("默认取用动作", "When you choose an item");
    pub const TAKE_NOTE: Text = Text::new("粘贴：直接贴进原来的窗口。仅复制：只放进剪贴板。", "Paste puts it into the window you were using. Copy Only puts it on the clipboard.");
    pub const KEEPS: Text = Text::new("保留", "What to keep");
    pub const KEEPS_NOTE: Text = Text::new("超出条数或天数的历史会自动移除，置顶的不受影响。", "Items past either limit are removed automatically. Pinned items stay.");
    pub const LIMITS: Text = Text::new("大小上限", "Size limits");
    pub const LIMITS_NOTE: Text = Text::new("大小可以写 B、KB、MB、GB，不写单位按 MB；图片按未压缩的大小计算。超过单项上限的内容不会记录；图片总量超出时，先移除最久没用的图片，置顶的保留。", "You can use B, KB, MB, or GB. A number alone is in MB. Images count at their uncompressed size. Anything over a limit for a single item isn’t recorded. When images exceed the total, the least recently used ones are removed first, and pinned ones stay.");
    pub const BRING_IN: Text = Text::new("带入时限", "Attach content copied within");
    pub const BRING_IN_NOTE: Text = Text::new("复制文字或文件后，在这段时间内打开输入窗，复制的内容会一起带进来。图片不带入。", "If you open the launcher this soon after copying text or files, they are attached to it. Images aren’t.");
    pub const TERMINAL: Text = Text::new("终端", "Terminal");
    pub const TERMINAL_NOTE: Text = Text::new("执行「在终端打开」时使用的程序。", "The app that Open in Terminal uses.");
    pub const COMMAND: Text = Text::new("自定义终端命令", "Custom terminal command");
    pub const COMMAND_NOTE: Text = Text::new("用 {path} 代表起始目录。", "Use {path} for the starting folder.");
    pub const PINNED_BORDER: Text = Text::new("置顶窗口的边框", "Show a border around pinned windows");
    pub const PINNED_BORDER_NOTE: Text = Text::new("给用「窗口置顶」置顶的窗口加一圈细边框，颜色跟随系统。", "Windows you keep in front with Always on Top get a thin border in the Windows accent color.");
    pub const ENGINES_NOTE: Text = Text::new("启用的搜索引擎按这个顺序出现在输入窗里，拖动可以调整。", "The search engines that are on appear in the launcher in this order. Drag to rearrange them.");
    pub const NO_ENGINES: Text = Text::new("列表里没有搜索引擎", "No search engines in the list");
    pub const UP: Text = Text::new("上移", "Move Up");
    pub const DOWN: Text = Text::new("下移", "Move Down");
    pub const TOGGLE: Text = Text::new("启用/停用", "Turn On/Off");
    pub const TURN_ON: Text = Text::new("启用", "Turn On");
    pub const TURN_OFF: Text = Text::new("停用", "Turn Off");
    pub const REMOVE: Text = Text::new("删除", "Delete");
    pub const EDITS: Text = Text::new("添加或修改", "Add or change");
    pub const EDITS_NOTE: Text = Text::new("要修改已有的搜索引擎，先在上面的列表里选中它。", "To change a search engine, select it in the list above first.");
    pub const ENGINE_NAME: Text = Text::new("名称", "Name");
    pub const ENGINE_TEMPLATE: Text = Text::new("地址模板", "Address template");
    pub const ENGINE_TEMPLATE_NOTE: Text = Text::new("用 {q} 代表搜索的文字。", "Use {q} for the search text.");
    pub const ADD: Text = Text::new("添加", "Add");
    pub const SAVE: Text = Text::new("保存修改", "Save Changes");
    pub const DEFAULTS: Text = Text::new("恢复默认列表", "Restore the default list");
    pub const DEFAULTS_NOTE: Text = Text::new("恢复为默认的几项，你添加或修改过的会删除。", "Goes back to the default search engines. The ones you added or changed are deleted.");
    pub const RESTORE_DO: Text = Text::new("恢复…", "Restore…");
    pub const NO_ROW: Text = Text::new("请先在列表里选一个搜索引擎。", "Select a search engine from the list first.");
    pub const DRAFT_LOST: Text = Text::new("搜索引擎列表已在别处更改，无法确定刚才选中的是哪一项，请重新选择。", "The list of search engines was changed elsewhere, so your selection may be out of date. Select a search engine again.");
    pub const PLACE: Text = Text::new("位置", "Location");
    pub const DIR: Text = Text::new("数据目录", "Data folder");
    pub const OPEN: Text = Text::new("打开", "Open");
    pub const HOLDS: Text = Text::new("占用", "Storage");
    pub const USAGE: Text = Text::new("使用历史", "Usage history");
    pub const CLIPBOARD: Text = Text::new("剪贴板历史", "Clipboard history");
    pub const NOTES: Text = Text::new("笔记", "Notes");
    pub const FILES: Text = Text::new("搜索文件", "File search");
    pub const SETTINGS_DATA: Text = Text::new("设置和自定义内容", "Settings and customizations");
    pub const LOG: Text = Text::new("日志", "Log");
    pub const CLEAR: Text = Text::new("清空…", "Clear…");
    pub const EXPORT_DO: Text = Text::new("导出…", "Export…");
    pub const IMPORT_DO: Text = Text::new("导入…", "Import…");
    pub const EXPORTING_NOTES: Text = Text::new("正在导出…", "Exporting…");
    pub const VERBOSE: Text = Text::new("详细日志", "Detailed log");
    pub const VERBOSE_NOTE: Text = Text::new("多记录一些运行过程，方便查找问题。", "Records more of what FinalTools does, to help find problems.");
    pub const LOG_NOTE: Text = Text::new("无论是否开启，日志里都没有剪贴板内容、输入的文字、笔记的内容、名称和文件夹名，以及文件搜索索引里的名称和路径。", "With or without the detailed log, the log never holds clipboard content, what you type, the content, names, or folder names of your notes, or names and paths from the file search index.");
    /// What the search of the settings also finds the 数据 page by: what its buttons do.
    pub const CLEAR_USAGE: Text = Text::new("清空使用历史", "Clear Usage History");
    pub const CLEAR_CLIPBOARD: Text = Text::new("清空剪贴板历史", "Clear Clipboard History");
    pub const CLEAR_LOG: Text = Text::new("清空日志", "Clear Logs");
    pub const EXPORT_NOTES: Text = Text::new("导出全部笔记", "Export All Notes");
    pub const BACKUP: Text = Text::new("备份与恢复", "Backup and restore");
    pub const EXPORT: Text = Text::new("导出备份", "Export a backup");
    pub const EXPORT_NOTE: Text = Text::new("把全部设置和自定义内容存成一个文件。", "Saves all settings and customizations to a file.");
    pub const IMPORT: Text = Text::new("导入备份", "Import a backup");
    pub const IMPORT_NOTE: Text = Text::new("用备份替换现在的全部设置和自定义内容，不是合并。", "Replaces all current settings and customizations. It doesn’t merge them.");
    pub const RESTORE: Text = Text::new("恢复默认设置", "Restore default settings");
    pub const RESTORE_NOTE: Text = Text::new("设置回到默认，自定义内容保留。", "Settings go back to their defaults. Customizations are kept.");
    pub const BACKUP_NOTE: Text = Text::new("自定义内容是自添条目、别名、固定、停用清单、应用与动作的快捷键、搜索引擎和不呼出名单。备份不包含剪贴板历史、使用历史、笔记、文件搜索的索引、截图与录屏的记录、图里认出的文字、日志、崩溃记录、异常记录，以及外观主题的图片。", "Customizations are items you added, aliases, pins, turned-off items, app and action shortcuts, search engines, and the Do-Not-Summon List. A backup doesn’t include clipboard history, usage history, notes, the file search index, what is noted of screenshots and recordings, the text recognized in images, logs, crash records, problem reports, or the images of a theme.");
    pub const VERSION: Text = Text::new("版本", "Version");
    pub const LICENCE: Text = Text::new("许可证", "License");
    pub const CHECK_DO: Text = Text::new("检查", "Check");
    pub const SUPPORT: Text = Text::new("支持", "Support");
    pub const COPY: Text = Text::new("复制", "Copy");
    pub const DIAGNOSTICS_NOTE: Text = Text::new("有版本、系统、屏幕和各类数据的数量；没有任何名称、路径、别名、搜索词、剪贴板内容或笔记内容。", "Holds the version, system, displays, and how much of each kind of data there is. No names, paths, aliases, searches, clipboard content, or notes.");
    pub const OPEN_LOG_NOTE: Text = Text::new("日志就在数据目录里。", "The log is in the data folder.");
    pub const PRODUCT: &str = "FinalTools";
    pub const NOTICES: Text = Text::new("第三方组件许可声明", "Third-Party License Notices");
    pub const COPY_DIAGNOSTICS: Text = Text::new("复制诊断信息", "Copy Diagnostics");
    pub const OPEN_LOG: Text = Text::new("打开日志文件夹", "Open Log Folder");
    pub const FEEDBACK: Text = Text::new("反馈问题", "Report a Problem");
    pub const FEEDBACK_NOTE: Text = Text::new("在浏览器里打开 GitHub 上的新问题页面，不预先填入任何内容。", "Opens a new issue on GitHub in your browser, with nothing filled in.");
    pub const CRASHES: Text = Text::new("崩溃记录", "Crash records");
    pub const CRASHES_NOTE: Text = Text::new("记录只留在这台电脑上，最多 20 份，30 天后自动删除。里面没有你输入、复制或写下的任何内容。", "Records stay on this computer. At most 20 are kept, for 30 days. They hold nothing you typed, copied, or wrote.");
    pub const CRASH_NOTICE: Text = Text::new("意外退出后提示", "Tell me after it quits unexpectedly");
    pub const CRASH_NOTICE_NOTE: Text = Text::new("FinalTools 意外退出后，下次打开输入窗时用一行字说明。关闭后仍会记录。", "The next time you open the launcher, one line says so. Records are kept either way.");
    pub const NO_CRASHES: Text = Text::new("没有崩溃记录", "No crash records");
    pub const CRASH_GONE: Text = Text::new("那份记录已经不在了。", "That record is no longer there.");
    pub const VIEW: Text = Text::new("查看", "View");
    pub const HIDE: Text = Text::new("收起", "Hide");
    pub const REPORT: Text = Text::new("报告…", "Report…");
    pub const REPORT_NOTE: Text = Text::new("按「报告」后，上面的全文会随网址交给浏览器和 GitHub，再由你补充并提交。提交需要 GitHub 账号，提交后任何人都能看到。", "Report hands the whole text above to your browser and GitHub as part of the address. You then add to it and submit it. Submitting needs a GitHub account, and anyone can see what you submit.");
    pub const HERE_ONLY: Text = Text::new("只在这台电脑上显示，不在报告里", "Shown on this computer only, not in the report");
    pub const FILE_CHANGED: Text = Text::new("设置已被文件更改，请重试。", "The settings file was changed elsewhere. Try again.");
    pub const NOT_SAVED: Text = Text::new("设置未保存。", "Your change wasn’t saved.");
}

/// What the 剪贴板历史 page shows: the stored settings, and whether their removals are held (04's PR 9 hold).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClipNow {
    pub stored: ClipSettings,
    pub held: bool,
}

/// How the app answered an edit of 剪贴板历史 or 动作.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Done<T> {
    Applied(T),
    /// The value was already stored; nothing was written.
    Same(T),
    /// The confirm step was cancelled: nothing changed.
    Cancelled(T),
    /// The edit was made on values that had changed meanwhile: nothing was written.
    Stale(T),
    Refused { reason: String, now: T },
}

impl<T> Done<T> {
    fn now(&self) -> &T {
        match self {
            Done::Applied(n) | Done::Same(n) | Done::Cancelled(n) | Done::Stale(n) => n,
            Done::Refused { now, .. } => now,
        }
    }
}

/// What the 数据 page shows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DataNow {
    pub dir: String,
    pub settings: String,
    pub usage: String,
    pub clipboard: String,
    pub notes: String,
    /// The index of the file search (REQ-431); none where files are not searched at all.
    pub files: Option<String>,
    /// An export of notes runs; `None` while they are being read, when none can begin.
    pub exporting_notes: Option<bool>,
    /// The search of screenshots and recordings; none where it could not start, and has no page.
    pub shots: Option<String>,
    pub log: String,
    pub verbose: bool,
}

/// A clear the 数据 page asks for; the app confirms first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Clearing {
    Usage,
    Clipboard,
    Log,
}

/// A folder the pages open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Folder {
    Data,
    Log,
}

/// The notices `build.rs` wrote, a line for each package first, under what says how to read them.
fn notices_text(notices: &str) -> String {
    let packages = notices.lines().take_while(|l| !l.is_empty()).count();
    let head = trf!(
        "本程序包含以下 {packages} 个第三方组件，各按其许可证使用。许可证全文在列表之后，每份之前写明适用的组件。",
        "FinalTools includes these {packages} third-party components, each under its own license. The full license texts follow the list, each after the components it applies to."
    );
    format!("{head}\n\n{notices}")
}

/// What the 关于 page shows.
#[derive(Clone, Copy, Debug)]
pub struct AboutNow {
    pub version: &'static str,
    pub licence: &'static str,
    pub notices: &'static str,
}

/// PR B: the update as the 关于 page shows it: the status line and which of its buttons show.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct UpdateNow {
    pub line: String,
    pub can_check: bool,
    pub can_install: bool,
    pub can_open: bool,
}

/// 崩溃记录 as the 关于 page shows them, the newest first.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CrashesNow {
    /// 意外退出后提示.
    pub notice: bool,
    pub crashes: Vec<CrashNow>,
}

/// One of them, and when it last came, by the clock here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CrashNow {
    pub record: Record,
    pub when: String,
}

/// What the page asks for with one of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CrashAct {
    Copy,
    Report,
    Delete,
}

/// PR B: one of the 关于 page's update buttons.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdateAct {
    Check,
    Install,
    OpenPage,
}

/// A backup button of the 数据 page (04's PR 10, REQ-433 to REQ-435).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Backup {
    Export,
    Import,
    Restore,
}

/// What a backup button's flow answered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BackupLine {
    /// Another backup flow is open: nothing was done, and the page shows nothing new (fix round 3, L4).
    Busy,
    /// The flow ran.
    Done(Went),
}

/// How what a row's button does went, or why it was not done; empty when there is nothing to say (the person cancelled).
pub type Went = Result<String, String>;

/// What the pages need from the app; installed once, before the message loop.
#[derive(Clone, Copy)]
pub struct MoreHooks {
    pub clip_current: fn() -> Option<ClipNow>,
    /// One edit against the stored settings the page showed; the app runs the dry run and the confirm (REQ-429).
    pub clip_apply: fn(ClipEdit, ClipSettings) -> Done<ClipNow>,
    pub actions_current: fn() -> Option<ActionSettings>,
    /// One edit against the settings the page showed; 恢复默认列表 is confirmed by the app first.
    pub actions_apply: fn(&ActionsEdit, &ActionSettings) -> Done<ActionSettings>,
    pub data_current: fn() -> DataNow,
    /// The clear after the app's confirm.
    pub clear: fn(Clearing) -> Went,
    /// 详细日志; the line to show when it was not saved.
    pub verbose: fn(bool) -> Option<String>,
    pub open: fn(Folder) -> String,
    /// 04's PR 10: the file dialog, the confirm (default 取消) and the flow; nothing while another flow is open.
    pub backup: fn(Backup) -> BackupLine,
    /// 11's REQ-1138, 导出全部: asks where to and begins; the line to show when nothing began, `None` when it did or the person
    /// did not want it. [`notes_exported`] is told how it ended.
    pub export_notes: fn() -> Option<String>,
    pub copy_diagnostics: fn() -> Went,
    pub about: fn() -> AboutNow,
    /// PR B: the update's status and buttons, and one button pressed; each answers with what the page shows then.
    pub update_current: fn() -> UpdateNow,
    pub update_act: fn(UpdateAct) -> UpdateNow,
    pub crashes: fn() -> CrashesNow,
    /// On the record as the page showed it.
    pub crash_act: fn(CrashAct, &Record) -> Went,
    /// 意外退出后提示; the line to show when it was not saved.
    pub crash_notice: fn(bool) -> Option<String>,
    pub feedback: fn() -> Went,
}

/// The page shown, with what it last took from the app.
#[derive(Clone)]
enum Shown {
    Clip(ClipNow),
    Actions(ActionSettings),
    Data(DataNow),
    About(AboutNow, UpdateNow, CrashesNow),
}

struct Live {
    id: PageId,
    shown: Shown,
    /// The page's text fields, by id: a field with text the person typed since it was last committed or put back
    /// says so itself.
    fields: BTreeMap<Id, FieldText>,
    /// Why something was not done, by the row it was asked of (a field's reason has an id of its own); one that says
    /// nothing is absent.
    lines: BTreeMap<Id, String>,
    /// How the last thing asked of a row of 数据 or 关于 went.
    went: Option<(Id, String)>,
    /// 自定义命令 chosen on the page while the stored command does not pass 03's check: the choice shows with its
    /// field, and nothing is saved until a command passes (G1-3).
    custom_pending: bool,
    /// The engine row the name and template fields were filled from (G1-4, R3): what was typed on a row is saved onto
    /// that row or onto none ([`Draft`]).
    draft: Option<Draft>,
    /// The row selected in the engine list.
    engine_row: Option<usize>,
    /// The crash record whose report shows.
    crash: Option<Crash>,
    /// The records in the list with their numbers, and how many numbers there were since the page came: a press is about
    /// the record it was made on, though another took its place meanwhile. One that says something else by now is another.
    crashes_seen: (Vec<(Id, Record)>, Id),
}

/// What the person did to a control that is not a text field.
#[derive(Clone, PartialEq, Eq)]
enum Did {
    Clicked,
    /// Option or row `usize` chosen.
    Chose(usize),
    /// Row `from` of a sortable list dragged so that it stands at `to`; `was` is the list's rows as the drag began.
    Placed { from: usize, to: usize, was: Vec<String> },
}

thread_local! {
    static HOOKS: Cell<Option<MoreHooks>> = const { Cell::new(None) };
    static LIVE: RefCell<Option<Live>> = const { RefCell::new(None) };
    /// A commit of typed text refused, with its reason shown, since a close or a page switch was asked.
    static REFUSED: Cell<bool> = const { Cell::new(false) };
}

pub fn install(hooks: MoreHooks) {
    HOOKS.with(|h| h.set(Some(hooks)));
}

pub fn installed() -> bool {
    HOOKS.with(|h| h.get().is_some())
}

fn hooks() -> Option<MoreHooks> {
    HOOKS.with(|h| h.get())
}

pub fn is_more(id: PageId) -> bool {
    matches!(id, PageId::Clipboard | PageId::Engines | PageId::ActionSettings | PageId::Data | PageId::About)
}

fn with_live<R>(f: impl FnOnce(&mut Live) -> R) -> Option<R> {
    LIVE.with(|l| l.borrow_mut().as_mut().map(f))
}

fn clip_field_of(id: Id) -> Option<ClipField> {
    let i = id.checked_sub(ids::CLIP_FIELD)?;
    i.is_multiple_of(3).then(|| ClipField::ALL.get((i / 3) as usize).copied()).flatten()
}

fn clip_field_id(f: ClipField) -> Id {
    ids::CLIP_FIELD + 3 * ClipField::ALL.iter().position(|x| *x == f).unwrap_or(0) as Id
}

fn is_engine_field(id: Id) -> bool {
    matches!(id, ids::ENGINE_NAME | ids::ENGINE_TEMPLATE)
}

/// Page `id` is entered; false when the app installed no hooks or has nothing to show for it now.
pub fn create(id: PageId) -> bool {
    let Some(h) = hooks() else { return false };
    let mut fields = BTreeMap::new();
    let shown = match id {
        PageId::Clipboard => {
            let Some(now) = (h.clip_current)() else { return false };
            for f in ClipField::ALL {
                fields.insert(clip_field_id(f), FieldText::new());
            }
            Shown::Clip(now)
        }
        PageId::Engines | PageId::ActionSettings => {
            let Some(now) = (h.actions_current)() else { return false };
            for f in [ids::ENGINE_NAME, ids::ENGINE_TEMPLATE, ids::COMMAND] {
                fields.insert(f, FieldText::new());
            }
            Shown::Actions(now)
        }
        PageId::Data => Shown::Data((h.data_current)()),
        PageId::About => Shown::About((h.about)(), (h.update_current)(), (h.crashes)()),
        _ => return false,
    };
    LIVE.with(|l| *l.borrow_mut() = Some(Live { id, shown, fields, lines: BTreeMap::new(), went: None, custom_pending: false, draft: None, engine_row: None, crash: None, crashes_seen: Default::default() }));
    let _ = with_live(Live::see_crashes);
    show_all();
    true
}

fn shown() -> Option<Shown> {
    with_live(|l| l.shown.clone())
}

fn field_text(id: Id) -> String {
    with_live(|l| l.fields.get(&id).map(|f| f.text().to_string())).flatten().unwrap_or_default()
}

fn set_field(id: Id, text: &str) {
    let _ = with_live(|l| {
        if let Some(f) = l.fields.get_mut(&id) {
            f.show(text);
        }
    });
}

/// Every field shows the values the page last took, but a field with typed text; the engine list selects the
/// draft's row.
fn show_all() {
    match shown() {
        Some(Shown::Clip(now)) => {
            let _ = with_live(|l| {
                for f in ClipField::ALL {
                    if let Some(field) = l.fields.get_mut(&clip_field_id(f)) {
                        field.show_unless_typed(&f.shown(&now.stored));
                    }
                }
            });
        }
        Some(Shown::Actions(a)) => {
            // G1-4: the selection is the draft's row; a list changed elsewhere that leaves it unclear selects nothing.
            let row = draft_row(&a);
            let _ = with_live(|l| {
                l.engine_row = row;
                if let Some(field) = l.fields.get_mut(&ids::COMMAND) {
                    field.show_unless_typed(a.terminal.custom_command());
                }
            });
        }
        Some(Shown::Data(_) | Shown::About(..)) | None => {}
    }
}

/// The draft's row in `a`'s list ([`Draft::against`]): the list it was taken from keeps it; a list changed elsewhere
/// keeps it only where its name and template were and are the only such pair, with the same switch. Otherwise the draft
/// and its fields are cleared and the page says so.
fn draft_row(a: &ActionSettings) -> Option<usize> {
    let d = with_live(|l| l.draft.clone()).flatten()?;
    match d.against(&draft::rows(a)) {
        Some(d) => {
            let r = d.row;
            let _ = with_live(|l| l.draft = Some(d));
            Some(r)
        }
        None => {
            clear_draft();
            say(ids::ENGINES, text::DRAFT_LOST.s());
            None
        }
    }
}

fn clear_draft() {
    let _ = with_live(|l| l.draft = None);
    set_field(ids::ENGINE_NAME, "");
    set_field(ids::ENGINE_TEMPLATE, "");
}

/// Whether row `row` of `a` is the draft's: 保存修改 replaces only that row.
fn draft_is_selected(a: &ActionSettings, row: Option<usize>) -> bool {
    row.is_some() && draft_row(a) == row
}

/// Row `r` of `a`'s engines selected, its fields filled, the draft its.
fn load_draft(a: &ActionSettings, r: usize) {
    let Some(e) = a.engines.get(r) else { return };
    set_field(ids::ENGINE_NAME, e.shown_name());
    set_field(ids::ENGINE_TEMPLATE, e.template.as_str());
    let _ = with_live(|l| {
        l.engine_row = Some(r);
        l.draft = Draft::of(draft::rows(a), r);
    });
}

/// The draft after the page's own edit `edit` of `before`, saved as `after` ([`Draft::after_edit`], carried once by
/// the edit's indices); 新增 makes the added row the draft. `None` with a draft before: its fields are cleared, and
/// the second value is true unless its row was removed or the list reset (the page then says the row could not be
/// told).
fn carry_draft(held: Option<Draft>, edit: &ActionsEdit, before: &ActionSettings, after: &ActionSettings) -> (Option<Draft>, bool) {
    let (b, a) = (draft::rows(before), draft::rows(after));
    let next = match (edit, held.clone()) {
        (ActionsEdit::AddEngine { .. }, _) => a.len().checked_sub(1).and_then(|r| Draft::of(a.clone(), r)),
        (_, Some(d)) => d.after_edit(edit, &b, &a),
        (_, None) => None,
    };
    let mut lost = false;
    if let (Some(d), None) = (&held, &next) {
        clear_draft();
        let gone = matches!(*edit, ActionsEdit::DefaultEngines) || matches!(*edit, ActionsEdit::RemoveEngine { index: i, .. } if d.clone().against(&b).is_some_and(|d| d.row == i));
        lost = !gone;
    }
    (next, lost)
}

fn say(id: Id, line: &str) {
    let _ = with_live(|l| {
        if line.is_empty() {
            l.lines.remove(&id);
        } else {
            l.lines.insert(id, line.to_string());
        }
    });
}

/// How something asked of row `id` went: what was said before goes.
fn went(id: Id, how: Went) {
    let _ = with_live(|l| {
        l.lines.clear();
        l.went = None;
        match how {
            Ok(line) if !line.is_empty() => l.went = Some((id, line)),
            Err(line) if !line.is_empty() => drop(l.lines.insert(id, line)),
            _ => {}
        }
    });
}

/// The values from the app changed (a hand edit, a save of another page): the page shows them, typed text kept.
pub fn refresh() {
    // Whatever page shows draws again: 常规's update switches follow the same state.
    super::dirty();
    let Some(h) = hooks() else { return };
    let Some(id) = with_live(|l| l.id) else { return };
    let shown = match id {
        PageId::Clipboard => (h.clip_current)().map(Shown::Clip),
        PageId::Engines | PageId::ActionSettings => (h.actions_current)().map(Shown::Actions),
        PageId::Data => Some(Shown::Data((h.data_current)())),
        // PR B: the update's state changed (a check came back, a download ended): the line and buttons follow.
        PageId::About => Some(Shown::About((h.about)(), (h.update_current)(), (h.crashes)())),
        _ => None,
    };
    if let Some(s) = shown {
        let _ = with_live(|l| {
            l.shown = s;
            l.see_crashes();
        });
        show_all();
    }
}

/// What was said is in the language from before: it goes.
pub fn language_changed() {
    let _ = with_live(|l| {
        l.lines.clear();
        l.went = None;
    });
    refresh();
}

fn shows_data() -> bool {
    matches!(shown(), Some(Shown::Data(_)))
}

/// The notes, or the space they take, are not what the 数据 page says any more.
pub fn notes_changed() {
    if shows_data() {
        refresh();
    }
}

/// An export of notes ended. False when the 数据 page does not show, so nobody was told.
pub fn notes_exported(how: Went) -> bool {
    let shows = shows_data();
    if shows {
        went(ids::EXPORT_NOTES, how);
    }
    shows
}

/// The report of this crash shows, and its row comes back; when it is not there any more, that is said in the row above
/// them all.
pub fn open_crash(crash: &Crash) -> Id {
    let there = with_live(|l| {
        let Shown::About(_, _, now) = &l.shown else { return None };
        let there = now.crashes.iter().find(|c| c.record.crash.same(crash))?;
        let id = l.crash_id(&there.record)?;
        l.crash = Some(there.record.crash.clone());
        Some(id)
    })
    .flatten();
    there.unwrap_or_else(|| {
        went(ids::CRASH_NOTICE, Ok(text::CRASH_GONE.s().into()));
        ids::CRASH_NOTICE
    })
}

fn crash_title(c: &CrashNow) -> String {
    let program = c.record.crash.program.name();
    match c.record.crash.outcome {
        Outcome::Ended => trf!("{program}意外退出，{}", "{program} quit unexpectedly, {}", c.when),
        Outcome::WentOn => trf!("{program}出错后继续运行，{}", "{program} failed and went on, {}", c.when),
    }
}

/// The page goes: nothing of it is kept.
pub fn forget() {
    let _ = LIVE.with(|l| l.borrow_mut().take());
}

/// Puts the value in effect back in field `id`, its typed text and reason gone.
fn put_back(id: Id) {
    let Some(shown) = shown() else { return };
    let value = match (&shown, clip_field_of(id)) {
        (Shown::Clip(now), Some(f)) => Some(f.shown(&now.stored)),
        (Shown::Actions(a), None) if id == ids::COMMAND => Some(a.terminal.custom_command().to_string()),
        _ => None,
    };
    let Some(value) = value else { return };
    set_field(id, &value);
    if clip_field_of(id).is_some() {
        say(id + 1, "");
    }
    if id == ids::COMMAND {
        say(ids::COMMAND_REASON, "");
    }
    show_all();
}

/// Commits every field with typed text (a page switch, a close). False when one was refused and its reason shows.
pub fn commit_typed() -> bool {
    REFUSED.with(|r| r.set(false));
    let typed: Vec<Id> = with_live(|l| l.fields.iter().filter(|(_, f)| f.is_typed()).map(|(id, _)| *id).collect()).unwrap_or_default();
    for id in typed {
        // The engine fields are a draft for 新增 and 保存修改, not a value: nothing commits them.
        if !is_engine_field(id) {
            commit(id);
        }
    }
    !REFUSED.with(|r| r.get())
}

/// Commits field `id` if the person typed in it.
fn commit(id: Id) {
    let Some(h) = hooks() else { return };
    let Some(text) = with_live(|l| l.fields.get_mut(&id).and_then(FieldText::take_typed)).flatten() else { return };
    if let Some(field) = clip_field_of(id) {
        let Some(Shown::Clip(now)) = shown() else { return };
        let base = now.stored;
        match clipfields::parse(field, &text) {
            Err(why) => {
                REFUSED.with(|r| r.set(true));
                say(id + 1, &clipfields::refusal_text(field, &text, why));
                set_field(id, &field.shown(&base));
            }
            Ok(n) if n == field.value(&base) => {
                say(id + 1, "");
                set_field(id, &field.shown(&base));
            }
            Ok(n) => {
                say(id + 1, "");
                clip_edit(ClipEdit::Number(field, n), base, id);
            }
        }
        return;
    }
    if id == ids::COMMAND {
        let Some(Shown::Actions(base)) = shown() else { return };
        let pending = with_live(|l| l.custom_pending).unwrap_or(false);
        if !pending && text == base.terminal.custom_command() {
            say(ids::COMMAND_REASON, "");
            return;
        }
        let edit = if pending { ActionsEdit::Custom(text) } else { ActionsEdit::Command(text) };
        let done = (h.actions_apply)(&edit, &base);
        if pending && matches!(done, Done::Applied(_) | Done::Same(_)) {
            let _ = with_live(|l| l.custom_pending = false);
        }
        if matches!(done, Done::Refused { .. }) {
            REFUSED.with(|r| r.set(true));
        }
        // 自定义命令 may not be what is chosen after a change from outside, and its row gone: that is said on 终端.
        let at = if matches!(done, Done::Stale(_)) { ids::TERMINAL } else { ids::COMMAND_REASON };
        say(ids::TERMINAL, "");
        say(ids::COMMAND_REASON, "");
        let kept = !matches!(done, Done::Applied(_) | Done::Same(_));
        let now = done.now().clone();
        actions_done(done, at);
        if kept {
            // The field shows the stored command again beside the reason.
            set_field(ids::COMMAND, now.terminal.custom_command());
        }
    }
}

/// One edit made with row `at`, which says why it was not applied.
fn clip_edit(edit: ClipEdit, base: ClipSettings, at: Id) {
    let Some(h) = hooks() else { return };
    let done = (h.clip_apply)(edit, base);
    let line = match &done {
        Done::Stale(_) => text::FILE_CHANGED.to_string(),
        Done::Refused { reason, .. } => reason.clone(),
        _ => String::new(),
    };
    let now = *done.now();
    let field = clip_field_of(at);
    if field.is_some() && !matches!(done, Done::Applied(_) | Done::Same(_)) {
        REFUSED.with(|r| r.set(true));
    }
    say(if field.is_some() { at + 1 } else { at }, &line);
    if !line.is_empty() {
        log(&format!("settings: 剪贴板历史 edit not applied: {line}"));
    }
    let _ = with_live(|l| l.shown = Shown::Clip(now));
    // The committed field shows the value as it stands: the stored one, in the form the page writes it.
    if let Some(f) = field {
        set_field(at, &f.shown(&now.stored));
    }
    show_all();
}

/// The page shows what an edit came to; `at` says why it was not applied.
fn actions_done(done: Done<ActionSettings>, at: Id) {
    let line = match &done {
        Done::Stale(_) => text::FILE_CHANGED.to_string(),
        Done::Refused { reason, .. } => reason.clone(),
        _ => String::new(),
    };
    say(at, &line);
    let now = done.now().clone();
    let _ = with_live(|l| l.shown = Shown::Actions(now));
    show_all();
}

/// What the person did on one of these pages. True when the event was the page's.
pub fn event(event: &Event) -> bool {
    if with_live(|_| ()).is_none() {
        return false;
    }
    match event {
        Event::Typed(id, text) => with_live(|l| l.fields.get_mut(id).map(|f| f.typed(text.clone())).is_some()).unwrap_or(false),
        // Leaving a field commits what was typed in it; a refusal shows its reason and blocks nothing.
        Event::Blur(id) | Event::Enter(id) => {
            if !is_engine_field(*id) {
                commit(*id);
            }
            true
        }
        Event::Escape(id) => {
            if !is_engine_field(*id) {
                put_back(*id);
            }
            true
        }
        Event::Click(id) => command(*id, Did::Clicked),
        Event::Choose(id, i) | Event::Select(id, i) => command(*id, Did::Chose(*i)),
        Event::Dragged { id, from, to, was } => command(*id, Did::Placed { from: *from, to: *to, was: was.clone() }),
        _ => false,
    }
}

/// A click on a button or a switch, or a choice made, on these pages. True when taken.
fn command(id: Id, did: Did) -> bool {
    let Some(h) = hooks() else { return false };
    let Some(shown) = shown() else { return false };
    let clicked = did == Did::Clicked;
    let chosen = match &did {
        Did::Chose(i) => Some(*i),
        Did::Clicked | Did::Placed { .. } => None,
    };
    let placed = match &did {
        Did::Placed { from, to, was } => Some((*from, *to, was.as_slice())),
        Did::Clicked | Did::Chose(_) => None,
    };
    match shown {
        Shown::Clip(now) => {
            let base = now.stored;
            match id {
                ids::RECORD if clicked => clip_edit(ClipEdit::Record(!base.record), base, id),
                ids::TIDY if clicked => clip_edit(ClipEdit::Tidy, base, id),
                ids::TAKE => {
                    if let Some((t, _)) = chosen.and_then(|r| TAKE_MODES.get(r)) {
                        if *t != base.default_take {
                            clip_edit(ClipEdit::DefaultTake(*t), base, id);
                        }
                    }
                }
                _ => return false,
            }
        }
        Shown::Actions(_) => {
            // S3: every pending commit of the page first (a typed 自定义终端命令, as a list edit commits typed text on
            // the other pages), so the edit is built on the values as they stand after it.
            if (clicked || placed.is_some() || id == ids::BRING_IN) && with_live(|l| l.fields.get(&ids::COMMAND).is_some_and(FieldText::is_typed)).unwrap_or(false) {
                commit(ids::COMMAND);
            }
            let Some(Shown::Actions(base)) = self::shown() else { return true };
            let row = with_live(|l| l.engine_row).flatten();
            // A name left as it was shown stays the stored one, in whatever language it was shown (04's REQ-442). A new
            // engine has the name that was read in the field.
            let kept_name = || {
                let (name, changed) = with_live(|l| l.fields.get(&ids::ENGINE_NAME).map(|f| (f.text().to_string(), f.is_changed()))).flatten().unwrap_or_default();
                row.and_then(|r| base.engines.get(r)).filter(|_| !changed).map_or(name, |e| e.name().to_string())
            };
            let template = || field_text(ids::ENGINE_TEMPLATE);
            let edit = match id {
                ids::BRING_IN => chosen.and_then(|r| BRING_IN.get(r)).map(|(b, _)| *b).filter(|b| *b != base.bring_in).map(ActionsEdit::BringIn),
                ids::PINNED_BORDER if clicked => Some(ActionsEdit::PinnedBorder(!base.pinned_border)),
                ids::TERMINAL => match chosen.and_then(|r| TERMINALS.get(r)).map(|(t, _)| *t) {
                    // G1-3: 自定义命令 with a stored command that does not pass: a pending choice with its field,
                    // saved once a command passes.
                    Some(Terminal::Custom) if base.terminal.choice() != Terminal::Custom => match actionfields::apply(&base, &ActionsEdit::Terminal(Terminal::Custom)) {
                        Ok(_) => Some(ActionsEdit::Terminal(Terminal::Custom)),
                        Err(r) => {
                            let _ = with_live(|l| l.custom_pending = true);
                            show_all();
                            say(ids::COMMAND_REASON, &r.text());
                            None
                        }
                    },
                    Some(t) => {
                        if with_live(|l| std::mem::take(&mut l.custom_pending)).unwrap_or(false) {
                            say(ids::COMMAND_REASON, "");
                            show_all();
                        }
                        Some(t).filter(|t| *t != base.terminal.choice()).map(ActionsEdit::Terminal)
                    }
                    None => None,
                },
                // A row dragged to another place (REQ-321's 调整顺序 in one step; the buttons 上移 and 下移 stay).
                // The drag began on the list as the page showed it then: a list refreshed meanwhile (the file
                // changed, and the page read it again) is another list, in which `from` is another row, so nothing
                // moves and the page says what happened, as for a stale edit. S3 as the buttons otherwise: the edit
                // carries the row it was built from, and the hub refuses it when the store moved on unseen.
                ids::ENGINES if placed.is_some() => placed.and_then(|(from, to, was)| {
                    if base.engines.iter().map(actionfields::engine_row).ne(was.iter().cloned()) {
                        say(ids::ENGINES, text::FILE_CHANGED.s());
                        show_all();
                        return None;
                    }
                    actionfields::row_edit(&base, from, RowOp::Place(to))
                }),
                ids::ENGINES => {
                    if let Some(r) = chosen.filter(|r| *r < base.engines.len()) {
                        load_draft(&base, r);
                        say(ids::ENGINE_REASON, "");
                        say(ids::ENGINES, "");
                    }
                    None
                }
                ids::ADD if clicked => Some(ActionsEdit::AddEngine { name: field_text(ids::ENGINE_NAME), template: template() }),
                // G1-4: 保存修改 replaces the row the draft came from, and only while the selection is that row.
                ids::SAVE if clicked && !draft_is_selected(&base, row) => {
                    say(ids::ENGINES, text::NO_ROW.s());
                    None
                }
                ids::SAVE | ids::REMOVE | ids::UP | ids::DOWN | ids::TOGGLE if clicked => match row {
                    None => {
                        say(ids::ENGINES, text::NO_ROW.s());
                        None
                    }
                    Some(index) => {
                        // S3: the edit carries the row it was built from; the hub refuses it as stale otherwise.
                        let op = match id {
                            ids::SAVE => RowOp::Save { name: kept_name(), template: template() },
                            ids::REMOVE => RowOp::Remove,
                            ids::UP => RowOp::Up,
                            ids::DOWN => RowOp::Down,
                            _ => RowOp::Toggle,
                        };
                        let edit = actionfields::row_edit(&base, index, op);
                        if edit.is_none() {
                            say(ids::ENGINES, text::NO_ROW.s());
                        }
                        edit
                    }
                },
                ids::DEFAULTS if clicked => Some(ActionsEdit::DefaultEngines),
                _ => None,
            };
            if let Some(edit) = edit {
                // What is wrong with a name or a template is said beside them.
                let typed = matches!(edit, ActionsEdit::AddEngine { .. } | ActionsEdit::SetEngine { .. });
                // R3: the draft is out of the page while the edit is applied, so the list the edit itself shows again
                // does not move it; then the edit carries it once, from the list it was applied to.
                let held = with_live(|l| l.draft.take()).flatten();
                let done = (h.actions_apply)(&edit, &base);
                // On a stale or refused edit the draft goes back as it was, and the list shown again remaps or
                // clears it by the ordinary rule; a save refused for its content keeps the typed text on its row.
                let applied = matches!(done, Done::Applied(_));
                let (next, lost) = match &done {
                    Done::Applied(after) => carry_draft(held, &edit, &base, after),
                    _ => (held, false),
                };
                // Followed only when applied: 新增 and 保存修改 load their row.
                let follow = next.as_ref().map(|d| d.row).filter(|_| applied && matches!(edit, ActionsEdit::SetEngine { .. } | ActionsEdit::AddEngine { .. }));
                let _ = with_live(|l| l.draft = next);
                let at = match &edit {
                    ActionsEdit::BringIn(_) => ids::BRING_IN,
                    ActionsEdit::PinnedBorder(_) => ids::PINNED_BORDER,
                    ActionsEdit::Terminal(_) => {
                        say(ids::COMMAND_REASON, "");
                        ids::TERMINAL
                    }
                    _ => {
                        say(ids::ENGINES, "");
                        say(ids::ENGINE_REASON, "");
                        say(ids::DEFAULTS, "");
                        match &edit {
                            ActionsEdit::DefaultEngines => ids::DEFAULTS,
                            _ if typed && matches!(done, Done::Refused { .. }) => ids::ENGINE_REASON,
                            _ => ids::ENGINES,
                        }
                    }
                };
                let after = done.now().clone();
                actions_done(done, at);
                if let Some(r) = follow {
                    load_draft(&after, r);
                }
                if lost {
                    say(ids::ENGINES, text::DRAFT_LOST.s());
                }
            }
        }
        Shown::Data(d) => {
            if !clicked {
                return false;
            }
            // What an act without a word of its own came to: the reason it was not done, if there is one.
            let not = |why: Option<String>| Err(why.unwrap_or_default());
            let how = match id {
                ids::OPEN_DIR => Err((h.open)(Folder::Data)),
                ids::EXPORT | ids::IMPORT | ids::RESTORE => {
                    let what = match id {
                        ids::EXPORT => Backup::Export,
                        ids::IMPORT => Backup::Import,
                        _ => Backup::Restore,
                    };
                    // L4: a click while another flow is open does nothing.
                    match (h.backup)(what) {
                        BackupLine::Done(how) => how,
                        BackupLine::Busy => return true,
                    }
                }
                ids::CLEAR_USAGE => (h.clear)(Clearing::Usage),
                ids::CLEAR_CLIPBOARD => (h.clear)(Clearing::Clipboard),
                ids::CLEAR_LOG => (h.clear)(Clearing::Log),
                ids::VERBOSE => not((h.verbose)(!d.verbose)),
                ids::EXPORT_NOTES => not((h.export_notes)()),
                ids::FILES => {
                    super::switch_to(PageId::Files);
                    return true;
                }
                ids::SHOTS => {
                    super::switch_to(PageId::Shots);
                    return true;
                }
                _ => return false,
            };
            // REQ-431: the readouts again after each act, the command data among them.
            let now = (h.data_current)();
            let _ = with_live(|l| {
                if matches!(l.shown, Shown::Data(_)) {
                    l.shown = Shown::Data(now);
                }
            });
            went(id, how);
        }
        Shown::About(_, _, crashes) => {
            if !clicked {
                return false;
            }
            match id {
                ids::COPY_DIAGNOSTICS => went(id, (h.copy_diagnostics)()),
                ids::OPEN_LOG => went(id, Err((h.open)(Folder::Log))),
                ids::CHECK_UPDATE | ids::INSTALL_UPDATE | ids::OPEN_RELEASE => {
                    let act = match id {
                        ids::CHECK_UPDATE => UpdateAct::Check,
                        ids::INSTALL_UPDATE => UpdateAct::Install,
                        _ => UpdateAct::OpenPage,
                    };
                    let update = (h.update_act)(act);
                    let _ = with_live(|l| {
                        if let Shown::About(_, shown, _) = &mut l.shown {
                            *shown = update;
                        }
                    });
                }
                ids::FEEDBACK => went(id, (h.feedback)()),
                ids::CRASH_NOTICE => {
                    let not = (h.crash_notice)(!crashes.notice);
                    refresh();
                    went(id, Err(not.unwrap_or_default()));
                }
                _ if id >= ids::CRASHES => {
                    let (at, what) = ((id - ids::CRASHES) / ids::CRASH_IDS, (id - ids::CRASHES) % ids::CRASH_IDS);
                    let Some(seen) = with_live(|l| l.crashes_seen.0.iter().find(|(n, _)| *n == at).map(|(_, seen)| seen.clone())).flatten() else { return false };
                    let Some(CrashNow { record, .. }) = crashes.crashes.iter().find(|c| c.record.says_the_same(&seen)) else { return false };
                    let base = id - what;
                    // Only what the person has before them is handed over.
                    if [ids::COPY_REPORT, ids::REPORT].contains(&what) && !with_live(|l| l.shows_crash(record)).unwrap_or(false) {
                        return false;
                    }
                    match what {
                        ids::VIEW => {
                            let _ = with_live(|l| l.crash = if l.shows_crash(record) { None } else { Some(record.crash.clone()) });
                        }
                        ids::COPY_REPORT => went(base + ids::HAND_OVER, (h.crash_act)(CrashAct::Copy, record)),
                        ids::REPORT => went(base + ids::HAND_OVER, (h.crash_act)(CrashAct::Report, record)),
                        ids::DELETE => {
                            let how = (h.crash_act)(CrashAct::Delete, record);
                            if how.is_ok() {
                                // One that comes again is another, which the person did not open and no press was made on.
                                let _ = with_live(|l| {
                                    l.crashes_seen.0.retain(|(n, _)| *n != at);
                                    if l.shows_crash(record) {
                                        l.crash = None;
                                    }
                                });
                            }
                            refresh();
                            went(base, how);
                        }
                        _ => return false,
                    }
                }
                _ => return false,
            }
        }
    }
    true
}

/// What a field of 剪贴板历史 takes, beside it.
fn range(f: ClipField) -> String {
    let (least, most) = f.range().into_inner();
    let (least, most) = if f.is_size() { (clipfields::size_text(least), clipfields::size_text(most)) } else { (least.to_string(), most.to_string()) };
    match f {
        ClipField::RetentionDays => trf!("{least}～{most} 天", "{least} to {most} days"),
        ClipField::FileListLimit => trf!("一次复制的文件个数，{least}～{most}", "Files copied at once, {least} to {most}"),
        _ => trf!("{least}～{most}", "{least} to {most}"),
    }
}

pub fn items(out: &mut Vec<Item>) {
    LIVE.with(|l| {
        if let Some(l) = l.borrow().as_ref() {
            out.extend(l.groups().into_iter().map(Item::Group));
        }
    });
}

impl Live {
    fn line(&self, id: Id) -> &str {
        self.lines.get(&id).map_or("", String::as_str)
    }

    fn field(&self, id: Id) -> Set {
        let field = self.fields.get(&id).cloned().unwrap_or_default();
        match id {
            ids::ENGINE_NAME => kit::field(field.item(id, "")),
            // An address or a command is long.
            ids::ENGINE_TEMPLATE | ids::COMMAND => kit::field(field.wide(id, "", "")),
            _ => kit::number(field.item(id, "")),
        }
    }

    /// A row that says `about` it, then how what was last asked of it went.
    fn row(&self, id: Id, title: &str, about: &str, set: Set) -> Setting {
        let went = self.went.as_ref().filter(|(at, _)| *at == id).map(|(_, line)| line.as_str());
        let detail = [about, went.unwrap_or_default()].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join("\n");
        kit::row(id, title, set).detail(&detail).warns(self.line(id))
    }

    fn groups(&self) -> Vec<Group> {
        match &self.shown {
            Shown::Clip(now) => self.clip(now),
            Shown::Actions(a) if self.id == PageId::ActionSettings => vec![self.actions(a)],
            Shown::Actions(a) => self.engines(a),
            Shown::Data(d) => self.data(d),
            Shown::About(about, update, crashes) => self.about(about, update, crashes),
        }
    }

    fn clip(&self, now: &ClipNow) -> Vec<Group> {
        let modes = TAKE_MODES.map(|(_, n)| n.s());
        let number = |f: ClipField| {
            let id = clip_field_id(f);
            kit::row(id, f.label(), self.field(id)).detail(&range(f)).warns(self.line(id + 1))
        };
        let tidy = now.held.then(|| {
            let why = [text::HELD.s(), self.line(ids::TIDY)].join("\n");
            kit::group("", [kit::row(ids::TIDY, text::TIDY.s(), kit::danger(text::TIDY_DO.s())).warns(why.trim_end())])
        });
        let first = [
            self.row(ids::RECORD, text::RECORD.s(), text::RECORD_NOTE.s(), Set::Switch(now.stored.record)),
            self.row(ids::TAKE, text::TAKE.s(), text::TAKE_NOTE.s(), kit::pick(&modes, TAKE_MODES.iter().position(|(t, _)| *t == now.stored.default_take))),
        ];
        let keeps = kit::group(text::KEEPS.s(), [ClipField::MaxItems, ClipField::RetentionDays].map(number));
        // Nothing is held any more, and the row that would say it is gone.
        let warns = if now.held { String::new() } else { self.line(ids::TIDY).to_string() };
        let limits = kit::group(text::LIMITS.s(), [ClipField::TextLimit, ClipField::ImageLimit, ClipField::ImageTotal, ClipField::FileListLimit].map(number));
        tidy.into_iter().chain([kit::group("", first), Group { warns, ..kit::noted(keeps, text::KEEPS_NOTE.s()) }, kit::noted(limits, text::LIMITS_NOTE.s())]).collect()
    }

    fn actions(&self, a: &ActionSettings) -> Group {
        let choice = if self.custom_pending { Terminal::Custom } else { a.terminal.choice() };
        let mut rows = vec![
            self.row(ids::BRING_IN, text::BRING_IN.s(), text::BRING_IN_NOTE.s(), kit::pick(&BRING_IN.map(|(_, n)| n.s()), BRING_IN.iter().position(|(b, _)| *b == a.bring_in))),
            self.row(ids::TERMINAL, text::TERMINAL.s(), text::TERMINAL_NOTE.s(), kit::pick(&TERMINALS.map(|(_, n)| n.s()), TERMINALS.iter().position(|(t, _)| *t == choice))),
        ];
        if choice == Terminal::Custom {
            rows.push(kit::row(ids::COMMAND, text::COMMAND.s(), self.field(ids::COMMAND)).detail(text::COMMAND_NOTE.s()).warns(self.line(ids::COMMAND_REASON)));
        }
        rows.push(self.row(ids::PINNED_BORDER, text::PINNED_BORDER.s(), text::PINNED_BORDER_NOTE.s(), Set::Switch(a.pinned_border)));
        kit::group("", rows)
    }

    fn engines(&self, a: &ActionSettings) -> Vec<Group> {
        let (at, count) = (self.engine_row, a.engines.len());
        let toggle = match at.and_then(|r| a.engines.get(r)) {
            None => text::TOGGLE,
            Some(e) if e.enabled => text::TURN_OFF,
            Some(_) => text::TURN_ON,
        };
        let rows = a.engines.iter().map(|e| kit::Row::plain(actionfields::engine_row(e))).collect();
        let list = Set::List {
            list: Box::new(kit::sortable_list(ids::ENGINES, rows, at, count.clamp(3, 8) as u8, text::NO_ENGINES.s())),
            buttons: vec![
                kit::button_if(ids::UP, text::UP.s(), at.is_some_and(|r| r > 0)),
                kit::button_if(ids::DOWN, text::DOWN.s(), at.is_some_and(|r| r + 1 < count)),
                kit::button_if(ids::TOGGLE, toggle.s(), at.is_some()),
                kit::button_if(ids::REMOVE, text::REMOVE.s(), at.is_some()),
            ],
        };
        let list = kit::row(ids::ENGINES, "", list).warns(self.line(ids::ENGINES));
        let edits = [
            kit::row(ids::ENGINE_NAME, text::ENGINE_NAME.s(), self.field(ids::ENGINE_NAME)),
            kit::row(ids::ENGINE_TEMPLATE, text::ENGINE_TEMPLATE.s(), self.field(ids::ENGINE_TEMPLATE)).detail(text::ENGINE_TEMPLATE_NOTE.s()),
            kit::row(ids::ENGINE_REASON, "", Set::Buttons(vec![kit::button(ids::ADD, text::ADD.s()), kit::button_if(ids::SAVE, text::SAVE.s(), at.is_some())])),
        ];
        let edits = Group { warns: self.line(ids::ENGINE_REASON).to_string(), ..kit::noted(kit::group(text::EDITS.s(), edits), text::EDITS_NOTE.s()) };
        let defaults = kit::row(ids::DEFAULTS, text::DEFAULTS.s(), kit::danger(text::RESTORE_DO.s())).detail(text::DEFAULTS_NOTE.s()).warns(self.line(ids::DEFAULTS));
        vec![kit::noted(kit::group("", [list]), text::ENGINES_NOTE.s()), edits, kit::group("", [defaults])]
    }

    fn data(&self, d: &DataNow) -> Vec<Group> {
        let clear = || kit::danger(text::CLEAR.s());
        let exporting = d.exporting_notes == Some(true);
        let notes = if exporting { format!("{}\n{}", d.notes, text::EXPORTING_NOTES) } else { d.notes.clone() };
        let export = Set::Button { label: text::EXPORT_DO.to_string(), danger: false, busy: exporting };
        let holds = [
            Some(self.row(ids::CLEAR_USAGE, text::USAGE.s(), &d.usage, clear())),
            Some(self.row(ids::CLEAR_CLIPBOARD, text::CLIPBOARD.s(), &d.clipboard, clear())),
            Some(self.row(ids::EXPORT_NOTES, text::NOTES.s(), &notes, export).enabled(d.exporting_notes.is_some())),
            d.files.as_ref().map(|files| self.row(ids::FILES, text::FILES.s(), files, kit::link(""))),
            d.shots.as_ref().map(|shots| self.row(ids::SHOTS, super::shots::text::TITLE.s(), shots, kit::link(""))),
            Some(self.row(ids::SETTINGS_DATA, text::SETTINGS_DATA.s(), &d.settings, kit::info(""))),
            Some(self.row(ids::CLEAR_LOG, text::LOG.s(), &d.log, clear())),
            Some(self.row(ids::VERBOSE, text::VERBOSE.s(), text::VERBOSE_NOTE.s(), Set::Switch(d.verbose))),
        ];
        let backup = [
            self.row(ids::EXPORT, text::EXPORT.s(), text::EXPORT_NOTE.s(), kit::act(text::EXPORT_DO.s())),
            self.row(ids::IMPORT, text::IMPORT.s(), text::IMPORT_NOTE.s(), kit::act(text::IMPORT_DO.s())),
            self.row(ids::RESTORE, text::RESTORE.s(), text::RESTORE_NOTE.s(), kit::danger(text::RESTORE_DO.s())),
        ];
        vec![
            kit::group(text::PLACE.s(), [self.row(ids::OPEN_DIR, text::DIR.s(), &d.dir, kit::act(text::OPEN.s()))]),
            kit::noted(kit::group(text::HOLDS.s(), holds.into_iter().flatten()), text::LOG_NOTE.s()),
            kit::noted(kit::group(text::BACKUP.s(), backup), text::BACKUP_NOTE.s()),
        ]
    }

    fn shows_crash(&self, r: &Record) -> bool {
        self.crash.as_ref().is_some_and(|c| c.same(&r.crash))
    }

    fn see_crashes(&mut self) {
        let Shown::About(_, _, now) = &self.shown else { return };
        // One that comes again after it was deleted is not one the person opened.
        if self.crash.as_ref().is_some_and(|open| !now.crashes.iter().any(|c| c.record.crash.same(open))) {
            self.crash = None;
        }
        let (seen, next) = &mut self.crashes_seen;
        seen.retain(|(_, s)| now.crashes.iter().any(|c| c.record.says_the_same(s)));
        for c in &now.crashes {
            if !seen.iter().any(|(_, s)| c.record.says_the_same(s)) {
                seen.push((*next, c.record.clone()));
                *next += 1;
            }
        }
    }

    fn crash_id(&self, record: &Record) -> Option<Id> {
        self.crashes_seen.0.iter().find(|(_, seen)| seen.says_the_same(record)).map(|(n, _)| ids::CRASHES + ids::CRASH_IDS * n)
    }

    fn crashes(&self, now: &CrashesNow) -> Group {
        let mut rows = vec![self.row(ids::CRASH_NOTICE, text::CRASH_NOTICE.s(), text::CRASH_NOTICE_NOTE.s(), Set::Switch(now.notice))];
        if now.crashes.is_empty() {
            rows.push(kit::row(ids::NO_CRASHES, text::NO_CRASHES.s(), kit::info("")));
        }
        for c in &now.crashes {
            let Some(id) = self.crash_id(&c.record) else { continue };
            let opened = self.shows_crash(&c.record);
            let (version, times) = (&c.record.crash.version, c.record.times);
            let about = trf!(zh: ("版本 {version}，共 {times} 次"), en: ("Version {version}, {}", ft_common::lang::count(times, "time", "times")));
            let buttons = vec![kit::button(id + ids::VIEW, if opened { text::HIDE } else { text::VIEW }.s()), kit::button(id + ids::DELETE, text::REMOVE.s())];
            rows.push(self.row(id, &crash_title(c), &about, Set::Buttons(buttons)));
            if !opened {
                continue;
            }
            let report = c.record.report();
            let lines = report.lines().count().clamp(4, 14) as u8;
            rows.push(kit::row(id + ids::REPORT_TEXT, "", Set::Box(report, lines)));
            let hand_over = vec![kit::button(id + ids::COPY_REPORT, text::COPY.s()), kit::button(id + ids::REPORT, text::REPORT.s())];
            rows.push(self.row(id + ids::HAND_OVER, "", text::REPORT_NOTE.s(), Set::Buttons(hand_over)));
            let mut here = trf!("最近一次：{}", "Last time: {}", c.when);
            let others = c.record.others();
            if !others.is_empty() {
                here.push('\n');
                here.push_str(&trf!("报告里的「其他模块」：{}", "“Another module” in the report: {}", others.join(ft_common::tr!("、", ", "))));
            }
            rows.push(kit::row(id + ids::HERE_ONLY, text::HERE_ONLY.s(), kit::info("")).detail(&here));
        }
        kit::noted(kit::group(text::CRASHES.s(), rows), text::CRASHES_NOTE.s())
    }

    fn about(&self, about: &AboutNow, update: &UpdateNow, crashes: &CrashesNow) -> Vec<Group> {
        use ft_update_core::text as words;
        let program = [
            Some(kit::row(ids::VERSION, text::VERSION.s(), kit::info(about.version))),
            Some(kit::row(ids::LICENCE, text::LICENCE.s(), kit::info(about.licence))),
            Some(kit::row(ids::CHECK_UPDATE, words::CHECK.s(), kit::act(text::CHECK_DO.s())).detail(&update.line).enabled(update.can_check)),
            update.can_install.then(|| kit::row(ids::INSTALL_UPDATE, words::INSTALL.s(), kit::act(words::UPDATE.s()))),
            update.can_open.then(|| kit::row(ids::OPEN_RELEASE, words::OPEN_PAGE.s(), kit::act(text::OPEN.s()))),
        ];
        let support = [
            self.row(ids::FEEDBACK, text::FEEDBACK.s(), text::FEEDBACK_NOTE.s(), kit::act(text::OPEN.s())),
            self.row(ids::COPY_DIAGNOSTICS, text::COPY_DIAGNOSTICS.s(), text::DIAGNOSTICS_NOTE.s(), kit::act(text::COPY.s())),
            self.row(ids::OPEN_LOG, text::OPEN_LOG.s(), text::OPEN_LOG_NOTE.s(), kit::act(text::OPEN.s())),
        ];
        let notices = kit::row(ids::NOTICES, "", Set::Box(notices_text(about.notices), 12));
        vec![
            kit::noted(kit::group(text::PRODUCT, program.into_iter().flatten()), words::ABOUT_NOTE.s()),
            kit::group(text::SUPPORT.s(), support),
            self.crashes(crashes),
            kit::group(text::NOTICES.s(), [notices]),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use ft_actions_core::search::Engine;

    thread_local! {
        /// The stored 动作 settings of the test's app; the hooks read and write them on this thread.
        static STORED: RefCell<ActionSettings> = RefCell::new(ActionSettings::default());
    }

    fn actions_current() -> Option<ActionSettings> {
        Some(STORED.with(|s| s.borrow().clone()))
    }

    /// The hub as the app runs it, without the file: stale against the stored values, else 03's rule applied and
    /// the result stored.
    fn actions_apply(edit: &ActionsEdit, base: &ActionSettings) -> Done<ActionSettings> {
        let current = actions_current().unwrap();
        if current != *base {
            return Done::Stale(current);
        }
        match actionfields::apply(&current, edit) {
            Ok(next) if next == current => Done::Same(current),
            Ok(next) => {
                STORED.with(|s| *s.borrow_mut() = next.clone());
                Done::Applied(next)
            }
            Err(actionfields::Refusal::Stale) => Done::Stale(current),
            Err(r) => Done::Refused { reason: r.text(), now: current },
        }
    }

    fn unused_clip() -> Option<ClipNow> {
        None
    }

    fn unused_clip_apply(_: ClipEdit, _: ClipSettings) -> Done<ClipNow> {
        unreachable!()
    }

    fn hooks() -> MoreHooks {
        MoreHooks {
            clip_current: unused_clip,
            clip_apply: unused_clip_apply,
            actions_current,
            actions_apply,
            data_current: DataNow::default,
            clear: |_| unreachable!(),
            verbose: |_| unreachable!(),
            open: |_| unreachable!(),
            backup: |_| unreachable!(),
            export_notes: || unreachable!(),
            copy_diagnostics: || unreachable!(),
            about: || unreachable!(),
            update_current: UpdateNow::default,
            update_act: |_| unreachable!(),
            crashes: CrashesNow::default,
            crash_act: |_, _| unreachable!(),
            crash_notice: |_| unreachable!(),
            feedback: || unreachable!(),
        }
    }

    fn names() -> Vec<String> {
        STORED.with(|s| s.borrow().engines.iter().map(|e| e.name().to_string()).collect())
    }

    fn engines_shown() -> (Vec<String>, Option<usize>, bool) {
        let mut out = Vec::new();
        items(&mut out);
        kit::plain(out)
            .into_iter()
            .find_map(|i| match i {
                Item::List { id, rows, selected, sortable, .. } if id == ids::ENGINES => Some((rows.into_iter().map(|r| r.first).collect(), selected, sortable)),
                _ => None,
            })
            .expect("the engine list")
    }

    /// The rows the page shows in the engine list.
    fn shown_rows() -> Vec<String> {
        engines_shown().0
    }

    fn actions_line() -> Option<String> {
        with_live(|l| l.lines.get(&ids::ENGINES).cloned()).flatten()
    }

    /// 04's REQ-442: 必应 is Bing in English, in its field too. Saved without a change it stays 必应 in the file; another
    /// name is the user's own.
    #[test]
    fn an_engine_shown_by_its_english_name_keeps_the_stored_one() {
        use ft_common::lang::{with, Lang};
        with(Lang::En, || {
            STORED.with(|s| s.borrow_mut().engines = ft_actions_core::search::default_engines());
            let at = names().iter().position(|n| n == "必应").unwrap();
            install(hooks());
            assert!(create(PageId::Engines));
            assert!(event(&Event::Select(ids::ENGINES, at)));
            assert_eq!(field_text(ids::ENGINE_NAME), "Bing");
            assert!(event(&Event::Click(ids::SAVE)));
            assert_eq!(names()[at], "必应");
            // Another engine made from it is called what the field said.
            set_field(ids::ENGINE_TEMPLATE, "https://example.com/?q={q}");
            assert!(event(&Event::Click(ids::ADD)));
            assert_eq!(names().last().unwrap(), "Bing");
        });
        // Shown in one language and saved in that one or the other: only what was typed in the field is a new name.
        for (from, to) in [(Lang::Zh, Lang::Zh), (Lang::Zh, Lang::En), (Lang::En, Lang::Zh), (Lang::En, Lang::En)] {
            let shown = with(from, || ft_common::tr!("必应", "Bing"));
            for typed in [None, Some("必应"), Some("Bing"), Some("Mine")] {
                STORED.with(|s| s.borrow_mut().engines = ft_actions_core::search::default_engines());
                let at = names().iter().position(|n| n == "必应").unwrap();
                with(from, || {
                    assert!(create(PageId::Engines) && event(&Event::Select(ids::ENGINES, at)));
                    assert_eq!(field_text(ids::ENGINE_NAME), shown);
                    assert!(typed.is_none_or(|t| event(&Event::Typed(ids::ENGINE_NAME, t.into()))));
                });
                with(to, || assert!(event(&Event::Click(ids::SAVE))));
                assert_eq!(names()[at], typed.filter(|t| *t != shown).unwrap_or("必应"), "{from:?} {to:?} {typed:?}");
            }
        }
    }

    /// A row dragged to another place on the 动作 page: the list is sortable, the edit goes through the hub and the
    /// page shows the new order; the selected row (the draft) follows its engine; a drag that began on a list the
    /// page has since refreshed (so that `from` names another row) moves nothing and the page says so; a drag on
    /// the refreshed list goes through; a store that moved on unseen by the page is stale at the hub.
    #[test]
    fn a_dragged_engine_row_is_placed_through_the_hub_and_the_draft_follows() {
        STORED.with(|s| {
            let engines = ["A", "B", "C", "D"].iter().map(|n| Engine::new(n, &format!("https://{n}.example/?q={{q}}"), true).unwrap()).collect();
            *s.borrow_mut() = ActionSettings { engines, ..ActionSettings::default() };
        });
        install(hooks());
        assert!(create(PageId::Engines));
        let (rows, selected, sortable) = engines_shown();
        assert!(sortable, "the engine list can be sorted by a drag");
        assert_eq!((rows.len(), selected), (4, None));
        // C selected: its fields are the draft.
        assert!(event(&Event::Select(ids::ENGINES, 2)));
        assert_eq!(field_text(ids::ENGINE_NAME), "C");
        // A dragged after C.
        assert!(event(&Event::Dragged { id: ids::ENGINES, from: 0, to: 2, was: rows }));
        assert_eq!(names(), ["B", "C", "A", "D"]);
        let (rows, selected, _) = engines_shown();
        assert!(rows[2].starts_with('A'), "the page shows the new order: {rows:?}");
        assert_eq!(selected, Some(1), "the draft follows C");
        assert_eq!(field_text(ids::ENGINE_NAME), "C");
        assert_eq!(with_live(|l| l.lines.get(&ids::ENGINE_REASON).cloned()).flatten(), None, "nothing to explain");
        // A drag let go where the row was changes nothing.
        assert!(event(&Event::Dragged { id: ids::ENGINES, from: 3, to: 3, was: rows.clone() }));
        assert_eq!(names(), ["B", "C", "A", "D"]);
        // The list is refreshed under the drag (the file changed; the page read it again and shows D C A B): the
        // drag that took B at row 0 would now move D. Nothing moves; the page says the settings changed.
        STORED.with(|s| s.borrow_mut().engines.swap(0, 3));
        refresh();
        let now = shown_rows();
        assert!(now[0].starts_with('D') && now[3].starts_with('B'), "the page shows the refreshed list: {now:?}");
        assert!(event(&Event::Dragged { id: ids::ENGINES, from: 0, to: 2, was: rows }));
        assert_eq!(names(), ["D", "C", "A", "B"], "nothing moved");
        assert_eq!(actions_line().as_deref(), Some(text::FILE_CHANGED.s()));
        // The same drag, begun on the list as it is now, goes through.
        assert!(event(&Event::Dragged { id: ids::ENGINES, from: 0, to: 2, was: now }));
        assert_eq!(names(), ["C", "A", "D", "B"]);
        // The store moved on unseen by the page: the hub refuses the edit as stale, nothing moves, the page says so.
        let rows = shown_rows();
        STORED.with(|s| s.borrow_mut().engines.swap(0, 3));
        assert!(event(&Event::Dragged { id: ids::ENGINES, from: 0, to: 1, was: rows }));
        assert_eq!(names(), ["B", "A", "D", "C"], "nothing moved");
        assert_eq!(actions_line().as_deref(), Some(text::FILE_CHANGED.s()));
        forget();
    }

    fn groups_shown() -> Vec<Group> {
        with_live(|l| l.groups()).expect("a page")
    }

    fn row_of(id: Id) -> Setting {
        groups_shown().into_iter().flat_map(|g| g.rows).find(|r| r.id == id).unwrap_or_else(|| panic!("row {id}"))
    }

    /// What is asked of a row of 数据 is answered on that row, a reason apart from what went well, and the next answer takes
    /// its place; the readouts stay.
    #[test]
    fn how_an_act_on_the_data_page_went_is_said_on_its_row() {
        let now = || DataNow { dir: r"C:\data".into(), usage: "三项".into(), notes: "两条".into(), files: Some("九个".into()), exporting_notes: Some(false), ..DataNow::default() };
        install(MoreHooks {
            data_current: now,
            clear: |what| if what == Clearing::Log { Err("没有清空".into()) } else { Ok("清空了".into()) },
            backup: |what| if what == Backup::Import { BackupLine::Busy } else { BackupLine::Done(Ok(String::new())) },
            ..hooks()
        });
        assert!(create(PageId::Data));
        assert_eq!((row_of(ids::OPEN_DIR).detail, row_of(ids::FILES).detail), (r"C:\data".into(), "九个".into()));
        assert!(!groups_shown().iter().flat_map(|g| &g.rows).any(|r| r.id == ids::SHOTS), "it could not start: there is no page to go to");
        assert!(event(&Event::Click(ids::CLEAR_USAGE)));
        assert_eq!((row_of(ids::CLEAR_USAGE).detail.as_str(), row_of(ids::CLEAR_USAGE).warns.as_str()), ("三项\n清空了", ""));
        assert!(event(&Event::Click(ids::CLEAR_LOG)));
        assert_eq!((row_of(ids::CLEAR_LOG).detail.as_str(), row_of(ids::CLEAR_LOG).warns.as_str()), ("", "没有清空"));
        assert_eq!(row_of(ids::CLEAR_USAGE).detail, "三项", "the answer before is gone");
        assert!(event(&Event::Click(ids::IMPORT)));
        assert_eq!(row_of(ids::CLEAR_LOG).warns, "没有清空", "another flow is open: nothing new");
        assert!(event(&Event::Click(ids::EXPORT)));
        assert_eq!(row_of(ids::CLEAR_LOG).warns, "", "cancelled: nothing to say");
        assert!(notes_exported(Err("少了图片".into())));
        assert_eq!((row_of(ids::EXPORT_NOTES).detail, row_of(ids::EXPORT_NOTES).warns), ("两条".into(), "少了图片".into()));
        language_changed();
        assert_eq!(row_of(ids::EXPORT_NOTES).warns, "");
        forget();
        assert!(!notes_exported(Ok("导出了".into())));
    }

    /// 04's REQ-405 on 剪贴板历史: a number that does not do is refused beside its field, with what it takes; the row beside it
    /// says nothing. Held settings are a row of their own, with why, for as long as they are.
    #[test]
    fn a_refused_number_and_held_settings_are_said_on_their_rows() {
        thread_local! {
            static HELD: Cell<bool> = const { Cell::new(true) };
        }
        fn now() -> ClipNow {
            ClipNow { stored: ClipSettings::default(), held: HELD.get() }
        }
        install(MoreHooks {
            clip_current: || Some(now()),
            clip_apply: |edit, _| {
                if edit == ClipEdit::Tidy {
                    HELD.set(false);
                    return Done::Applied(now());
                }
                Done::Refused { reason: "没有保存".into(), now: now() }
            },
            ..hooks()
        });
        assert!(create(PageId::Clipboard));
        assert!(row_of(ids::TIDY).warns == text::HELD.s() && matches!(row_of(ids::TIDY).set, Set::Button { danger: true, .. }));
        let (items, days) = (clip_field_id(ClipField::MaxItems), clip_field_id(ClipField::RetentionDays));
        assert_eq!((row_of(items).detail.as_str(), row_of(days).detail.as_str()), ("1～10000", "1～3650 天"));
        assert!(event(&Event::Typed(items, "10001".into())) && event(&Event::Blur(items)));
        assert_eq!(row_of(items).warns, "「10001」超出范围，请填 1～10000 的整数");
        assert_eq!(row_of(days).warns, "");
        assert!(event(&Event::Click(ids::RECORD)));
        assert_eq!(row_of(ids::RECORD).warns, "没有保存");
        assert!(event(&Event::Click(ids::TIDY)));
        assert!(groups_shown().iter().flat_map(|g| &g.rows).all(|r| r.id != ids::TIDY), "nothing held any more");
        forget();
    }

    /// The buttons under the engines are for what is selected; a name or a template that does not do is said under its
    /// fields, all else by the list. A command that does not do is said on its own row, which 自定义命令 alone has.
    #[test]
    fn the_rows_of_the_actions_say_what_was_refused_and_offer_what_can_be_done() {
        STORED.with(|s| *s.borrow_mut() = ActionSettings::default());
        install(hooks());
        assert!(create(PageId::Engines));
        let offered = || {
            let groups = groups_shown();
            let buttons = |set: &Set| if let Set::List { buttons, .. } | Set::Buttons(buttons) = set { buttons.iter().filter(|b| b.enabled).map(|b| b.id).collect() } else { Vec::new() };
            (buttons(&groups[0].rows[0].set), buttons(&groups[1].rows[2].set))
        };
        assert_eq!(offered(), (vec![], vec![ids::ADD]));
        assert!(event(&Event::Select(ids::ENGINES, 0)));
        assert_eq!(offered(), (vec![ids::DOWN, ids::TOGGLE, ids::REMOVE], vec![ids::ADD, ids::SAVE]));
        assert!(event(&Event::Select(ids::ENGINES, 2)));
        assert_eq!(offered().0, [ids::UP, ids::TOGGLE, ids::REMOVE]);
        assert!(event(&Event::Typed(ids::ENGINE_TEMPLATE, "ftp://x".into())) && event(&Event::Click(ids::SAVE)));
        let said = || (groups_shown()[0].rows[0].warns.clone(), groups_shown()[1].warns.clone());
        assert!(said().0.is_empty() && said().1.contains("http://"), "{:?}", said());
        assert!(event(&Event::Click(ids::TOGGLE)));
        assert_eq!(said(), (String::new(), String::new()));
        install(MoreHooks { actions_apply: |_, now| Done::Refused { reason: "no".into(), now: now.clone() }, ..hooks() });
        assert!(create(PageId::Engines) && event(&Event::Click(ids::DEFAULTS)));
        assert_eq!((row_of(ids::DEFAULTS).warns.as_str(), said().0.as_str()), ("no", ""), "at the button that was pressed");
        install(hooks());

        assert!(create(PageId::ActionSettings));
        assert_eq!(groups_shown()[0].rows.len(), 3);
        assert!(event(&Event::Choose(ids::TERMINAL, 4)));
        assert!(!row_of(ids::COMMAND).warns.is_empty(), "nothing is saved before a command does");
        assert!(event(&Event::Choose(ids::TERMINAL, 2)));
        assert_eq!((groups_shown()[0].rows.len(), row_of(ids::TERMINAL).warns), (3, String::new()));
        for on in [false, true] {
            assert!(event(&Event::Click(ids::PINNED_BORDER)));
            assert_eq!((STORED.with(|s| s.borrow().pinned_border), row_of(ids::PINNED_BORDER).set == Set::Switch(on)), (on, true));
        }
        forget();
    }

    #[test]
    fn the_about_page_offers_what_the_update_can_do() {
        install(MoreHooks {
            about: || AboutNow { version: "1.2.3", licence: "MIT", notices: "a 1\n\ntext" },
            update_current: || UpdateNow { line: "已下载".into(), can_install: true, ..UpdateNow::default() },
            copy_diagnostics: || Ok("已复制".into()),
            ..hooks()
        });
        assert!(create(PageId::About));
        let program: Vec<Id> = groups_shown()[0].rows.iter().map(|r| r.id).collect();
        assert_eq!(program, [ids::VERSION, ids::LICENCE, ids::CHECK_UPDATE, ids::INSTALL_UPDATE]);
        assert!(row_of(ids::CHECK_UPDATE).off && row_of(ids::CHECK_UPDATE).detail == "已下载");
        assert!(event(&Event::Click(ids::COPY_DIAGNOSTICS)));
        assert!(row_of(ids::COPY_DIAGNOSTICS).detail.ends_with("\n已复制"));
        forget();
    }

    /// What the page asked of the records, with the report as it was handed over.
    type Asked = Vec<(CrashAct, String)>;

    thread_local! {
        /// Beside what was asked, the records the hook has.
        static CRASHES: RefCell<(Asked, Vec<Record>, Option<Crash>)> = const { RefCell::new((Vec::new(), Vec::new(), None)) };
    }

    /// REQ-456 ② and ③: the page says when there is no record; one opened shows the very text that is copied and handed
    /// over, and apart from it what is only for this computer.
    #[test]
    fn the_about_page_shows_a_crash_record_as_it_is_reported() {
        use ft_common::crash::{Fault, Place, Program};
        fn take(all: &mut Vec<Record>, new: Crash, turn: (u64, u64), now: u64) {
            ft_common::crash::take(all, new, turn, now);
        }
        install(MoreHooks {
            about: || AboutNow { version: "1.2.3", licence: "MIT", notices: "a 1\n\ntext" },
            crashes: || CrashesNow { notice: true, crashes: CRASHES.with(|c| c.borrow().1.iter().map(|r| CrashNow { record: r.clone(), when: format!("at {}", r.crash.at) }).collect()) },
            crash_act: |act, r| {
                CRASHES.with(|c| {
                    let mut c = c.borrow_mut();
                    c.0.push((act, r.report()));
                    if act == CrashAct::Delete {
                        c.1.retain(|k| k != r);
                        if let Some(again) = c.2.take() {
                            take(&mut c.1, again, (0, 0), 400);
                        }
                    }
                });
                Ok(if act == CrashAct::Delete { String::new() } else { "好了".into() })
            },
            feedback: || Ok("开了".into()),
            ..hooks()
        });
        assert!(create(PageId::About));
        assert_eq!(row_of(ids::NO_CRASHES).title, text::NO_CRASHES.s());
        let crash = |program, outcome, at| Crash {
            version: "0.19.0".into(),
            program,
            windows: [10, 0, 26100, 1],
            at,
            outcome,
            fault: Fault::Panic,
            place: Place::line("finaltools.exe", "app.rs", 7),
            calls: vec![Place::offset("secret-名.dll", 16)],
        };
        let quit = crash(Program::Main, Outcome::Ended, 100);
        assert!(open_crash(&quit) == ids::CRASH_NOTICE && row_of(ids::CRASH_NOTICE).detail.ends_with(text::CRASH_GONE.s()));
        CRASHES.with(|c| {
            let all = &mut c.borrow_mut().1;
            take(all, quit.clone(), (0, 0), 100);
            take(all, crash(Program::Main, Outcome::WentOn, 200), (0, 0), 200);
        });
        refresh();
        let id = |at: Id, what: Id| ids::CRASHES + ids::CRASH_IDS * at + what;
        assert!(groups_shown().iter().flat_map(|g| &g.rows).all(|r| r.id != ids::NO_CRASHES && r.id != id(1, ids::REPORT_TEXT)));
        // The line in the input window leads to the one it is about, though another is newer.
        assert_eq!(open_crash(&quit), id(1, 0));
        let Set::Box(shown, _) = row_of(id(1, ids::REPORT_TEXT)).set else { panic!("the report") };
        assert!(!shown.contains("secret-名") && !shown.contains("at 100"), "{shown}");
        let here = row_of(id(1, ids::HERE_ONLY)).detail;
        assert!(here.contains("secret-名.dll") && here.contains("at 100"), "{here}");
        assert!(row_of(id(1, ids::HAND_OVER)).detail.contains("GitHub"));
        for (button, act) in [(ids::COPY_REPORT, CrashAct::Copy), (ids::REPORT, CrashAct::Report)] {
            assert!(event(&Event::Click(id(1, button))));
            assert_eq!(CRASHES.with(|c| c.borrow_mut().0.pop()), Some((act, shown.clone())));
            assert!(row_of(id(1, ids::HAND_OVER)).detail.ends_with("\n好了"));
        }
        // A report that does not show is not handed over.
        assert!(!event(&Event::Click(id(0, ids::REPORT))) && CRASHES.with(|c| c.borrow().0.is_empty()));
        // A newer one comes before both: a press is still about the one it was made on.
        CRASHES.with(|c| take(&mut c.borrow_mut().1, crash(Program::Files, Outcome::Ended, 300), (0, 0), 300));
        refresh();
        assert!(event(&Event::Click(id(1, ids::REPORT))));
        assert_eq!(CRASHES.with(|c| c.borrow_mut().0.pop()), Some((CrashAct::Report, shown.clone())));
        assert!(event(&Event::Click(id(0, ids::DELETE))));
        assert!(CRASHES.with(|c| c.borrow().1.iter().map(|r| r.crash.at).eq([300, 100])));
        // What is gone is asked nothing more, and the opened one stays open.
        assert!(!event(&Event::Click(id(0, ids::DELETE))));
        assert!(matches!(row_of(id(1, ids::REPORT_TEXT)).set, Set::Box(text, _) if text == shown));
        assert!(event(&Event::Click(id(1, ids::VIEW))));
        assert!(groups_shown().iter().flat_map(|g| &g.rows).all(|r| r.id != id(1, ids::REPORT_TEXT)));
        // It came again: what a press was made on says something else by now, and the new text shows first.
        assert!(event(&Event::Click(id(1, ids::VIEW))));
        CRASHES.with(|c| take(&mut c.borrow_mut().1, crash(Program::Main, Outcome::Ended, 400), (0, 0), 400));
        refresh();
        for button in [ids::COPY_REPORT, ids::REPORT, ids::DELETE] {
            assert!(!event(&Event::Click(id(1, button))));
        }
        assert!(CRASHES.with(|c| c.borrow().0.len() == 1 && c.borrow().1.len() == 2));
        assert!(matches!(row_of(id(3, ids::REPORT_TEXT)).set, Set::Box(text, _) if text != shown));
        assert!(event(&Event::Click(id(3, ids::COPY_REPORT))) && CRASHES.with(|c| c.borrow_mut().0.pop()).is_some());
        assert!(event(&Event::Click(id(3, ids::DELETE))));
        CRASHES.with(|c| take(&mut c.borrow_mut().1, quit.clone(), (0, 0), 400));
        refresh();
        assert!(row_of(id(4, 0)).title.contains("at 100") && groups_shown().iter().flat_map(|g| &g.rows).all(|r| r.id != id(4, ids::REPORT_TEXT)));
        // The very same comes again as it is deleted: a second press on the first is not about it.
        CRASHES.with(|c| c.borrow_mut().2 = Some(quit.clone()));
        assert!(event(&Event::Click(id(4, ids::VIEW))) && event(&Event::Click(id(4, ids::DELETE))) && !event(&Event::Click(id(4, ids::DELETE))));
        assert!(groups_shown().iter().flat_map(|g| &g.rows).all(|r| r.id != id(5, ids::REPORT_TEXT)));
        assert!(event(&Event::Click(id(5, ids::DELETE))) && event(&Event::Click(id(2, ids::DELETE))));
        row_of(ids::NO_CRASHES);
        assert!(event(&Event::Click(ids::FEEDBACK)) && row_of(ids::FEEDBACK).detail.ends_with("\n开了"));
        forget();
    }
}
