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
use ft_prefs_core::actionfields::draft::{self, Draft};
use ft_prefs_core::actionfields::{self, ActionsEdit, RowOp, BRING_IN, TERMINALS};
use ft_prefs_core::clipfields::{self, ClipEdit, ClipField, TAKE_MODES};

use super::kit::{self, Event, FieldText, Id, Item};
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
    pub const CLIP_LINE: Id = 1232;
    // 动作
    pub const BRING_IN: Id = 1301;
    /// The switch of `actionfields::switches()[i]` is `SWITCH + i`.
    pub const SWITCH: Id = 1310;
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
    pub const COMMAND: Id = 1363;
    pub const COMMAND_REASON: Id = 1364;
    pub const ACTIONS_LINE: Id = 1365;
    // 数据
    pub const OPEN_DIR: Id = 1402;
    pub const CLEAR_USAGE: Id = 1405;
    pub const CLEAR_CLIPBOARD: Id = 1407;
    pub const CLEAR_LOG: Id = 1409;
    pub const VERBOSE: Id = 1410;
    pub const DATA_LINE: Id = 1411;
    // 04's PR 10: the backup's three buttons (REQ-433 to REQ-435).
    pub const EXPORT: Id = 1420;
    pub const IMPORT: Id = 1421;
    pub const RESTORE: Id = 1422;
    // 11's REQ-1138.
    pub const EXPORT_NOTES: Id = 1430;
    // 关于
    pub const COPY_DIAGNOSTICS: Id = 1505;
    pub const OPEN_LOG: Id = 1506;
    pub const ABOUT_LINE: Id = 1507;
    // PR B: the update's three buttons (the owner's decision 10 of 2026-12-18).
    pub const CHECK_UPDATE: Id = 1509;
    pub const INSTALL_UPDATE: Id = 1510;
    pub const OPEN_RELEASE: Id = 1511;
}

/// The texts of PR 9's pages.
pub mod text {
    use ft_common::lang::Text;

