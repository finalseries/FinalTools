//! PR 9's pages: 剪贴板历史 (02's settings, REQ-428, REQ-429), 动作 (03's settings, REQ-430), 数据 (REQ-431,
//! REQ-432, REQ-437) and 关于 (REQ-436). Each holds no value of its own: what it shows comes from the app through
//! [`MoreHooks`], and an edit goes back through them against the values the page showed, answered with the values as
//! they stand after it. Confirm steps (SAFE-404) are the app's: it asks before anything goes.
//!
//! The page's controls live in `LIVE`, a `RefCell` borrowed only for pure work, never across a call that can send a
//! message: what a call needs is copied out first.

use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;

use ft_actions_core::settings::ActionSettings;
use ft_actions_core::terminal::Terminal;
use ft_clip_core::settings::ClipSettings;
use ft_prefs_core::actionfields::draft::{self, Draft};
use ft_prefs_core::actionfields::{self, ActionsEdit, RowOp, BRING_IN, TERMINALS};
use ft_prefs_core::clipfields::{self, ClipEdit, ClipField, TAKE_MODES};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{ShowWindow, BN_CLICKED, BN_DOUBLECLICKED, EN_CHANGE, EN_KILLFOCUS, EN_MAXTEXT, LBN_SELCHANGE, MSG, SW_HIDE, SW_SHOWNA, WM_KEYDOWN};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetFocus, SetFocus, VK_ESCAPE, VK_RETURN};

use super::controls;
use super::form::{Form, Kind};
use super::launcher::Role;
use super::page::PageId;
use crate::util::log;

/// The controls' ids, which the desktop tests name.
pub mod ids {
    // 剪贴板历史
    pub const RECORD: u16 = 200;
    pub const HELD: u16 = 201;
    pub const TIDY: u16 = 202;
    /// The field of `ClipField::ALL[i]` is `CLIP_FIELD + 3 * i`; its label one less, its reason line one more.
    pub const CLIP_FIELD: u16 = 211;
    pub const TAKE: u16 = 231;
    pub const CLIP_LINE: u16 = 232;
    // 动作
    pub const BRING_IN: u16 = 301;
    /// The switch of `actionfields::switches()[i]` is `SWITCH + i`.
    pub const SWITCH: u16 = 310;
    pub const ENGINES: u16 = 341;
    pub const ENGINE_NAME: u16 = 343;
    pub const ENGINE_TEMPLATE: u16 = 345;
    pub const ENGINE_REASON: u16 = 346;
    pub const ADD: u16 = 350;
    pub const SAVE: u16 = 351;
    pub const REMOVE: u16 = 352;
    pub const UP: u16 = 353;
    pub const DOWN: u16 = 354;
    pub const TOGGLE: u16 = 355;
    pub const DEFAULTS: u16 = 356;
    pub const TERMINAL: u16 = 361;
    pub const COMMAND_LABEL: u16 = 362;
    pub const COMMAND: u16 = 363;
    pub const COMMAND_REASON: u16 = 364;
    pub const ACTIONS_LINE: u16 = 365;
    // 数据
    pub const DIR: u16 = 401;
    pub const OPEN_DIR: u16 = 402;
    pub const SETTINGS_DATA: u16 = 403;
    pub const USAGE: u16 = 404;
    pub const CLEAR_USAGE: u16 = 405;
    pub const CLIPBOARD: u16 = 406;
    pub const CLEAR_CLIPBOARD: u16 = 407;
    pub const LOG: u16 = 408;
    pub const CLEAR_LOG: u16 = 409;
    pub const VERBOSE: u16 = 410;
    pub const DATA_LINE: u16 = 411;
    // 04's PR 10: the backup's three buttons (REQ-433 to REQ-435).
    pub const EXPORT: u16 = 420;
    pub const IMPORT: u16 = 421;
    pub const RESTORE: u16 = 422;
    // 关于
    pub const VERSION: u16 = 501;
    pub const NOTICES: u16 = 504;
    pub const COPY_DIAGNOSTICS: u16 = 505;
    pub const OPEN_LOG: u16 = 506;
    pub const ABOUT_LINE: u16 = 507;
    // PR B: the update's status line and its three buttons (the owner's decision 10 of 2026-12-18).
    pub const UPDATE_LINE: u16 = 508;
    pub const CHECK_UPDATE: u16 = 509;
    pub const INSTALL_UPDATE: u16 = 510;
    pub const OPEN_RELEASE: u16 = 511;
    /// The note under the licence (it was `VERSION + 2`, which is also `NOTICES - 1`, the licence notices' label).
    pub const ABOUT_NOTE: u16 = 512;
}

/// The texts of PR 9's pages.
pub mod text {
    pub const RECORD: &str = "记录剪贴板历史";
    pub const HELD: &str = "保存的设置会移除已有的剪贴板历史，尚未生效：为免未经确认就移除，最大条数、保留天数与图片总量上限暂按原来的值运行，确认整理后才按保存的设置移除。";
    pub const TIDY: &str = "按当前设置整理历史…";
    pub const TAKE: &str = "默认取用动作";
    pub const BRING_IN: &str = "带入时限";
    pub const SWITCHES: &str = "内置动作（关闭的动作不出现在结果里）";
    pub const ENGINES: &str = "搜索引擎";
    pub const ENGINE_NAME: &str = "名称";
    pub const ENGINE_TEMPLATE: &str = "地址模板（{q} 代表搜索的文字）";
    pub const ADD: &str = "新增";
    pub const SAVE: &str = "保存修改";
    pub const REMOVE: &str = "删除";
    pub const UP: &str = "上移";
    pub const DOWN: &str = "下移";
    pub const TOGGLE: &str = "启用/停用";
    pub const DEFAULTS: &str = "恢复默认列表…";
    pub const NO_ROW: &str = "请先在列表里选一个搜索引擎。";
    pub const DRAFT_LOST: &str = "搜索引擎列表已在别处更改，无法确定刚才选中的是哪一项，请重新选择。";
    pub const TERMINAL: &str = "终端";
    pub const COMMAND: &str = "自定义终端命令（{path} 代表起始目录）";
    pub const DIR: &str = "数据目录";
    pub const OPEN_DIR: &str = "打开数据目录";
    pub const CLEAR_USAGE: &str = "清空使用历史…";
    pub const CLEAR_CLIPBOARD: &str = "清空剪贴板历史…";
    pub const CLEAR_LOG: &str = "清空日志…";
    pub const EXPORT: &str = "导出备份…";
    pub const IMPORT: &str = "导入备份…";
    pub const RESTORE: &str = "恢复默认设置…";
    pub const VERBOSE: &str = "详细日志";
    pub const PRODUCT: &str = "FinalTools";
    pub const NOTICES: &str = "第三方组件许可声明";
    pub const COPY_DIAGNOSTICS: &str = "复制诊断信息";
    pub const OPEN_LOG: &str = "打开日志文件夹";
    pub const FILE_CHANGED: &str = "设置已被文件更改，请重试。";
    pub const NOT_SAVED: &str = "设置未保存。";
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
    pub copy_diagnostics: fn() -> String,
    pub about: fn() -> AboutNow,
    /// PR B: the update's status and buttons, and one button pressed; each answers with what the page shows then.
    pub update_current: fn() -> UpdateNow,
    pub update_act: fn(UpdateAct) -> UpdateNow,
}

/// The page shown, with what it last took from the app.
enum Shown {
    Clip(ClipNow),
    Actions(ActionSettings),
    Data(DataNow),
    About,
}

struct Live {
    id: PageId,
    form: Form,
    shown: Shown,
    /// Fields with text the person typed since it was last committed or put back.
    typed: BTreeSet<u16>,
    /// Fields whose control cut an insertion.
    cut: BTreeSet<u16>,
    /// 自定义命令 chosen on the page while the stored command does not pass 03's check: the choice shows with its
    /// field, and nothing is saved until a command passes (G1-3).
    custom_pending: bool,
    /// The engine row the name and template fields were filled from (G1-4, R3): what was typed on a row is saved onto
    /// that row or onto none ([`Draft`]).
    draft: Option<Draft>,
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
    matches!(id, PageId::Clipboard | PageId::Actions | PageId::Data | PageId::About)
}

fn with_live<R>(f: impl FnOnce(&mut Live) -> R) -> Option<R> {
    LIVE.with(|l| l.borrow_mut().as_mut().map(f))
}

fn hwnd(id: u16) -> HWND {
    with_live(|l| l.form.hwnd(id)).unwrap_or_default()
}

fn clip_field_of(id: u16) -> Option<ClipField> {
    let i = id.checked_sub(ids::CLIP_FIELD)?;
    (i % 3 == 0).then(|| ClipField::ALL.get(usize::from(i / 3)).copied()).flatten()
}

fn clip_field_id(f: ClipField) -> u16 {
    ids::CLIP_FIELD + 3 * ClipField::ALL.iter().position(|x| *x == f).unwrap_or(0) as u16
}

/// Makes page `id` in `host`; false when a control could not be made or the app installed no hooks.
pub fn create(id: PageId, host: HWND) -> bool {
    let Some(h) = hooks() else { return false };
    let mut form = Form::default();
    let shown = match id {
        PageId::Clipboard => {
            let Some(now) = (h.clip_current)() else { return false };
            build_clip(&mut form, host);
            Shown::Clip(now)
        }
        PageId::Actions => {
            let Some(now) = (h.actions_current)() else { return false };
            build_actions(&mut form, host);
            Shown::Actions(now)
        }
        PageId::Data => {
            build_data(&mut form, host);
            Shown::Data((h.data_current)())
        }
        PageId::About => {
            build_about(&mut form, host, &(h.about)());
            Shown::About
        }
        _ => return false,
    };
    if !form.whole() {
        form.destroy();
        return false;
    }
    LIVE.with(|l| *l.borrow_mut() = Some(Live { id, form, shown, typed: BTreeSet::new(), cut: BTreeSet::new(), custom_pending: false, draft: None }));
    show_all();
    true
}