    pub const RECORD: Text = Text::new("记录剪贴板历史", "Record clipboard history");
    pub const HELD: Text = Text::new("保存的设置会移除已有的剪贴板历史，尚未生效：为免未经确认就移除，最大条数、保留天数与图片总量上限暂按原来的值运行，确认整理后才按保存的设置移除。", "The saved settings would remove existing clipboard history and are not in effect yet. So that nothing is removed without your confirmation, the maximum number of items, the days to keep and the total image limit stay at their earlier values until you confirm the cleanup.");
    pub const TIDY: Text = Text::new("按当前设置整理历史…", "Clean up history to match the settings…");
    pub const TAKE: Text = Text::new("默认取用动作", "Default action when choosing an item");
    pub const BRING_IN: Text = Text::new("带入时限", "Attach what was just copied");
    pub const SWITCHES: Text = Text::new("内置动作（关闭的动作不出现在结果里）", "Built-in actions (those turned off don't show in results)");
    pub const ENGINES: Text = Text::new("搜索引擎", "Search engines");
    pub const ENGINE_NAME: Text = Text::new("名称", "Name");
    pub const ENGINE_TEMPLATE: Text = Text::new("地址模板（{q} 代表搜索的文字）", "Address template ({q} stands for the text to search for)");
    pub const ADD: Text = Text::new("新增", "Add");
    pub const SAVE: Text = Text::new("保存修改", "Save changes");
    pub const REMOVE: Text = Text::new("删除", "Delete");
    pub const UP: Text = Text::new("上移", "Move up");
    pub const DOWN: Text = Text::new("下移", "Move down");
    pub const TOGGLE: Text = Text::new("启用/停用", "Enable/disable");
    pub const DEFAULTS: Text = Text::new("恢复默认列表…", "Restore default list…");
    pub const NO_ROW: Text = Text::new("请先在列表里选一个搜索引擎。", "Select a search engine in the list first.");
    pub const DRAFT_LOST: Text = Text::new("搜索引擎列表已在别处更改，无法确定刚才选中的是哪一项，请重新选择。", "The list of search engines was changed elsewhere, so it is not certain which one was selected. Select it again.");
    pub const TERMINAL: Text = Text::new("终端", "Terminal");
    pub const COMMAND: Text = Text::new("自定义终端命令（{path} 代表起始目录）", "Custom terminal command ({path} stands for the starting folder)");
    pub const DIR: Text = Text::new("数据目录", "Data folder");
    pub const OPEN_DIR: Text = Text::new("打开数据目录", "Open data folder");
    pub const CLEAR_USAGE: Text = Text::new("清空使用历史…", "Clear usage history…");
    pub const CLEAR_CLIPBOARD: Text = Text::new("清空剪贴板历史…", "Clear clipboard history…");
    pub const CLEAR_LOG: Text = Text::new("清空日志…", "Clear logs…");
    pub const EXPORT: Text = Text::new("导出备份…", "Export backup…");
    pub const IMPORT: Text = Text::new("导入备份…", "Import backup…");
    pub const RESTORE: Text = Text::new("恢复默认设置…", "Restore default settings…");
    pub const EXPORT_NOTES: Text = Text::new("导出全部笔记…", "Export all notes…");
    pub const EXPORTING_NOTES: Text = Text::new("正在导出笔记…", "Exporting notes…");
    pub const VERBOSE: Text = Text::new("详细日志", "Detailed log");
    pub const PRODUCT: &str = "FinalTools";
    pub const NOTICES: Text = Text::new("第三方组件许可声明", "Third-party license notices");
    pub const COPY_DIAGNOSTICS: Text = Text::new("复制诊断信息", "Copy diagnostics");
    pub const OPEN_LOG: Text = Text::new("打开日志文件夹", "Open log folder");
    pub const FILE_CHANGED: Text = Text::new("设置已被文件更改，请重试。", "The settings were changed by a file. Try again.");
    pub const NOT_SAVED: Text = Text::new("设置未保存。", "The setting was not saved.");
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
    /// An export of notes runs; `None` while they are being read, when none can begin.
    pub exporting_notes: Option<bool>,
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
        "FinalTools contains these {packages} third-party components, each under its own license. The full license texts follow the list, each after the components it applies to."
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
    /// The flow ran: the line to show, `None` when the person cancelled.
    Done(Option<String>),
}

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
    /// The clear after the app's confirm; the line to show, and whether anything was cleared.
    pub clear: fn(Clearing) -> (String, bool),
    /// 详细日志; the line to show when it was not saved.
    pub verbose: fn(bool) -> Option<String>,
    pub open: fn(Folder) -> String,
    /// 04's PR 10: the file dialog, the confirm (default 取消) and the flow; the line to show, `None` when cancelled;
    /// nothing while another flow is open.
    pub backup: fn(Backup) -> BackupLine,
    /// 11's REQ-1138, 导出全部: asks where to and begins; the line to show when nothing began, `None` when it did or the person
    /// did not want it. [`notes_exported`] is told how it ended.
    pub export_notes: fn() -> Option<String>,
    pub copy_diagnostics: fn() -> String,
    pub about: fn() -> AboutNow,
    /// PR B: the update's status and buttons, and one button pressed; each answers with what the page shows then.
    pub update_current: fn() -> UpdateNow,
    pub update_act: fn(UpdateAct) -> UpdateNow,
}

/// The page shown, with what it last took from the app.
#[derive(Clone)]
enum Shown {
    Clip(ClipNow),
    Actions(ActionSettings),
    Data(DataNow),
    About(AboutNow, UpdateNow),
}

struct Live {
    id: PageId,
    shown: Shown,
    /// The page's text fields, by id: a field with text the person typed since it was last committed or put back
    /// says so itself.
    fields: BTreeMap<Id, FieldText>,
    /// The reason and result lines, by id; one that says nothing is absent.
    lines: BTreeMap<Id, String>,
    /// 自定义命令 chosen on the page while the stored command does not pass 03's check: the choice shows with its
    /// field, and nothing is saved until a command passes (G1-3).
    custom_pending: bool,
    /// The engine row the name and template fields were filled from (G1-4, R3): what was typed on a row is saved onto
    /// that row or onto none ([`Draft`]).
    draft: Option<Draft>,
    /// The row selected in the engine list.
    engine_row: Option<usize>,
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
    matches!(id, PageId::Clipboard | PageId::Actions | PageId::ActionSettings | PageId::Data | PageId::About)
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
        PageId::Actions | PageId::ActionSettings => {
            let Some(now) = (h.actions_current)() else { return false };
            for f in [ids::ENGINE_NAME, ids::ENGINE_TEMPLATE, ids::COMMAND] {
                fields.insert(f, FieldText::new());
            }
            Shown::Actions(now)
        }
        PageId::Data => Shown::Data((h.data_current)()),
        PageId::About => Shown::About((h.about)(), (h.update_current)()),
        _ => return false,
    };
    LIVE.with(|l| *l.borrow_mut() = Some(Live { id, shown, fields, lines: BTreeMap::new(), custom_pending: false, draft: None, engine_row: None }));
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
            say(ids::ENGINE_REASON, text::DRAFT_LOST.s());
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