fn build_clip(f: &mut Form, host: HWND) {
    f.switch(host, ids::RECORD, text::RECORD);
    f.label(host, ids::HELD, text::HELD, Role::Warning, 3);
    f.button(host, ids::TIDY, text::TIDY, 180, false);
    for (i, field) in ClipField::ALL.iter().enumerate() {
        let id = ids::CLIP_FIELD + 3 * i as u16;
        f.gap();
        f.label(host, id - 1, field.label(), Role::Text, 1);
        f.field(host, id, Some(200));
        f.label(host, id + 1, "", Role::Warning, 3);
    }
    f.gap();
    f.label(host, ids::TAKE - 1, text::TAKE, Role::Text, 1);
    let rows: Vec<&str> = TAKE_MODES.iter().map(|(_, n)| *n).collect();
    f.choice(host, ids::TAKE, &rows, 200);
    f.label(host, ids::CLIP_LINE, "", Role::Warning, 2);
}

fn build_actions(f: &mut Form, host: HWND) {
    f.label(host, ids::BRING_IN - 1, text::BRING_IN, Role::Text, 1);
    let rows: Vec<&str> = BRING_IN.iter().map(|(_, n)| *n).collect();
    f.choice(host, ids::BRING_IN, &rows, 200);
    f.gap();
    f.label(host, ids::SWITCH - 1, text::SWITCHES, Role::Text, 1);
    for (i, (_, name)) in actionfields::switches().iter().enumerate() {
        f.switch(host, ids::SWITCH + i as u16, name);
    }
    f.gap();
    f.label(host, ids::ENGINES - 1, text::ENGINES, Role::Text, 1);
    f.list(host, ids::ENGINES, 5);
    f.label(host, ids::ENGINE_NAME - 1, text::ENGINE_NAME, Role::Text, 1);
    f.field(host, ids::ENGINE_NAME, None);
    f.label(host, ids::ENGINE_TEMPLATE - 1, text::ENGINE_TEMPLATE, Role::Text, 1);
    f.field(host, ids::ENGINE_TEMPLATE, None);
    f.label(host, ids::ENGINE_REASON, "", Role::Warning, 2);
    f.button(host, ids::ADD, text::ADD, 88, false);
    f.button(host, ids::SAVE, text::SAVE, 88, true);
    f.button(host, ids::REMOVE, text::REMOVE, 88, true);
    f.button(host, ids::UP, text::UP, 88, false);
    f.button(host, ids::DOWN, text::DOWN, 88, true);
    f.button(host, ids::TOGGLE, text::TOGGLE, 88, true);
    f.button(host, ids::DEFAULTS, text::DEFAULTS, 140, false);
    f.gap();
    f.label(host, ids::TERMINAL - 1, text::TERMINAL, Role::Text, 1);
    let rows: Vec<&str> = TERMINALS.iter().map(|(_, n)| *n).collect();
    f.choice(host, ids::TERMINAL, &rows, 200);
    f.label(host, ids::COMMAND_LABEL, text::COMMAND, Role::Text, 1);
    f.field(host, ids::COMMAND, None);
    f.label(host, ids::COMMAND_REASON, "", Role::Warning, 2);
    f.label(host, ids::ACTIONS_LINE, "", Role::Warning, 2);
}

fn build_data(f: &mut Form, host: HWND) {
    f.label(host, ids::DIR - 1, text::DIR, Role::Text, 1);
    f.label(host, ids::DIR, "", Role::Secondary, 2);
    f.button(host, ids::OPEN_DIR, text::OPEN_DIR, 120, false);
    f.gap();
    f.label(host, ids::SETTINGS_DATA, "", Role::Text, 3);
    f.button(host, ids::EXPORT, text::EXPORT, 120, false);
    f.button(host, ids::IMPORT, text::IMPORT, 120, true);
    f.button(host, ids::RESTORE, text::RESTORE, 140, true);
    f.gap();
    f.label(host, ids::USAGE, "", Role::Text, 2);
    f.button(host, ids::CLEAR_USAGE, text::CLEAR_USAGE, 140, false);
    f.gap();
    f.label(host, ids::CLIPBOARD, "", Role::Text, 3);
    f.button(host, ids::CLEAR_CLIPBOARD, text::CLEAR_CLIPBOARD, 140, false);
    f.gap();
    f.label(host, ids::LOG, "", Role::Text, 2);
    f.button(host, ids::CLEAR_LOG, text::CLEAR_LOG, 140, false);
    f.switch(host, ids::VERBOSE, text::VERBOSE);
    f.label(host, ids::DATA_LINE, "", Role::Warning, 2);
}

fn build_about(f: &mut Form, host: HWND, about: &AboutNow) {
    f.label(host, ids::VERSION - 1, text::PRODUCT, Role::Text, 1);
    f.label(host, ids::VERSION, &format!("版本 {}", about.version), Role::Secondary, 1);
    f.label(host, ids::VERSION + 1, &format!("许可证：{}", about.licence), Role::Secondary, 1);
    f.label(host, ids::ABOUT_NOTE, ft_update_core::text::ABOUT_NOTE, Role::Secondary, 2);
    f.gap();
    f.label(host, ids::NOTICES - 1, text::NOTICES, Role::Text, 1);
    // Five rows (nine before PR B): with the update block below, the page down to the first line of the message
    // under 复制诊断信息 and 打开日志文件 fits the window's size at open (layout::CLIENT_DIP) without scrolling; the box
    // scrolls its own text.
    f.text(host, ids::NOTICES, about.notices, 5);
    f.gap();
    // PR B's update block goes below the notices box, so the box stays the page's first control in the Tab order
    // and the visual order is the Tab order (the gate's K-431 Tabs from the page list onto it).
    f.label(host, ids::UPDATE_LINE, "", Role::Text, 2);
    f.button(host, ids::CHECK_UPDATE, ft_update_core::text::CHECK, 120, false);
    f.button(host, ids::INSTALL_UPDATE, ft_update_core::text::INSTALL, 120, true);
    f.button(host, ids::OPEN_RELEASE, ft_update_core::text::OPEN_PAGE, 140, true);
    f.gap();
    f.button(host, ids::COPY_DIAGNOSTICS, text::COPY_DIAGNOSTICS, 120, false);
    f.button(host, ids::OPEN_LOG, text::OPEN_LOG, 120, true);
    f.label(host, ids::ABOUT_LINE, "", Role::Warning, 2);
}

/// Every control shows the values the page last took, but a field with typed text.
fn show_all() {
    let Some((shown, typed)) = with_live(|l| {
        let shown = match &l.shown {
            Shown::Clip(n) => Shown::Clip(*n),
            Shown::Actions(a) => Shown::Actions(a.clone()),
            Shown::Data(d) => Shown::Data(d.clone()),
            Shown::About => Shown::About,
        };
        (shown, l.typed.clone())
    }) else {
        return;
    };
    match shown {
        Shown::Clip(now) => {
            controls::set_checked(hwnd(ids::RECORD), now.stored.record);
            for f in ClipField::ALL {
                let id = clip_field_id(f);
                if !typed.contains(&id) {
                    controls::set_own_text(hwnd(id), &f.shown(&now.stored));
                }
            }
            controls::select_row(hwnd(ids::TAKE), TAKE_MODES.iter().position(|(t, _)| *t == now.stored.default_take));
            let _ = with_live(|l| {
                l.form.show(ids::HELD, now.held);
                l.form.show(ids::TIDY, now.held);
            });
        }
        Shown::Actions(a) => {
            controls::select_row(hwnd(ids::BRING_IN), BRING_IN.iter().position(|(b, _)| *b == a.bring_in));
            for (i, (b, _)) in actionfields::switches().iter().enumerate() {
                controls::set_checked(hwnd(ids::SWITCH + i as u16), a.enabled(*b));
            }
            let list = hwnd(ids::ENGINES);
            controls::set_rows(list, &a.engines.iter().map(actionfields::engine_row).collect::<Vec<_>>());
            // G1-4: the selection is the draft's row; a list changed elsewhere that leaves it unclear selects nothing.
            let row = draft_row(&a);
            controls::select_row(list, row);
            let pending = with_live(|l| l.custom_pending).unwrap_or(false);
            let choice = if pending { Terminal::Custom } else { a.terminal.choice() };
            controls::select_row(hwnd(ids::TERMINAL), TERMINALS.iter().position(|(t, _)| *t == choice));
            if !typed.contains(&ids::COMMAND) {
                controls::set_own_text(hwnd(ids::COMMAND), a.terminal.custom_command());
            }
            let custom = choice == Terminal::Custom;
            let _ = with_live(|l| {
                l.form.show(ids::COMMAND_LABEL, custom);
                l.form.show(ids::COMMAND, custom);
                l.form.show(ids::COMMAND_REASON, custom);
            });
        }
        Shown::Data(d) => {
            controls::set_label(hwnd(ids::DIR), &d.dir);
            controls::set_label(hwnd(ids::SETTINGS_DATA), &d.settings);
            controls::set_label(hwnd(ids::USAGE), &d.usage);
            controls::set_label(hwnd(ids::CLIPBOARD), &d.clipboard);
            controls::set_label(hwnd(ids::LOG), &d.log);
            controls::set_checked(hwnd(ids::VERBOSE), d.verbose);
        }
        Shown::About => {
            if let Some(h) = hooks() {
                show_update(&(h.update_current)());
            }
        }
    }
    super::relayout();
}

/// PR B: the 关于 page's update line and buttons show `now`. The items are marked while the state is borrowed and the
/// windows shown or hidden after it: hiding the focused button moves the focus, which comes back here through the
/// window's notifications. A hidden button's focus goes to the first button still shown, 复制诊断信息 if none.
fn show_update(now: &UpdateNow) {
    controls::set_label(hwnd(ids::UPDATE_LINE), &now.line);
    let wanted = [(ids::CHECK_UPDATE, now.can_check), (ids::INSTALL_UPDATE, now.can_install), (ids::OPEN_RELEASE, now.can_open)];
    let changes: Vec<(HWND, bool)> = with_live(|l| {
        wanted
            .iter()
            .filter_map(|(id, on)| {
                let i = l.form.items.iter_mut().find(|i| i.id == *id)?;
                if i.hidden != *on {
                    return None;
                }
                i.hidden = !on;
                Some((i.hwnd, *on))
            })
            .collect()
    })
    .unwrap_or_default();
    // SAFETY: plain queries and calls on our own controls.
    unsafe {
        let focus = GetFocus();
        for (h, on) in &changes {
            let _ = ShowWindow(*h, if *on { SW_SHOWNA } else { SW_HIDE });
        }
        if changes.iter().any(|(h, on)| !on && *h == focus) {
            let next = wanted.iter().find(|(_, on)| *on).map(|(id, _)| hwnd(*id)).unwrap_or_else(|| hwnd(ids::COPY_DIAGNOSTICS));
            let _ = SetFocus(Some(next));
        }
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
            say(ids::ENGINE_REASON, text::DRAFT_LOST);
            None
        }
    }
}