/// The values from the app changed (a hand edit, a save of another page): the page shows them, typed text kept.
pub fn refresh() {
    // Whatever page shows draws again: 常规's update switches follow the same state.
    super::dirty();
    let Some(h) = hooks() else { return };
    let Some(id) = with_live(|l| l.id) else { return };
    let shown = match id {
        PageId::Clipboard => (h.clip_current)().map(Shown::Clip),
        PageId::Actions | PageId::ActionSettings => (h.actions_current)().map(Shown::Actions),
        PageId::Data => Some(Shown::Data((h.data_current)())),
        // PR B: the update's state changed (a check came back, a download ended): the line and buttons follow.
        PageId::About => Some(Shown::About((h.about)(), (h.update_current)())),
        _ => None,
    };
    if let Some(s) = shown {
        let _ = with_live(|l| l.shown = s);
        show_all();
    }
}

/// What was said is in the language from before: it goes.
pub fn language_changed() {
    let _ = with_live(|l| l.lines.clear());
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
pub fn notes_exported(line: &str) -> bool {
    let shows = shows_data();
    if shows {
        say(ids::DATA_LINE, line);
    }
    shows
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
                clip_edit(ClipEdit::Number(field, n), base, Some(id));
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
        if let Done::Refused { reason, .. } = &done {
            REFUSED.with(|r| r.set(true));
            say(ids::COMMAND_REASON, reason);
        } else {
            say(ids::COMMAND_REASON, "");
        }
        let kept = !matches!(done, Done::Applied(_) | Done::Same(_));
        let now = done.now().clone();
        actions_done(done, None);
        if kept {
            // The field shows the stored command again beside the reason.
            set_field(ids::COMMAND, now.terminal.custom_command());
        }
    }
}

fn clip_edit(edit: ClipEdit, base: ClipSettings, field: Option<Id>) {
    let Some(h) = hooks() else { return };
    let done = (h.clip_apply)(edit, base);
    let line = match &done {
        Done::Stale(_) => text::FILE_CHANGED.to_string(),
        Done::Refused { reason, .. } => reason.clone(),
        _ => String::new(),
    };
    let now = *done.now();
    if field.is_some() && !matches!(done, Done::Applied(_) | Done::Same(_)) {
        REFUSED.with(|r| r.set(true));
    }
    say(field.map_or(ids::CLIP_LINE, |id| id + 1), &line);
    if !line.is_empty() {
        log(&format!("settings: 剪贴板历史 edit not applied: {line}"));
    }
    let _ = with_live(|l| l.shown = Shown::Clip(now));
    // The committed field shows the value as it stands: the stored one, in the form the page writes it.
    if let (Some(id), Some(f)) = (field, field.and_then(clip_field_of)) {
        set_field(id, &f.shown(&now.stored));
    }
    show_all();
}

fn actions_done(done: Done<ActionSettings>, reason_line: Option<Id>) {
    let line = match &done {
        Done::Stale(_) => text::FILE_CHANGED.to_string(),
        Done::Refused { reason, .. } if reason_line.is_some() => reason.clone(),
        _ => String::new(),
    };
    say(reason_line.unwrap_or(ids::ACTIONS_LINE), &line);
    if matches!(done, Done::Stale(_)) {
        say(ids::ACTIONS_LINE, text::FILE_CHANGED.s());
    }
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
                ids::RECORD if clicked => clip_edit(ClipEdit::Record(!base.record), base, None),
                ids::TIDY if clicked => clip_edit(ClipEdit::Tidy, base, None),
                ids::TAKE => {
                    if let Some((t, _)) = chosen.and_then(|r| TAKE_MODES.get(r)) {
                        if *t != base.default_take {
                            clip_edit(ClipEdit::DefaultTake(*t), base, None);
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
                        say(ids::ACTIONS_LINE, text::FILE_CHANGED.s());
                        show_all();
                        return None;
                    }
                    actionfields::row_edit(&base, from, RowOp::Place(to))
                }),
                ids::ENGINES => {
                    if let Some(r) = chosen.filter(|r| *r < base.engines.len()) {
                        load_draft(&base, r);
                        say(ids::ENGINE_REASON, "");
                    }
                    None
                }
                ids::ADD if clicked => Some(ActionsEdit::AddEngine { name: field_text(ids::ENGINE_NAME), template: template() }),
                // G1-4: 保存修改 replaces the row the draft came from, and only while the selection is that row.
                ids::SAVE if clicked && !draft_is_selected(&base, row) => {
                    say(ids::ENGINE_REASON, text::NO_ROW.s());
                    None
                }
                ids::SAVE | ids::REMOVE | ids::UP | ids::DOWN | ids::TOGGLE if clicked => match row {
                    None => {
                        say(ids::ENGINE_REASON, text::NO_ROW.s());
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
                            say(ids::ENGINE_REASON, text::NO_ROW.s());
                        }
                        edit
                    }
                },
                ids::DEFAULTS if clicked => Some(ActionsEdit::DefaultEngines),
                _ if clicked && (ids::SWITCH..ids::SWITCH + actionfields::switches().len() as Id).contains(&id) => {
                    let (b, _) = actionfields::switches()[(id - ids::SWITCH) as usize];
                    Some(ActionsEdit::Switch(b, !base.enabled(b)))
                }
                _ => None,
            };
            if let Some(edit) = edit {
                let engine_edit = matches!(
                    edit,
                    ActionsEdit::AddEngine { .. }
                        | ActionsEdit::SetEngine { .. }
                        | ActionsEdit::RemoveEngine { .. }
                        | ActionsEdit::MoveEngine { .. }
                        | ActionsEdit::PlaceEngine { .. }
                        | ActionsEdit::ToggleEngine { .. }
                        | ActionsEdit::DefaultEngines
                );
                let terminal_edit = matches!(edit, ActionsEdit::Terminal(_));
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
                let line = if engine_edit {
                    Some(ids::ENGINE_REASON)
                } else if terminal_edit {
                    Some(ids::COMMAND_REASON)
                } else {
                    None
                };
                if terminal_edit {
                    if let Done::Refused { reason, .. } = &done {
                        say(ids::ACTIONS_LINE, reason);
                    }
                }
                let after = done.now().clone();
                actions_done(done, line);
                if let Some(r) = follow {
                    load_draft(&after, r);
                }
                if lost {
                    say(ids::ENGINE_REASON, text::DRAFT_LOST.s());
                }
            }
        }
        Shown::Data(d) => {
            if !clicked {
                return false;
            }
            let line = match id {
                ids::OPEN_DIR => Some((h.open)(Folder::Data)),
                ids::EXPORT | ids::IMPORT | ids::RESTORE => {
                    let what = match id {
                        ids::EXPORT => Backup::Export,
                        ids::IMPORT => Backup::Import,
                        _ => Backup::Restore,
                    };
                    // L4: a click while another flow is open does nothing.
                    match (h.backup)(what) {
                        BackupLine::Done(line) => Some(line.unwrap_or_default()),
                        BackupLine::Busy => return true,
                    }
                }
                ids::CLEAR_USAGE | ids::CLEAR_CLIPBOARD | ids::CLEAR_LOG => {
                    let what = match id {
                        ids::CLEAR_USAGE => Clearing::Usage,
                        ids::CLEAR_CLIPBOARD => Clearing::Clipboard,
                        _ => Clearing::Log,
                    };
                    Some((h.clear)(what).0)
                }
                ids::VERBOSE => Some((h.verbose)(!d.verbose).unwrap_or_default()),
                ids::EXPORT_NOTES => Some((h.export_notes)().unwrap_or_default()),
                _ => None,
            };
            let Some(line) = line else { return false };
            // REQ-431: the readouts again after each act, the command data among them.
            let now = (h.data_current)();
            let _ = with_live(|l| {
                if matches!(l.shown, Shown::Data(_)) {
                    l.shown = Shown::Data(now);
                }
            });
            say(ids::DATA_LINE, &line);
        }
        Shown::About(about, _) => {
            if !clicked {
                return false;
            }
            match id {
                ids::COPY_DIAGNOSTICS => say(ids::ABOUT_LINE, &(h.copy_diagnostics)()),
                ids::OPEN_LOG => say(ids::ABOUT_LINE, &(h.open)(Folder::Log)),
                ids::CHECK_UPDATE | ids::INSTALL_UPDATE | ids::OPEN_RELEASE => {
                    let act = match id {
                        ids::CHECK_UPDATE => UpdateAct::Check,
                        ids::INSTALL_UPDATE => UpdateAct::Install,
                        _ => UpdateAct::OpenPage,
                    };
                    let update = (h.update_act)(act);
                    let _ = with_live(|l| {
                        if matches!(l.shown, Shown::About(..)) {
                            l.shown = Shown::About(about, update);
                        }
                    });
                }
                _ => return false,
            }
        }
    }
    true
}