fn clear_draft() {
    let _ = with_live(|l| l.draft = None);
    controls::set_own_text(hwnd(ids::ENGINE_NAME), "");
    controls::set_own_text(hwnd(ids::ENGINE_TEMPLATE), "");
}

/// Whether row `row` of `a` is the draft's: 保存修改 replaces only that row.
fn draft_is_selected(a: &ActionSettings, row: Option<usize>) -> bool {
    row.is_some() && draft_row(a) == row
}

/// Row `r` of `a`'s engines selected, its fields filled, the draft its.
fn load_draft(a: &ActionSettings, r: usize) {
    let Some(e) = a.engines.get(r) else { return };
    controls::select_row(hwnd(ids::ENGINES), Some(r));
    controls::set_own_text(hwnd(ids::ENGINE_NAME), e.name());
    controls::set_own_text(hwnd(ids::ENGINE_TEMPLATE), e.template.as_str());
    let _ = with_live(|l| l.draft = Draft::of(draft::rows(a), r));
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

fn say(id: u16, line: &str) {
    controls::set_label(hwnd(id), line);
}

/// The values from the app changed (a hand edit, a save of another page): the page shows them, typed text kept.
pub fn refresh() {
    let Some(h) = hooks() else { return };
    let Some(id) = with_live(|l| l.id) else { return };
    let shown = match id {
        PageId::Clipboard => (h.clip_current)().map(Shown::Clip),
        PageId::Actions => (h.actions_current)().map(Shown::Actions),
        PageId::Data => Some(Shown::Data((h.data_current)())),
        // PR B: the update's state changed (a check came back, a download ended): the line and buttons follow.
        PageId::About => Some(Shown::About),
        _ => None,
    };
    if let Some(s) = shown {
        let _ = with_live(|l| l.shown = s);
        show_all();
    }
}

/// Destroys the page's controls.
pub fn destroy() {
    if let Some(live) = LIVE.with(|l| l.borrow_mut().take()) {
        live.form.destroy();
    }
}

/// The settings window is gone (`WM_NCDESTROY`): its children went with it, so the page's state is dropped without
/// touching a control, and nothing after this finds a handle of it (G2-3).
pub fn forget() {
    let _ = LIVE.with(|l| l.borrow_mut().take());
}

pub fn form_of<R>(f: impl FnOnce(&Form) -> R) -> Option<R> {
    LIVE.with(|l| l.borrow().as_ref().map(|l| f(&l.form)))
}

pub fn is_button(h: HWND) -> bool {
    form_of(|f| f.item_of(h).is_some_and(|i| i.kind == Kind::Button)).unwrap_or(false)
}

/// The window's keys on these pages: Enter in a field commits it, Esc puts back its value; Enter on a button clicks
/// it. True when taken.
pub fn pre_translate(msg: &MSG) -> bool {
    if msg.message != WM_KEYDOWN {
        return false;
    }
    let vk = msg.wParam.0 as u16;
    let Some(item) = form_of(|f| f.item_of(msg.hwnd).copied()).flatten() else { return false };
    match (item.kind, vk) {
        (Kind::Field, v) if v == VK_RETURN.0 => {
            if matches!(item.id, ids::ENGINE_NAME | ids::ENGINE_TEMPLATE) {
                return true;
            }
            commit(item.id);
            true
        }
        (Kind::Field, v) if v == VK_ESCAPE.0 => {
            put_back(item.id);
            true
        }
        (Kind::Button, v) if v == VK_RETURN.0 => {
            command(item.id, BN_CLICKED);
            true
        }
        _ => false,
    }
}

/// Puts the value in effect back in field `id`, its typed text and reason gone.
fn put_back(id: u16) {
    let _ = with_live(|l| {
        l.typed.remove(&id);
        l.cut.remove(&id);
    });
    if clip_field_of(id).is_some() {
        say(id + 1, "");
    }
    if id == ids::COMMAND {
        say(ids::COMMAND_REASON, "");
    }
    show_all();
}

/// Commits every field with typed text (a page switch, a close, a posted commit after a focus loss). False when one
/// was refused and its reason shows.
pub fn commit_typed() -> bool {
    REFUSED.with(|r| r.set(false));
    let typed: Vec<u16> = with_live(|l| l.typed.iter().copied().collect()).unwrap_or_default();
    for id in typed {
        // The engine fields are a draft for 新增 and 保存修改, not a value: nothing commits them.
        if !matches!(id, ids::ENGINE_NAME | ids::ENGINE_TEMPLATE) {
            commit(id);
        }
    }
    !REFUSED.with(|r| r.get())
}

/// The posted commit after the focus left a field: every field with typed text but the one with the focus now and
/// the engine draft. A refusal shows its reason and blocks nothing.
pub fn commit_left() {
    // SAFETY: a plain query.
    let focus = unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetFocus() };
    let typed: Vec<u16> = with_live(|l| l.typed.iter().copied().filter(|id| l.form.hwnd(*id) != focus).collect()).unwrap_or_default();
    for id in typed {
        if !matches!(id, ids::ENGINE_NAME | ids::ENGINE_TEMPLATE) {
            commit(id);
        }
    }
}

/// Commits field `id` if the person typed in it.
fn commit(id: u16) {
    let Some(h) = hooks() else { return };
    let Some((typed, cut)) = with_live(|l| (l.typed.remove(&id), l.cut.remove(&id))) else { return };
    if !typed {
        return;
    }
    let text = crate::dialogs::text_of(hwnd(id));
    if let Some(field) = clip_field_of(id) {
        let Some(base) = with_live(|l| if let Shown::Clip(n) = &l.shown { Some(n.stored) } else { None }).flatten() else { return };
        let parsed = if cut { Err(clipfields::BadNumber::OutOfRange) } else { clipfields::parse(field, &text) };
        match parsed {
            Err(why) => {
                REFUSED.with(|r| r.set(true));
                say(id + 1, &clipfields::refusal_text(field, &text, why));
                show_all();
                super::scroll_into_view(&[hwnd(id), hwnd(id + 1)]);
            }
            Ok(n) if n == field.value(&base) => {
                say(id + 1, "");
                show_all();
            }
            Ok(n) => {
                say(id + 1, "");
                clip_edit(ClipEdit::Number(field, n), base, Some(id));
            }
        }
        return;
    }
    if id == ids::COMMAND {
        let Some(base) = with_live(|l| if let Shown::Actions(a) = &l.shown { Some(a.clone()) } else { None }).flatten() else { return };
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
            super::scroll_into_view(&[hwnd(ids::COMMAND), hwnd(ids::COMMAND_REASON)]);
        } else {
            say(ids::COMMAND_REASON, "");
        }
        actions_done(done, None);
    }
}

fn clip_edit(edit: ClipEdit, base: ClipSettings, field: Option<u16>) {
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
    if let Some(id) = field {
        say(id + 1, &line);
    } else {
        say(ids::CLIP_LINE, &line);
    }
    if !line.is_empty() {
        log(&format!("settings: 剪贴板历史 edit not applied: {line}"));
    }
    let _ = with_live(|l| l.shown = Shown::Clip(now));
    show_all();
}

fn actions_done(done: Done<ActionSettings>, reason_line: Option<u16>) {
    let line = match &done {
        Done::Stale(_) => text::FILE_CHANGED.to_string(),
        Done::Refused { reason, .. } if reason_line.is_some() => reason.clone(),
        _ => String::new(),
    };
    say(reason_line.unwrap_or(ids::ACTIONS_LINE), &line);
    if matches!(done, Done::Stale(_)) {
        say(ids::ACTIONS_LINE, text::FILE_CHANGED);
    }
    let now = done.now().clone();
    let _ = with_live(|l| l.shown = Shown::Actions(now));
    show_all();
}