pub fn items(out: &mut Vec<Item>) {
    LIVE.with(|l| {
        let l = l.borrow();
        let Some(l) = l.as_ref() else { return };
        let line = |id: Id| kit::warn(l.lines.get(&id).map_or("", String::as_str));
        let field = |id: Id| l.fields.get(&id).cloned().unwrap_or_default();
        match &l.shown {
            Shown::Clip(now) => {
                out.push(kit::switch(ids::RECORD, text::RECORD.s(), now.stored.record));
                if now.held {
                    out.push(kit::warn(text::HELD.s()));
                    out.push(kit::buttons([kit::button(ids::TIDY, text::TIDY.s())]));
                }
                out.push(Item::Gap);
                for f in ClipField::ALL {
                    let id = clip_field_id(f);
                    out.push(field(id).hinted(id, f.label(), &f.hint()));
                    out.push(line(id + 1));
                }
                out.push(Item::Gap);
                let rows: Vec<&str> = TAKE_MODES.iter().map(|(_, n)| n.s()).collect();
                out.push(kit::choice(ids::TAKE, text::TAKE.s(), &rows, TAKE_MODES.iter().position(|(t, _)| *t == now.stored.default_take)));
                out.push(line(ids::CLIP_LINE));
            }
            Shown::Actions(a) if l.id == PageId::ActionSettings => {
                let rows: Vec<&str> = BRING_IN.iter().map(|(_, n)| n.s()).collect();
                out.push(kit::choice(ids::BRING_IN, text::BRING_IN.s(), &rows, BRING_IN.iter().position(|(b, _)| *b == a.bring_in)));
                out.push(Item::Gap);
                let choice = if l.custom_pending { Terminal::Custom } else { a.terminal.choice() };
                let rows: Vec<&str> = TERMINALS.iter().map(|(_, n)| n.s()).collect();
                out.push(kit::choice(ids::TERMINAL, text::TERMINAL.s(), &rows, TERMINALS.iter().position(|(t, _)| *t == choice)));
                if choice == Terminal::Custom {
                    out.push(field(ids::COMMAND).wide(ids::COMMAND, text::COMMAND.s(), ""));
                    out.push(line(ids::COMMAND_REASON));
                }
                out.push(line(ids::ACTIONS_LINE));
            }
            Shown::Actions(a) => {
                out.push(kit::heading(text::SWITCHES.s()));
                for (i, (b, name)) in actionfields::switches().iter().enumerate() {
                    out.push(kit::switch(ids::SWITCH + i as Id, name, a.enabled(*b)));
                }
                out.push(Item::Gap);
                out.push(kit::heading(text::ENGINES.s()));
                out.push(kit::sortable_list(ids::ENGINES, a.engines.iter().map(|e| kit::Row::plain(actionfields::engine_row(e))).collect(), l.engine_row, 5, ""));
                out.push(kit::buttons([
                    kit::button(ids::UP, text::UP.s()),
                    kit::button(ids::DOWN, text::DOWN.s()),
                    kit::button(ids::TOGGLE, text::TOGGLE.s()),
                    kit::button(ids::REMOVE, text::REMOVE.s()),
                    kit::button(ids::DEFAULTS, text::DEFAULTS.s()),
                ]));
                out.push(field(ids::ENGINE_NAME).wide(ids::ENGINE_NAME, text::ENGINE_NAME.s(), ""));
                out.push(field(ids::ENGINE_TEMPLATE).wide(ids::ENGINE_TEMPLATE, text::ENGINE_TEMPLATE.s(), ""));
                out.push(kit::buttons([kit::button(ids::ADD, text::ADD.s()), kit::button(ids::SAVE, text::SAVE.s())]));
                out.push(line(ids::ENGINE_REASON));
                out.push(line(ids::ACTIONS_LINE));
            }
            Shown::Data(d) => {
                out.push(kit::heading(text::DIR.s()));
                out.push(kit::note(&d.dir));
                out.push(kit::buttons([kit::button(ids::OPEN_DIR, text::OPEN_DIR.s())]));
                out.push(Item::Gap);
                out.push(kit::text(&d.settings));
                out.push(kit::buttons([kit::button(ids::EXPORT, text::EXPORT.s()), kit::button(ids::IMPORT, text::IMPORT.s()), kit::button(ids::RESTORE, text::RESTORE.s())]));
                out.push(Item::Gap);
                out.push(kit::text(&d.usage));
                out.push(kit::buttons([kit::button(ids::CLEAR_USAGE, text::CLEAR_USAGE.s())]));
                out.push(Item::Gap);
                out.push(kit::text(&d.clipboard));
                out.push(kit::buttons([kit::button(ids::CLEAR_CLIPBOARD, text::CLEAR_CLIPBOARD.s())]));
                out.push(Item::Gap);
                out.push(kit::text(&d.notes));
                let export = if d.exporting_notes == Some(true) { text::EXPORTING_NOTES } else { text::EXPORT_NOTES };
                out.push(kit::buttons([kit::button_if(ids::EXPORT_NOTES, export.s(), d.exporting_notes == Some(false))]));
                out.push(Item::Gap);
                out.push(kit::text(&d.log));
                out.push(kit::buttons([kit::button(ids::CLEAR_LOG, text::CLEAR_LOG.s())]));
                out.push(kit::switch(ids::VERBOSE, text::VERBOSE.s(), d.verbose));
                out.push(line(ids::DATA_LINE));
            }
            Shown::About(about, update) => {
                out.push(kit::heading(text::PRODUCT));
                out.push(kit::note(&trf!("版本 {}", "Version {}", about.version)));
                out.push(kit::note(&trf!("许可证：{}", "License: {}", about.licence)));
                out.push(kit::note(ft_update_core::text::ABOUT_NOTE.s()));
                out.push(Item::Gap);
                out.push(kit::text(&update.line));
                let wanted = [
                    (ids::CHECK_UPDATE, ft_update_core::text::CHECK, update.can_check),
                    (ids::INSTALL_UPDATE, ft_update_core::text::INSTALL, update.can_install),
                    (ids::OPEN_RELEASE, ft_update_core::text::OPEN_PAGE, update.can_open),
                ];
                if wanted.iter().any(|(_, _, on)| *on) {
                    out.push(kit::buttons(wanted.iter().filter(|(_, _, on)| *on).map(|(id, label, _)| kit::button(*id, label))));
                }
                out.push(Item::Gap);
                out.push(kit::buttons([kit::button(ids::COPY_DIAGNOSTICS, text::COPY_DIAGNOSTICS.s()), kit::button(ids::OPEN_LOG, text::OPEN_LOG.s())]));
                out.push(line(ids::ABOUT_LINE));
                out.push(Item::Gap);
                out.push(kit::heading(text::NOTICES.s()));
                out.push(Item::Box { text: notices_text(about.notices), rows: 12 });
            }
        }
    });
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
        }
    }

    fn names() -> Vec<String> {
        STORED.with(|s| s.borrow().engines.iter().map(|e| e.name().to_string()).collect())
    }

    fn engines_shown() -> (Vec<String>, Option<usize>, bool) {
        let mut out = Vec::new();
        items(&mut out);
        out.into_iter()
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
        with_live(|l| l.lines.get(&ids::ACTIONS_LINE).cloned()).flatten()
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
            assert!(create(PageId::Actions));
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
                    assert!(create(PageId::Actions) && event(&Event::Select(ids::ENGINES, at)));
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
        assert!(create(PageId::Actions));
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
}