/// A control's notification on these pages. True when taken.
pub fn command(id: u16, code: u32) -> bool {
    let Some(h) = hooks() else { return false };
    let Some((page, kind)) = with_live(|l| (l.id, l.form.items.iter().find(|i| i.id == id).map(|i| i.kind))).flatten_pair() else { return false };
    match (kind, code) {
        (Kind::Field, EN_CHANGE) => {
            let _ = with_live(|l| l.typed.insert(id));
            return true;
        }
        (Kind::Field, EN_MAXTEXT) => {
            let _ = with_live(|l| l.cut.insert(id));
            return true;
        }
        (Kind::Field, EN_KILLFOCUS) => {
            if with_live(|l| l.typed.contains(&id)).unwrap_or(false) && !matches!(id, ids::ENGINE_NAME | ids::ENGINE_TEMPLATE) {
                super::post_commit_now();
            }
            return true;
        }
        (Kind::Field, _) => return true,
        _ => {}
    }
    let clicked = matches!(code, BN_CLICKED | BN_DOUBLECLICKED);
    let selected = code == LBN_SELCHANGE;
    match page {
        PageId::Clipboard => {
            let Some(base) = with_live(|l| if let Shown::Clip(n) = &l.shown { Some(n.stored) } else { None }).flatten() else { return true };
            match id {
                ids::RECORD if clicked => clip_edit(ClipEdit::Record(!controls::checked(hwnd(id))), base, None),
                ids::TIDY if clicked => clip_edit(ClipEdit::Tidy, base, None),
                ids::TAKE if selected => {
                    if let Some((t, _)) = controls::selected_row(hwnd(id)).and_then(|r| TAKE_MODES.get(r)) {
                        if *t != base.default_take {
                            clip_edit(ClipEdit::DefaultTake(*t), base, None);
                        }
                    }
                }
                _ => {}
            }
        }
        PageId::Actions => {
            // S3: every pending commit of the page first (a typed 自定义终端命令, as a list edit commits typed text on
            // the other pages), so the edit is built on the values as they stand after it. The 带入时限 asked for is
            // read before that commit, whose redraw shows the stored choice again in the list.
            let bring_in = (selected && id == ids::BRING_IN).then(|| controls::selected_row(hwnd(id)).and_then(|r| BRING_IN.get(r)).map(|(b, _)| *b)).flatten();
            if (clicked || (selected && id == ids::BRING_IN)) && with_live(|l| l.typed.contains(&ids::COMMAND)).unwrap_or(false) {
                commit(ids::COMMAND);
            }
            let Some(base) = with_live(|l| if let Shown::Actions(a) = &l.shown { Some(a.clone()) } else { None }).flatten() else { return true };
            let row = controls::selected_row(hwnd(ids::ENGINES));
            let name = || crate::dialogs::text_of(hwnd(ids::ENGINE_NAME));
            let template = || crate::dialogs::text_of(hwnd(ids::ENGINE_TEMPLATE));
            let edit = match id {
                ids::BRING_IN if selected => bring_in.filter(|b| *b != base.bring_in).map(ActionsEdit::BringIn),
                ids::TERMINAL if selected => match controls::selected_row(hwnd(id)).and_then(|r| TERMINALS.get(r)).map(|(t, _)| *t) {
                    // G1-3: 自定义命令 with a stored command that does not pass: a pending choice with its field,
                    // saved once a command passes.
                    Some(Terminal::Custom) if base.terminal.choice() != Terminal::Custom => {
                        match actionfields::apply(&base, &ActionsEdit::Terminal(Terminal::Custom)) {
                            Ok(_) => Some(ActionsEdit::Terminal(Terminal::Custom)),
                            Err(r) => {
                                let _ = with_live(|l| l.custom_pending = true);
                                show_all();
                                say(ids::COMMAND_REASON, &r.text());
                                super::scroll_into_view(&[hwnd(ids::COMMAND), hwnd(ids::COMMAND_REASON)]);
                                None
                            }
                        }
                    }
                    Some(t) => {
                        if with_live(|l| std::mem::take(&mut l.custom_pending)).unwrap_or(false) {
                            say(ids::COMMAND_REASON, "");
                            show_all();
                        }
                        Some(t).filter(|t| *t != base.terminal.choice()).map(ActionsEdit::Terminal)
                    }
                    None => None,
                },
                ids::ENGINES if selected => {
                    if let Some(r) = row.filter(|r| *r < base.engines.len()) {
                        load_draft(&base, r);
                        say(ids::ENGINE_REASON, "");
                    }
                    None
                }
                ids::ADD if clicked => Some(ActionsEdit::AddEngine { name: name(), template: template() }),
                // G1-4: 保存修改 replaces the row the draft came from, and only while the selection is that row.
                ids::SAVE if clicked && !draft_is_selected(&base, row) => {
                    say(ids::ENGINE_REASON, text::NO_ROW);
                    None
                }
                ids::SAVE | ids::REMOVE | ids::UP | ids::DOWN | ids::TOGGLE if clicked => match row {
                    None => {
                        say(ids::ENGINE_REASON, text::NO_ROW);
                        None
                    }
                    Some(index) => {
                        // S3: the edit carries the row it was built from; the hub refuses it as stale otherwise.
                        let op = match id {
                            ids::SAVE => RowOp::Save { name: name(), template: template() },
                            ids::REMOVE => RowOp::Remove,
                            ids::UP => RowOp::Up,
                            ids::DOWN => RowOp::Down,
                            _ => RowOp::Toggle,
                        };
                        let edit = actionfields::row_edit(&base, index, op);
                        if edit.is_none() {
                            say(ids::ENGINE_REASON, text::NO_ROW);
                        }
                        edit
                    }
                },
                ids::DEFAULTS if clicked => Some(ActionsEdit::DefaultEngines),
                _ if clicked && (ids::SWITCH..ids::SWITCH + actionfields::switches().len() as u16).contains(&id) => {
                    let (b, _) = actionfields::switches()[usize::from(id - ids::SWITCH)];
                    Some(ActionsEdit::Switch(b, !controls::checked(hwnd(id))))
                }
                _ => None,
            };
            if let Some(edit) = edit {
                let engine_edit = matches!(
                    edit,
                    ActionsEdit::AddEngine { .. } | ActionsEdit::SetEngine { .. } | ActionsEdit::RemoveEngine { .. } | ActionsEdit::MoveEngine { .. } | ActionsEdit::ToggleEngine { .. } | ActionsEdit::DefaultEngines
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
                let line = if engine_edit { Some(ids::ENGINE_REASON) } else if terminal_edit { Some(ids::COMMAND_REASON) } else { None };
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
                    say(ids::ENGINE_REASON, text::DRAFT_LOST);
                }
            }
        }
        PageId::Data => match id {
            ids::OPEN_DIR if clicked => say(ids::DATA_LINE, &(h.open)(Folder::Data)),
            ids::EXPORT | ids::IMPORT | ids::RESTORE if clicked => {
                let what = match id {
                    ids::EXPORT => Backup::Export,
                    ids::IMPORT => Backup::Import,
                    _ => Backup::Restore,
                };
                // L4: a click while another flow is open does nothing.
                if let BackupLine::Done(line) = (h.backup)(what) {
                    // REQ-431: the readouts again, the command data among them.
                    let now = (h.data_current)();
                    let _ = with_live(|l| l.shown = Shown::Data(now));
                    show_all();
                    say(ids::DATA_LINE, line.as_deref().unwrap_or(""));
                }
            }
            ids::CLEAR_USAGE | ids::CLEAR_CLIPBOARD | ids::CLEAR_LOG if clicked => {
                let what = match id {
                    ids::CLEAR_USAGE => Clearing::Usage,
                    ids::CLEAR_CLIPBOARD => Clearing::Clipboard,
                    _ => Clearing::Log,
                };
                let (line, _) = (h.clear)(what);
                // REQ-431: the readouts again after each clear.
                let now = (h.data_current)();
                let _ = with_live(|l| l.shown = Shown::Data(now));
                show_all();
                say(ids::DATA_LINE, &line);
            }
            ids::VERBOSE if clicked => {
                let refused = (h.verbose)(!controls::checked(hwnd(id)));
                let now = (h.data_current)();
                let _ = with_live(|l| l.shown = Shown::Data(now));
                show_all();
                say(ids::DATA_LINE, refused.as_deref().unwrap_or(""));
            }
            _ => {}
        },
        PageId::About => match id {
            ids::COPY_DIAGNOSTICS if clicked => say(ids::ABOUT_LINE, &(h.copy_diagnostics)()),
            ids::OPEN_LOG if clicked => say(ids::ABOUT_LINE, &(h.open)(Folder::Log)),
            ids::CHECK_UPDATE | ids::INSTALL_UPDATE | ids::OPEN_RELEASE if clicked => {
                let act = match id {
                    ids::CHECK_UPDATE => UpdateAct::Check,
                    ids::INSTALL_UPDATE => UpdateAct::Install,
                    _ => UpdateAct::OpenPage,
                };
                show_update(&(h.update_act)(act));
                super::relayout();
            }
            _ => {}
        },
        _ => {}
    }
    true
}

trait FlattenPair<A, B> {
    fn flatten_pair(self) -> Option<(A, B)>;
}

impl<A, B> FlattenPair<A, B> for Option<(A, Option<B>)> {
    fn flatten_pair(self) -> Option<(A, B)> {
        match self {
            Some((a, Some(b))) => Some((a, b)),
            _ => None,
        }
    }
}

/// Test builds only: what the page shows, one line per control: `settings_form_<id>\t<value>`, the value a label's
/// text, a field's text, a switch's `on` or `off`, a list's selected row (`-1` for none) and its row count, or
/// `hidden`. The focus is named in `settings_focus` ([`focus_name`]).
#[cfg(feature = "desktop-tests")]
pub fn test_lines() -> String {
    let esc = |v: &str| v.replace('\\', "\\\\").replace('\t', "\\t").replace('\n', "\\n").replace('\r', "\\r");
    let Some(items) = form_of(|f| f.items.clone()) else { return String::new() };
    let mut out = String::new();
    for i in &items {
        let value = if i.hidden {
            "hidden".to_string()
        } else {
            match i.kind {
                Kind::Label => esc(&controls::label_text(i.hwnd)),
                Kind::Field => esc(&crate::dialogs::text_of(i.hwnd)),
                Kind::Switch => (if controls::checked(i.hwnd) { "on" } else { "off" }).to_string(),
                Kind::Choice | Kind::List => {
                    format!("{}\t{}", controls::selected_row(i.hwnd).map_or(-1, |r| r as i64), controls::row_count(i.hwnd))
                }
                Kind::Button | Kind::Text => continue,
            }
        };
        out.push_str(&format!("settings_form_{}\t{value}\n", i.id));
    }
    out
}

/// Test builds only: the name `settings_focus` gives a control of these pages: `notices` for the 关于 page's text
/// box, `form:<id>` for the others.
#[cfg(feature = "desktop-tests")]
pub fn focus_name(focus: HWND) -> Option<&'static str> {
    let id = form_of(|f| f.item_of(focus).map(|i| i.id)).flatten()?;
    if id == ids::NOTICES {
        return Some("notices");
    }
    thread_local! {
        /// Each name made once and kept: the ids are a few dozen constants.
        static NAMES: RefCell<std::collections::BTreeMap<u16, &'static str>> = const { RefCell::new(std::collections::BTreeMap::new()) };
    }
    Some(NAMES.with(|n| *n.borrow_mut().entry(id).or_insert_with(|| Box::leak(format!("form:{id}").into_boxed_str()))))
}

/// Test builds only: one control acted on as a person would, without key messages. `action` 0 clicks button or
/// switch `id`; 1 puts `text` in field `id` as typed and commits it; 2 selects row `row` of list `id`; 3 puts
/// `text` in field `id` as typed, uncommitted; 4 gives control `id` the keyboard focus. Posted by the tests, since a
/// confirm step may open.
#[cfg(feature = "desktop-tests")]
pub fn test_act(id: u16, action: u8, row: usize, text: &str) -> bool {
    let h = hwnd(id);
    if h.is_invalid() {
        return false;
    }
    match action {
        0 => {
            command(id, BN_CLICKED);
        }
        1 | 3 => {
            controls::set_own_text(h, text);
            let _ = with_live(|l| l.typed.insert(id));
            if action == 1 {
                commit(id);
            }
        }
        2 => {
            controls::select_row(h, Some(row));
            command(id, LBN_SELCHANGE);
        }
        4 => {
            // SAFETY: a control of this thread's own window.
            let _ = unsafe { windows::Win32::UI::Input::KeyboardAndMouse::SetFocus(Some(h)) };
        }
        _ => return false,
    }
    true
}
