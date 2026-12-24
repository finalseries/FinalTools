//! The 插件 function's two pages: 商店 (search, and a row for each plug-in that opens in place) and 已安装 (enable
//! or disable, update, remove, the trigger keywords). As every page, these hold no value of their own: what they
//! show comes from the app through [`PluginsHooks`] ([`PluginsNow`]), and what the person does goes back as a
//! [`PluginsAct`], answered with the values as they stand after it. A network step the app starts (the index, a
//! package) reports later through [`super::plugins_changed`], and the page reads the values again.
//!
//! The page's own state is what the person has in hand here: the search text, the row of 商店 that is open, the
//! selected row of 已安装, the keywords typed and not saved, a removal waiting for its confirm (an inline row whose 取消
//! gets the keyboard, SAFE-404), and an update waiting for its confirm. Before every install and update stand the source
//! and what a plug-in can do ([`text::TRUST`]), and whether it runs all the time. On 商店 they are on the open row, and
//! 安装 at the end of a closed one opens it: nothing is fetched before the button under them is pressed. On 已安装 they
//! stand over 更新, and an update that starts to run all the time asks again.
//!
//! What a step is doing, and what it came to, 商店 says on the row of the plug-in it is for; while that row is not among
//! those shown, over the rows. What is wrong whatever the plug-in ([`PluginsNow::alerts`]) stands at the top.
//!
//! A plug-in whose folder is there and does not load stands apart ([`BrokenNow`]): it has no version (so the store
//! never offers it an update), nothing to enable and no keywords; its row says why it does not load, and it offers
//! 重新安装 (the index's version, shown as for a first install) when the index lists one this build
//! runs, and 移除 always. One made for an earlier FinalTools is not broken: it says 需要更新插件 and offers 更新. One
//! whose folder was put there by hand is not started until 允许运行 was pressed. Every button that is enabled acts: one
//! that cannot act is not enabled.

use std::cell::RefCell;

use ft_plugin_core::version::Version;
use ft_plugin_store::catalog::{self, Standing};
use ft_plugin_store::index::Entry;
use ft_plugin_store::record::{check_keywords, join_keywords, parse_keywords};
use ft_plugin_store::text;

use super::kit::{self, End, Event, FieldText, Id, Item, Offer, Row};
use super::page::PageId;

/// The switch of the built-in screenshot helper.
pub const SHOT_SWITCH: &str = "截图与贴图（内置）";

/// The controls' ids.
pub mod ids {
    use super::Id;
    pub const SEARCH: Id = 1601;
    pub const STORE_LIST: Id = 1602;
    pub const REFRESH: Id = 1603;
    /// 确认安装, 确认更新 or 确认重新安装, on the open row.
    pub const INSTALL: Id = 1604;
    /// 取消 or 收起, on the open row.
    pub const CLOSE: Id = 1605;
    pub const MANAGE: Id = 1606;
    pub const CLEAR_SEARCH: Id = 1607;
    pub const RETRY: Id = 1608;
    pub const INSTALLED_LIST: Id = 1611;
    pub const CHECK_UPDATES: Id = 1612;
    pub const ENABLE: Id = 1613;
    pub const UPDATE: Id = 1614;
    pub const REMOVE: Id = 1615;
    pub const CONFIRM_REMOVE: Id = 1616;
    pub const CANCEL_REMOVE: Id = 1617;
    pub const KEYWORDS: Id = 1618;
    pub const SAVE_KEYWORDS: Id = 1619;
    pub const DEFAULT_KEYWORDS: Id = 1620;
    pub const CONFIRM_UPDATE: Id = 1621;
    pub const CANCEL_UPDATE: Id = 1622;
    pub const REINSTALL: Id = 1623;
    pub const SHOT: Id = 1624;
    pub const RESUME_SHOT: Id = 1625;
    pub const ALLOW: Id = 1626;
    pub const STAYS: Id = 1627;
    pub const END: Id = 1628;
}

/// The index as the app holds it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IndexNow {
    /// Never fetched in this run.
    NotFetched,
    Fetching,
    /// The list in hand; `refresh_failed` is the line of the last fetch when it failed after this list came.
    Ready { entries: Vec<Entry>, age_secs: u64, refresh_failed: Option<String> },
    /// The line that says why.
    Failed(String),
}

/// One installed plug-in as the 已安装 page shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstalledNow {
    pub id: String,
    pub name: String,
    pub version: Version,
    pub author: String,
    pub description: String,
    /// The keywords in effect: the person's, else the manifest's.
    pub keywords: Vec<String>,
    /// The person chose keywords of their own.
    pub custom_keywords: bool,
    /// Whether it is on; `None` when the list of plug-ins turned off could not be read (状态未知: shown neither on nor
    /// off, and 启用/停用 not offered).
    pub enabled: Option<bool>,
    /// It is made to run all the time.
    pub background: bool,
    /// And does, as far as the person is concerned.
    pub stays: bool,
    pub running: bool,
    /// The bytes of memory of its own while it runs, when Windows says.
    pub memory: Option<u64>,
    /// Its folder was not made by the store.
    pub hand_made: bool,
    /// Which folder that is, of all there ever were under its name.
    pub place: String,
    /// False for one made by hand that the person has not allowed yet: it is not started.
    pub may_run: bool,
    /// The index's entry for a newer version: what an update would install.
    pub update: Option<Entry>,
}

/// A folder under `plugins/` named like an id that does not load, as the 已安装 page shows it, apart from the
/// plug-ins that do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BrokenNow {
    pub id: String,
    /// Why it does not load.
    pub why: String,
    /// It was made for an earlier host API: an update puts it right, and nothing else is wrong.
    pub outdated: bool,
    /// The index's entry under its id, when the index in hand lists one: what 重新安装 would install.
    pub entry: Option<Entry>,
}

/// What a step came to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LastStep {
    /// The plug-in the step was for; none for one about no plug-in's row of the store.
    pub plugin: Option<String>,
    /// It did what was asked.
    pub ok: bool,
    pub text: String,
}

/// What the two pages show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginsNow {
    pub shot: ft_shot_core::watch::Status,
    pub store_allowed: bool,
    /// Why this build never connects, if it never does (a development build, no key); the store page says it.
    pub offline: Option<String>,
    pub index: IndexNow,
    pub installed: Vec<InstalledNow>,
    /// The folders that do not load.
    pub broken: Vec<BrokenNow>,
    /// The plug-ins being installed or waiting for it ([`PluginsAct::Want`]).
    pub wanted: Vec<String>,
    /// A step under way, as a line; nothing else is started while it is.
    pub busy: Option<String>,
    /// The plug-in that step fetches.
    pub busy_plugin: Option<String>,
    /// What is wrong whatever the plug-in, until it is put right: files of settings not read or not written.
    pub alerts: Vec<String>,
    /// What the last step came to.
    pub outcome: Option<LastStep>,
}

impl PluginsNow {
    /// The alerts and what the last step came to, on one line.
    pub fn line(&self) -> String {
        self.alerts.iter().chain(self.outcome.as_ref().map(|o| &o.text)).map(String::as_str).collect::<Vec<_>>().join(" ")
    }
}

/// What the person asked of the app.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PluginsAct {
    Shot(bool),
    /// Fetch the index (the store page opened, 刷新, 检查插件更新).
    Refresh,
    /// Install or update the plug-in the index lists under this id, at the version the page showed.
    Install { id: String, version: Version },
    /// Install the plug-in with this id as the store lists it, the index fetched first if there is none (快速设置).
    Want(String),
    Remove(String),
    Enable(String, bool),
    /// Whether the plug-in, made to run all the time, does.
    Background(String, bool),
    /// End the plug-in's process.
    End(String),
    /// Start the plug-in from now on, though the store did not install it: the folder the page showed, by its `place`.
    Allow { id: String, place: String },
    /// The person's keywords, or `None` for the manifest's.
    Keywords(String, Option<Vec<String>>),
}

#[derive(Clone, Copy)]
pub struct PluginsHooks {
    /// The values the pages show now; `None` before the app's service started.
    pub current: fn() -> Option<PluginsNow>,
    pub act: fn(PluginsAct) -> PluginsNow,
    /// The 插件 pages were left (another page, or the window closed): an index fetch under way stops.
    pub leave: fn(),
}

struct Live {
    page: PageId,
    now: PluginsNow,
    query: FieldText,
    /// The row of 商店 that is open, and the version it showed as it opened: the one its button installs.
    open: Option<(String, Version)>,
    /// What the last step came to was seen: 商店 says no more of it.
    seen: bool,
    installed_selected: Option<String>,
    keywords: FieldText,
    /// The id whose removal waits for its confirm.
    confirm_remove: Option<String>,
    /// The id and version whose update starts to run all the time and waits for its confirm.
    confirm_update: Option<(String, Version)>,
    /// Why the keywords were not saved.
    keywords_line: String,
}

thread_local! {
    static HOOKS: RefCell<Option<PluginsHooks>> = const { RefCell::new(None) };
    static LIVE: RefCell<Option<Live>> = const { RefCell::new(None) };
}

pub fn install(hooks: PluginsHooks) {
    HOOKS.with(|h| *h.borrow_mut() = Some(hooks));
}

pub fn installed() -> bool {
    HOOKS.with(|h| h.borrow().is_some())
}

fn hooks() -> Option<PluginsHooks> {
    HOOKS.with(|h| *h.borrow())
}

pub fn is_plugins(id: PageId) -> bool {
    matches!(id, PageId::PluginStore | PageId::PluginsInstalled)
}

fn with_live<R>(f: impl FnOnce(&mut Live) -> R) -> Option<R> {
    LIVE.with(|l| l.borrow_mut().as_mut().map(f))
}

/// Page `id` is entered. The store page fetches the index when it was never fetched and the app may connect:
/// opening the page is one of the three moments the store goes online.
pub fn create(id: PageId) -> bool {
    let Some(h) = hooks() else { return false };
    let Some(now) = (h.current)() else { return false };
    let mut live = Live {
        page: id,
        // A step that came to nothing is said when the page is next opened; one that did what was asked shows on the row.
        seen: now.outcome.as_ref().is_some_and(|o| o.ok),
        now,
        query: FieldText::new(),
        open: None,
        installed_selected: None,
        keywords: FieldText::new(),
        confirm_remove: None,
        confirm_update: None,
        keywords_line: String::new(),
    };
    live.query.show("");
    live.keywords.show("");
    LIVE.with(|l| *l.borrow_mut() = Some(live));
    if id == PageId::PluginStore && should_fetch_on_open() {
        act(PluginsAct::Refresh);
    }
    true
}

fn should_fetch_on_open() -> bool {
    with_live(|l| l.now.store_allowed && l.now.offline.is_none() && l.now.index == IndexNow::NotFetched && l.now.busy.is_none()).unwrap_or(false)
}

/// The app's values changed (a step came back): the page shows them again; what the person has in hand stays.
pub fn refresh() {
    let Some(h) = hooks() else { return };
    let Some(now) = (h.current)() else { return };
    with_live(|l| take(l, now));
    settle_selection();
}

/// The app's values as they stand now. A step begun, or one that came to something else, is news.
fn take(l: &mut Live, now: PluginsNow) {
    if now.busy_plugin.is_some() || now.outcome != l.now.outcome {
        l.seen = false;
    }
    l.now = now;
}

/// The 已安装 page looks again at what runs, now and then; whether anything it shows is another.
pub(super) fn look() -> bool {
    let before = with_live(|l| l.now.clone());
    refresh();
    with_live(|l| l.now.clone()) != before
}

pub fn forget() {
    LIVE.with(|l| *l.borrow_mut() = None);
}

/// The 插件 pages are left: the app hears of it (an index fetch under way stops), and the pages' state goes. Nothing
/// is said when no 插件 page was shown.
pub fn leave() {
    if LIVE.with(|l| l.borrow().is_some()) {
        if let Some(h) = hooks() {
            (h.leave)();
        }
    }
    forget();
}

/// The values as they stand, for 快速设置.
pub(super) fn current() -> Option<PluginsNow> {
    (hooks()?.current)()
}

/// One act through the hooks; the answer is what the pages show.
pub(super) fn act(a: PluginsAct) {
    let Some(h) = hooks() else { return };
    let now = (h.act)(a);
    with_live(|l| take(l, now));
    settle_selection();
}

/// A row of 商店 closes when the list no longer has the plug-in at the version the row showed (a list being fetched is
/// waited for). A row that is gone (removed) is no longer selected, and a confirm does not outlive its row, a step begun or the
/// update it was for. The keywords field follows the plug-in's keywords (an update changes the defaults) unless the
/// person typed in it.
fn settle_selection() {
    with_live(|l| {
        if let (Some((id, version)), IndexNow::Ready { entries, .. }) = (&l.open, &l.now.index) {
            if !entries.iter().any(|e| &e.id == id && &e.version == version) {
                l.open = None;
            }
        }
        if let Some(id) = &l.installed_selected {
            if installed_ids(&l.now).contains(&id.as_str()) {
                let shown = shown_keywords(l);
                l.keywords.show_unless_typed(&shown);
            } else {
                l.installed_selected = None;
                l.confirm_remove = None;
                l.keywords.show("");
            }
        }
        if l.confirm_remove.is_some() && l.now.busy.is_some() {
            l.confirm_remove = None;
        }
        if l.confirm_update.is_some() && (l.now.busy.is_some() || pending_update(l).is_none()) {
            l.confirm_update = None;
        }
    });
}

/// The update the open confirm is for, if it still stands: the plug-in installed and the index offering it at the
/// version the confirm showed.
fn pending_update(l: &Live) -> Option<(String, Version)> {
    let (id, version) = l.confirm_update.as_ref()?;
    update_entry(&l.now, id).or_else(|| outdated(&l.now, id).and_then(|b| reinstall_entry(&l.now, &b.id))).filter(|e| &e.version == version).map(|e| (e.id.clone(), e.version))
}

/// The folder `id`, if it does not load only for being made for an earlier host.
fn outdated<'a>(now: &'a PluginsNow, id: &str) -> Option<&'a BrokenNow> {
    now.broken.iter().find(|b| b.id == id && b.outdated)
}

/// The index entry that would update the installed plug-in `id`.
fn update_entry<'a>(now: &'a PluginsNow, id: &str) -> Option<&'a Entry> {
    now.installed.iter().find(|p| p.id == id).and_then(|p| p.update.as_ref())
}

/// Whether the plug-in would run all the time after an update to `entry`, and does not now: one made for an earlier host
/// never did.
fn starts_to_stay(now: &PluginsNow, entry: &Entry) -> bool {
    let mut runs_now = now.installed.iter().filter(|p| p.id == entry.id).map(|p| p.background).chain(outdated(now, &entry.id).map(|_| false));
    runs_now.any(|b| catalog::moves_to_background(b, entry))
}

/// 更新 or 重新安装 pressed on 已安装 for `entry`: installed at once, unless it starts to run all the time: the
/// confirm opens with 取消 under the keyboard.
fn ask_update(entry: &Entry) {
    if with_live(|l| starts_to_stay(&l.now, entry)).unwrap_or(false) {
        with_live(|l| l.confirm_update = Some((entry.id.clone(), entry.version)));
        super::focus_on(ids::CANCEL_UPDATE);
    } else {
        act(PluginsAct::Install { id: entry.id.clone(), version: entry.version });
    }
}

/// 确认更新: the version the confirm showed, asked of the app whenever a confirm is open (the button is enabled only
/// then, and while the app may connect). The app installs it, or says why not (the list changed, the plug-in is no
/// longer listed): the click always comes to something.
fn confirm_update() {
    let asked = with_live(|l| l.confirm_update.take().filter(|_| can_connect(&l.now))).flatten();
    if let Some((id, version)) = asked {
        act(PluginsAct::Install { id, version });
    }
}

/// The confirm block of an update that starts to run all the time: 确认更新 and 取消.
fn update_confirm_items(now: &PluginsNow, name: &str, entry: &Entry, out: &mut Vec<Item>) {
    out.push(kit::warn(&text::confirm_update(name, &entry.version)));
    out.push(kit::buttons([kit::button_if(ids::CONFIRM_UPDATE, text::CONFIRM_UPDATE, can_connect(now)), kit::button(ids::CANCEL_UPDATE, text::CANCEL)]));
}

/// What stands before 安装, 更新 and 重新安装: whether it runs all the time, where it comes from, what it can do.
fn before_install(entry: &Entry, out: &mut Vec<Item>) {
    if entry.background {
        out.push(kit::text(text::BACKGROUND));
    }
    out.push(kit::note(text::SOURCE));
    out.push(kit::note(text::TRUST));
}

/// The keywords of the selected installed plug-in as the field shows them.
fn shown_keywords(l: &Live) -> String {
    l.installed_selected.as_ref().and_then(|id| l.now.installed.iter().find(|p| &p.id == id)).map(|p| join_keywords(&p.keywords)).unwrap_or_default()
}

/// The store rows for the search as typed, in the index's order, each standing against the installed list as the
/// app shows it. A folder that does not load has no version: its entry is a reinstall, never an update.
fn store_rows(now: &PluginsNow, query: &str) -> Vec<(Entry, Standing)> {
    let IndexNow::Ready { entries, .. } = &now.index else { return Vec::new() };
    entries
        .iter()
        .filter(|e| catalog::found(e, query))
        .map(|e| {
            let version = now.installed.iter().find(|p| p.id == e.id).map(|p| p.version);
            (e.clone(), catalog::standing(e, version, broken_of(now, &e.id).is_some()))
        })
        .collect()
}

fn broken_of<'a>(now: &'a PluginsNow, id: &str) -> Option<&'a BrokenNow> {
    now.broken.iter().find(|b| b.id == id)
}

/// Why this build cannot install an entry that stands so.
fn cannot(standing: &Standing) -> &'static str {
    match standing {
        Standing::NeedsNewerHost => text::NEEDS_NEWER,
        Standing::NotUpdated => text::NOT_UPDATED,
        _ => "",
    }
}

/// What can be done with an entry that stands so: the button at the end of its row, and the one that confirms it.
fn verb(standing: &Standing, broken: Option<&BrokenNow>) -> Option<(&'static str, &'static str)> {
    match standing {
        Standing::Available => Some((text::INSTALL, text::CONFIRM_INSTALL)),
        Standing::Updatable { .. } => Some((text::UPDATE, text::CONFIRM_UPDATE)),
        Standing::Broken if broken.is_some_and(|b| b.outdated) => Some((text::UPDATE, text::CONFIRM_UPDATE)),
        Standing::Broken => Some((text::REINSTALL, text::CONFIRM_REINSTALL)),
        Standing::Installed(_) | Standing::NeedsNewerHost | Standing::NotUpdated => None,
    }
}

fn broken_mark(b: Option<&BrokenNow>) -> &'static str {
    if b.is_some_and(|b| b.outdated) { text::OUTDATED_MARK } else { text::BROKEN_MARK }
}

/// Why a folder does not load.
fn why(b: &BrokenNow) -> String {
    if b.outdated { text::OUTDATED.to_string() } else { text::broken_line(&b.why) }
}

/// Which of the store rows is open, if it is among those shown.
fn open_row(rows: &[(Entry, Standing)], open: &Option<(String, Version)>) -> Option<usize> {
    open.as_ref().and_then(|(id, version)| rows.iter().position(|(e, _)| &e.id == id && &e.version == version))
}

/// The ids of the 已安装 list's rows: the plug-ins that load, then the folders that do not.
fn installed_ids(now: &PluginsNow) -> Vec<&str> {
    now.installed.iter().map(|p| p.id.as_str()).chain(now.broken.iter().map(|b| b.id.as_str())).collect()
}

fn installed_selection(now: &PluginsNow, selected: &Option<String>) -> Option<usize> {
    selected.as_ref().and_then(|id| installed_ids(now).iter().position(|i| i == id))
}

/// What 重新安装 would install for the folder `id` that does not load: the index's entry, if this build runs it.
fn reinstall_entry<'a>(now: &'a PluginsNow, id: &str) -> Option<&'a Entry> {
    now.broken.iter().find(|b| b.id == id).and_then(|b| b.entry.as_ref()).filter(|e| e.runnable())
}

/// The selected row, if it is a plug-in that loads (the one the keywords and 启用 are for).
fn loaded_selected(l: &Live) -> Option<String> {
    l.installed_selected.clone().filter(|id| l.now.installed.iter().any(|p| &p.id == id))
}

/// What the person did on either page; true when the page took it.
pub fn event(event: &Event) -> bool {
    let Some(page) = with_live(|l| l.page) else { return false };
    match page {
        PageId::PluginStore => store_event(event),
        PageId::PluginsInstalled => installed_event(event),
        _ => false,
    }
}

fn store_event(event: &Event) -> bool {
    match event {
        Event::Typed(ids::SEARCH, text) => {
            with_live(|l| {
                l.query.typed(text.clone());
                // A row the search leaves out is not open behind it.
                if open_row(&store_rows(&l.now, l.query.text()), &l.open).is_none() {
                    l.open = None;
                }
            });
            true
        }
        // One step back at a time, what is at hand first; false when there is none left to take on the page.
        Event::Escape(ids::SEARCH) => clear_search() || close_row(),
        Event::Escape(ids::STORE_LIST) => close_row() || clear_search(),
        Event::Click(ids::CLEAR_SEARCH) => {
            clear_search();
            true
        }
        Event::Click(ids::CLOSE) => {
            close_row();
            true
        }
        // Another page's: [`to_manage`].
        Event::Click(ids::MANAGE) => true,
        Event::Select(ids::STORE_LIST, row) => {
            with_live(|l| {
                let rows = store_rows(&l.now, l.query.text());
                let was = open_row(&rows, &l.open);
                l.open = rows.get(*row).filter(|_| was != Some(*row)).map(|(e, _)| (e.id.clone(), e.version));
                l.seen = true;
            });
            true
        }
        Event::Press(ids::STORE_LIST, row) => {
            let opened = with_live(|l| {
                let rows = store_rows(&l.now, l.query.text());
                let Some((e, standing)) = rows.get(*row).filter(|_| can_connect(&l.now)) else { return false };
                let can = verb(standing, broken_of(&l.now, &e.id)).is_some();
                if can {
                    l.open = Some((e.id.clone(), e.version));
                    l.seen = true;
                }
                can
            });
            if opened == Some(true) {
                super::focus_on(ids::CLOSE);
            }
            true
        }
        Event::Click(ids::REFRESH | ids::RETRY) => {
            if with_live(|l| can_connect(&l.now)).unwrap_or(false) {
                act(PluginsAct::Refresh);
            }
            true
        }
        Event::Click(ids::INSTALL) => {
            let chosen = with_live(|l| {
                let rows = store_rows(&l.now, l.query.text());
                let (e, standing) = open_row(&rows, &l.open).filter(|_| can_connect(&l.now)).and_then(|i| rows.get(i))?;
                verb(standing, broken_of(&l.now, &e.id))?;
                l.open = None;
                l.seen = false;
                Some((e.id.clone(), e.version))
            })
            .flatten();
            if let Some((id, version)) = chosen {
                act(PluginsAct::Install { id, version });
            }
            true
        }
        _ => false,
    }
}

/// The box is emptied; false when it was empty.
fn clear_search() -> bool {
    with_live(|l| {
        let had = !l.query.text().is_empty();
        if had {
            l.query.show("");
        }
        had
    })
    .unwrap_or(false)
}

/// The open row closes; false when none was.
fn close_row() -> bool {
    with_live(|l| l.open.take().is_some()).unwrap_or(false)
}

/// The plug-in whose 前往管理 was pressed: that of the open row, else the one the last step was for.
pub(super) fn to_manage(event: &Event) -> Option<String> {
    if *event != Event::Click(ids::MANAGE) {
        return None;
    }
    with_live(|l| {
        let id = l.open.as_ref().map(|(id, _)| id.clone()).or_else(|| l.now.outcome.as_ref().and_then(|o| o.plugin.clone()))?;
        installed_ids(&l.now).contains(&id.as_str()).then_some(id)
    })
    .flatten()
}

/// 已安装 shows plug-in `id`, if it is there.
pub(super) fn choose_installed(id: &str) {
    let row = with_live(|l| installed_ids(&l.now).iter().position(|i| *i == id)).flatten();
    if let Some(row) = row {
        installed_event(&Event::Select(ids::INSTALLED_LIST, row));
    }
}

/// Whether a network step may start now: the switch on, a build that connects, no step under way.
fn can_connect(now: &PluginsNow) -> bool {
    now.store_allowed && now.offline.is_none() && now.busy.is_none()
}

fn installed_event(event: &Event) -> bool {
    let selected = || with_live(|l| l.installed_selected.clone()).flatten();
    let loaded = || with_live(|l| loaded_selected(l)).flatten();
    let free = || with_live(|l| l.now.busy.is_none()).unwrap_or(false);
    match event {
        Event::Select(ids::INSTALLED_LIST, row) => {
            with_live(|l| {
                let chosen = installed_ids(&l.now).get(*row).map(|id| id.to_string());
                if chosen != l.installed_selected {
                    l.installed_selected = chosen;
                    l.confirm_remove = None;
                    l.confirm_update = None;
                    l.keywords_line.clear();
                    let shown = shown_keywords(l);
                    l.keywords.show(&shown);
                }
            });
            true
        }
        Event::Click(ids::SHOT) => {
            if let Some(on) = with_live(|l| l.now.shot.actions_and_hotkeys()) {
                act(PluginsAct::Shot(!on));
            }
            true
        }
        Event::Click(ids::RESUME_SHOT) => {
            if with_live(|l| l.now.shot) == Some(ft_shot_core::watch::Status::Paused) {
                act(PluginsAct::Shot(true));
            }
            true
        }
        Event::Click(ids::CHECK_UPDATES) => {
            if with_live(|l| can_connect(&l.now)).unwrap_or(false) {
                act(PluginsAct::Refresh);
            }
            true
        }
        Event::Click(ids::ENABLE) => {
            if let Some(id) = loaded().filter(|_| free()) {
                let on = with_live(|l| l.now.installed.iter().find(|p| p.id == id).and_then(|p| p.enabled)).flatten();
                if let Some(on) = on {
                    act(PluginsAct::Enable(id, !on));
                }
            }
            true
        }
        Event::Click(ids::STAYS) => {
            let stays = |id: &String| with_live(|l| l.now.installed.iter().find(|p| &p.id == id && p.background).map(|p| p.stays)).flatten();
            if let Some((id, on)) = loaded().and_then(|id| stays(&id).map(|on| (id, on))) {
                act(PluginsAct::Background(id, !on));
            }
            true
        }
        Event::Click(ids::END) => {
            if let Some(id) = loaded().filter(|id| with_live(|l| l.now.installed.iter().any(|p| &p.id == id && p.running)).unwrap_or(false)) {
                act(PluginsAct::End(id));
            }
            true
        }
        Event::Click(ids::ALLOW) => {
            let waits = |id: String| with_live(|l| l.now.installed.iter().find(|p| p.id == id && !p.may_run).map(|p| p.place.clone())).flatten().map(|place| PluginsAct::Allow { id, place });
            if let Some(allow) = loaded().filter(|_| free()).and_then(waits) {
                act(allow);
            }
            true
        }
        Event::Click(ids::UPDATE) => {
            let entry = with_live(|l| l.installed_selected.as_deref().filter(|_| can_connect(&l.now) && l.confirm_update.is_none()).and_then(|id| update_entry(&l.now, id)).cloned()).flatten();
            if let Some(e) = entry {
                ask_update(&e);
            }
            true
        }
        Event::Click(ids::CONFIRM_UPDATE) => {
            confirm_update();
            true
        }
        Event::Click(ids::CANCEL_UPDATE) => {
            with_live(|l| l.confirm_update = None);
            true
        }
        Event::Click(ids::REINSTALL) => {
            let entry = with_live(|l| l.installed_selected.as_deref().filter(|_| can_connect(&l.now) && l.confirm_update.is_none()).and_then(|id| reinstall_entry(&l.now, id)).cloned()).flatten();
            if let Some(e) = entry {
                ask_update(&e);
            }
            true
        }
        Event::Click(ids::REMOVE) => {
            if let Some(id) = selected().filter(|_| free()) {
                with_live(|l| l.confirm_remove = Some(id));
                super::focus_on(ids::CANCEL_REMOVE);
            }
            true
        }
        Event::Click(ids::CANCEL_REMOVE) => {
            with_live(|l| l.confirm_remove = None);
            true
        }
        Event::Click(ids::CONFIRM_REMOVE) => {
            let id = with_live(|l| l.confirm_remove.take()).flatten();
            if let Some(id) = id.filter(|_| free()) {
                act(PluginsAct::Remove(id));
            }
            true
        }
        Event::Typed(ids::KEYWORDS, text) => {
            with_live(|l| {
                l.keywords.typed(text.clone());
                l.keywords_line.clear();
            });
            true
        }
        Event::Enter(ids::KEYWORDS) | Event::Click(ids::SAVE_KEYWORDS) => {
            if free() && loaded().is_some() {
                save_keywords();
            }
            true
        }
        Event::Escape(ids::KEYWORDS) => {
            with_live(|l| {
                let shown = shown_keywords(l);
                l.keywords.show(&shown);
                l.keywords_line.clear();
            });
            true
        }
        Event::Click(ids::DEFAULT_KEYWORDS) => {
            if let Some(id) = loaded().filter(|_| free()) {
                act(PluginsAct::Keywords(id, None));
                with_live(|l| {
                    let shown = shown_keywords(l);
                    l.keywords.show(&shown);
                    l.keywords_line.clear();
                });
            }
            true
        }
        _ => false,
    }
}

/// The keywords typed, checked and saved through the hooks; a refusal shows under the field and the text stays.
fn save_keywords() {
    let Some((id, typed)) = with_live(|l| l.installed_selected.clone().map(|id| (id, l.keywords.text().to_string()))).flatten() else { return };
    let words = parse_keywords(&typed);
    if check_keywords(&words).is_err() {
        with_live(|l| l.keywords_line = text::KEYWORDS_REFUSED.to_string());
        return;
    }
    act(PluginsAct::Keywords(id.clone(), Some(words.clone())));
    with_live(|l| {
        let saved = l.now.installed.iter().any(|p| p.id == id && p.keywords == words);
        l.keywords_line = if saved { String::new() } else { l.now.line() };
        let shown = shown_keywords(l);
        l.keywords.show(&shown);
    });
}

/// The status line: why nothing is listed, or how fresh the list is; true for a line to show as a warning.
fn store_status(now: &PluginsNow) -> (String, bool) {
    if let Some(why) = &now.offline {
        return (why.clone(), true);
    }
    if !now.store_allowed {
        return (text::STORE_OFF.to_string(), true);
    }
    match &now.index {
        IndexNow::NotFetched => (text::NOT_FETCHED.to_string(), false),
        IndexNow::Fetching => (text::LOADING.to_string(), false),
        IndexNow::Ready { refresh_failed: Some(why), .. } => (text::refresh_failed(why), true),
        IndexNow::Ready { age_secs, .. } => (text::fetched(*age_secs), false),
        IndexNow::Failed(why) => (why.clone(), true),
    }
}

pub fn items(out: &mut Vec<Item>) {
    LIVE.with(|l| {
        let l = l.borrow();
        let Some(l) = l.as_ref() else { return };
        match l.page {
            PageId::PluginStore => store_items(l, out),
            PageId::PluginsInstalled => installed_items(l, out),
            _ => {}
        }
    });
}

fn store_items(l: &Live, out: &mut Vec<Item>) {
    let now = &l.now;
    out.extend(now.alerts.iter().map(|a| kit::warn(a)));
    out.push(l.query.wide(ids::SEARCH, "", text::SEARCH));
    out.push(kit::buttons([kit::button_if(ids::REFRESH, text::REFRESH, can_connect(now))]));
    let rows = store_rows(now, l.query.text());
    let open = open_row(&rows, &l.open);
    let (status, warn) = store_status(now);
    let mut empty = Vec::new();
    match &now.index {
        IndexNow::Ready { entries, .. } => {
            out.push(if warn { kit::warn(&status) } else { kit::note(&format!("{status}{}", text::count(entries.len()))) });
            if entries.is_empty() {
                empty.push(kit::note(text::EMPTY_STORE));
            } else {
                empty.extend([kit::note(text::NO_MATCH), kit::buttons([kit::button(ids::CLEAR_SEARCH, text::CLEAR_SEARCH)])]);
            }
        }
        // Why there is no list stands where the list would.
        index => {
            empty.push(if warn { kit::warn(&status) } else { kit::note(&status) });
            if matches!(index, IndexNow::Failed(_) | IndexNow::NotFetched) && can_connect(now) {
                empty.push(kit::buttons([kit::strong_if(ids::RETRY, if warn { text::RETRY } else { text::REFRESH }, true)]));
            }
        }
    }
    let shown = |id: &Option<String>| id.as_ref().is_some_and(|id| rows.iter().any(|(e, _)| &e.id == id));
    match (&now.busy, &now.outcome) {
        // That the list is being fetched is said in its place.
        (Some(_), _) if now.index == IndexNow::Fetching => {}
        (Some(busy), _) if !shown(&now.busy_plugin) => out.push(kit::note(busy)),
        (None, Some(o)) if !l.seen && !shown(&o.plugin) => out.push(if o.ok { kit::note(&o.text) } else { kit::warn(&o.text) }),
        _ => {}
    }
    // Where the plug-ins come from is said once: over the open row's button, else under the rows.
    let said = open.is_some_and(|i| verb(&rows[i].1, broken_of(now, &rows[i].0.id)).is_some());
    out.push(Item::Catalog { id: ids::STORE_LIST, rows: rows.iter().enumerate().map(|(i, (e, s))| offer(l, e, s, open == Some(i))).collect(), open, empty });
    if !said {
        out.push(kit::note(text::SOURCE));
    }
}

/// A row of 商店.
fn offer(l: &Live, e: &Entry, standing: &Standing, open: bool) -> Offer {
    let now = &l.now;
    let broken = broken_of(now, &e.id);
    let verb = verb(standing, broken);
    let fetching = now.busy_plugin.as_ref() == Some(&e.id);
    let mut tags = Vec::new();
    if e.background {
        tags.push(text::BACKGROUND_TAG.to_string());
    }
    if *standing == Standing::Broken {
        tags.push(broken_mark(broken).to_string());
    }
    let mark = |m: &str| End::Mark(m.to_string());
    Offer {
        key: e.id.clone(),
        name: e.name.clone(),
        detail: match standing {
            Standing::Updatable { installed } => text::from_to(installed, &e.version),
            Standing::Installed(v) => v.to_string(),
            _ => e.version.to_string(),
        },
        tags,
        brief: e.description.clone(),
        end: match (verb, standing) {
            _ if fetching => End::Act { label: text::FETCHING.to_string(), enabled: false },
            (Some((label, _)), _) => End::Act { label: label.to_string(), enabled: can_connect(now) },
            (None, Standing::NeedsNewerHost) => mark(text::NEEDS_NEWER_MARK),
            (None, Standing::NotUpdated) => mark(text::NOT_UPDATED_MARK),
            _ => mark(text::HERE_MARK),
        },
        under: if open { details(now, e, standing, verb, fetching) } else { came_of(l, e) },
    }
}

/// Everything on an open row: what the plug-in is, and before the button that installs it whether it runs all the time,
/// where it comes from and what it can do.
fn details(now: &PluginsNow, e: &Entry, standing: &Standing, verb: Option<(&str, &str)>, fetching: bool) -> Vec<Item> {
    let mut out = Vec::new();
    if let Some(b) = broken_of(now, &e.id) {
        out.push(kit::warn(&why(b)));
    }
    if !e.description.is_empty() {
        out.push(kit::text(&e.description));
    }
    out.push(kit::note(&text::facts(&e.author, e.size, &e.keywords)));
    if let Standing::Installed(v) = standing {
        if *v != e.version {
            out.push(kit::note(&text::version_installed_newer(v, &e.version)));
        }
    }
    let Some((_, confirm)) = verb else {
        out.push(kit::warn(cannot(standing)));
        let close = kit::button(ids::CLOSE, text::CLOSE);
        out.push(if matches!(standing, Standing::Installed(_)) { kit::buttons([kit::button(ids::MANAGE, text::MANAGE), close]) } else { kit::buttons([close]) });
        return out;
    };
    out.push(Item::Gap);
    if starts_to_stay(now, e) {
        out.push(kit::warn(&text::confirm_update(&e.name, &e.version)));
    } else if e.background {
        out.push(kit::text(text::BACKGROUND));
    }
    out.push(kit::note(text::SOURCE));
    out.push(kit::text(text::TRUST));
    out.push(kit::buttons([kit::strong_if(ids::INSTALL, if fetching { text::FETCHING } else { confirm }, can_connect(now)), kit::button(ids::CLOSE, text::CANCEL)]));
    out
}

/// What the last step came to, on the closed row of the plug-in it was for: how to open one that was installed.
fn came_of(l: &Live, e: &Entry) -> Vec<Item> {
    let Some(o) = l.now.outcome.as_ref().filter(|o| !l.seen && l.now.busy.is_none() && o.plugin.as_ref() == Some(&e.id)) else { return Vec::new() };
    if !o.ok {
        return vec![kit::warn(&o.text)];
    }
    let Some(p) = l.now.installed.iter().find(|p| p.id == e.id) else { return vec![kit::note(&o.text)] };
    // One that is off, or has nothing to open, does not come up by its keyword.
    let opens = (e.panel && p.may_run && p.enabled == Some(true)).then(|| p.keywords.first()).flatten();
    vec![kit::text(&format!("{}{}", o.text, opens.map(|k| text::try_it(k)).unwrap_or_default())), kit::buttons([kit::button(ids::MANAGE, text::MANAGE)])]
}

fn installed_items(l: &Live, out: &mut Vec<Item>) {
    let now = &l.now;
    out.push(kit::switch(ids::SHOT, SHOT_SWITCH, now.shot.actions_and_hotkeys()));
    if now.shot == ft_shot_core::watch::Status::Paused {
        out.push(kit::buttons([kit::button_if(ids::RESUME_SHOT, now.shot.label(), true)]));
    }
    out.push(kit::buttons([kit::button_if(ids::CHECK_UPDATES, text::CHECK_UPDATES, can_connect(now))]));
    let (status, warn) = store_status(now);
    if warn || matches!(now.index, IndexNow::Fetching) {
        out.push(if warn { kit::warn(&status) } else { kit::note(&status) });
    }
    let selected = installed_selection(now, &l.installed_selected);
    out.push(Item::List {
        id: ids::INSTALLED_LIST,
        rows: now
            .installed
            .iter()
            .map(|p| {
                let mark = if !p.may_run {
                    text::HAND_MADE_MARK
                } else if p.enabled.is_none() {
                    text::STATE_UNKNOWN_MARK
                } else if p.enabled == Some(false) {
                    text::DISABLED_MARK
                } else if p.update.is_some() {
                    text::UPDATE_MARK
                } else {
                    ""
                };
                Row { first: p.name.clone(), second: format!("{} · {}", p.version, p.author), mark: mark.to_string() }
            })
            .chain(now.broken.iter().map(|b| Row { first: b.id.clone(), second: why(b), mark: broken_mark(Some(b)).to_string() }))
            .collect(),
        selected,
        visible: 6,
        two_lines: true,
        empty: text::EMPTY_INSTALLED.to_string(),
        sortable: false,
    });
    if let Some(p) = selected.and_then(|i| now.installed.get(i)) {
        out.push(Item::Gap);
        out.push(kit::heading(&p.name));
        out.push(kit::text(&match &p.update {
            Some(e) => text::version_update_line(&p.version, &e.version),
            None => text::version_line(&p.version),
        }));
        out.push(kit::text(&text::author_line(&p.author)));
        if !p.description.is_empty() {
            out.push(kit::text(&p.description));
        }
        if p.background {
            out.push(kit::switch(ids::STAYS, text::STAYS, p.stays));
        }
        if p.running {
            out.push(kit::text(&text::running(p.memory)));
            out.push(kit::buttons([kit::button(ids::END, text::END)]));
        } else if p.background && p.stays && p.may_run && p.enabled == Some(true) {
            out.push(kit::note(text::NOT_RUNNING));
        }
        if p.hand_made {
            out.push(kit::note(text::HAND_MADE));
        }
        if !p.may_run {
            out.push(kit::warn(text::TRUST));
            out.push(kit::buttons([kit::button_if(ids::ALLOW, text::ALLOW, now.busy.is_none())]));
        }
        if let Some(e) = &p.update {
            before_install(e, out);
        }
        let free = now.busy.is_none();
        out.push(l.keywords.wide(ids::KEYWORDS, text::KEYWORDS, ""));
        out.push(kit::buttons([kit::button_if(ids::SAVE_KEYWORDS, text::SAVE_KEYWORDS, free), kit::button_if(ids::DEFAULT_KEYWORDS, text::DEFAULT_KEYWORDS, free && p.custom_keywords)]));
        out.push(kit::warn(&l.keywords_line));
        let confirming = l.confirm_remove.as_deref() == Some(p.id.as_str());
        let updating = p.update.as_ref().filter(|e| l.confirm_update.as_ref().is_some_and(|(id, v)| id == &p.id && v == &e.version));
        out.push(kit::buttons([
            kit::button_if(ids::ENABLE, if p.enabled == Some(false) { text::ENABLE } else { text::DISABLE }, free && p.enabled.is_some()),
            kit::button_if(ids::UPDATE, text::UPDATE, p.update.is_some() && can_connect(now) && updating.is_none()),
            kit::button_if(ids::REMOVE, text::REMOVE, free && !confirming),
        ]));
        if let Some(e) = updating {
            update_confirm_items(now, &p.name, e, out);
        }
        if confirming {
            out.push(kit::warn(&text::confirm_remove(&p.name)));
            out.push(kit::buttons([kit::button(ids::CONFIRM_REMOVE, text::CONFIRM_REMOVE), kit::button(ids::CANCEL_REMOVE, text::CANCEL)]));
        }
    } else if let Some(b) = selected.and_then(|i| i.checked_sub(now.installed.len())).and_then(|i| now.broken.get(i)) {
        broken_items(l, b, out);
    }
    out.push(kit::text(&now.busy.clone().unwrap_or_else(|| now.line())));
}

/// The details of a folder that does not load: why, then what can be done: 重新安装 (更新 when it is only outdated) the
/// index's version when the index lists one this build runs, and 移除 always. No version, no 启用, no keywords.
fn broken_items(l: &Live, b: &BrokenNow, out: &mut Vec<Item>) {
    let now = &l.now;
    let free = now.busy.is_none();
    out.push(Item::Gap);
    out.push(kit::heading(&b.id));
    out.push(kit::warn(&why(b)));
    let reinstall = reinstall_entry(now, &b.id);
    match (&b.entry, reinstall) {
        (_, Some(e)) => {
            out.push(kit::text(&if b.outdated { text::update_line(&e.version) } else { text::reinstall_line(&e.version) }));
            before_install(e, out);
        }
        (Some(e), None) => out.push(kit::warn(cannot(&catalog::standing(e, None, true)))),
        (None, None) if matches!(now.index, IndexNow::Ready { .. }) => out.push(kit::note(text::NOT_IN_STORE)),
        (None, None) => out.push(kit::note(text::REINSTALL_NEEDS_LIST)),
    }
    let confirming = l.confirm_remove.as_deref() == Some(b.id.as_str());
    let updating = reinstall.filter(|e| l.confirm_update.as_ref().is_some_and(|(id, v)| id == &b.id && v == &e.version));
    let remove = kit::button_if(ids::REMOVE, text::REMOVE, free && !confirming);
    out.push(match reinstall {
        Some(_) => kit::buttons([kit::button_if(ids::REINSTALL, if b.outdated { text::UPDATE } else { text::REINSTALL }, can_connect(now) && !confirming && updating.is_none()), remove]),
        None => kit::buttons([remove]),
    });
    if let Some(e) = updating {
        update_confirm_items(now, &e.name, e, out);
    }
    if confirming {
        out.push(kit::warn(&text::confirm_remove(&b.id)));
        out.push(kit::buttons([kit::button(ids::CONFIRM_REMOVE, text::CONFIRM_REMOVE), kit::button(ids::CANCEL_REMOVE, text::CANCEL)]));
    }
}

/// Test builds only: the page's own state, `plugins_page\t<page>\t<search>\t<store row>\t<installed row>`.
#[cfg(feature = "desktop-tests")]
pub fn test_lines() -> String {
    with_live(|l| format!("plugins_page\t{:?}\t{}\t{}\t{}\n", l.page, l.query.text(), l.open.as_ref().map_or("-", |(id, _)| id), l.installed_selected.as_deref().unwrap_or("-"))).unwrap_or_default()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::sync::Mutex;

    /// The app as a test has it: what it shows, and what was asked of it.
    static ASKED: Mutex<Vec<PluginsAct>> = Mutex::new(Vec::new());
    static NOW: Mutex<Option<PluginsNow>> = Mutex::new(None);
    /// How many times the pages told the app they were left.
    static LEFT: Mutex<usize> = Mutex::new(0);
    /// One test at a time on the shared fake.
    static ONE: Mutex<()> = Mutex::new(());

    pub(crate) fn entry(id: &str, version: &str) -> Entry {
        entry_with(id, version, false)
    }

    fn entry_with(id: &str, version: &str, background: bool) -> Entry {
        let f = ft_plugin_store::index::EntryFile {
            id: id.into(),
            name: format!("{id} tool"),
            version: version.into(),
            author: "FinalTools".into(),
            description: "A test plug-in.".into(),
            api: ft_plugin_core::API,
            keywords: vec![id.into()],
            permissions: Default::default(),
            panel: true,
            background,
            icon: None,
            package: ft_plugin_store::index::PackageFile { url: format!("{}/download/t/{id}.zip", ft_plugin_store::RELEASES), size: 10, sha256: "ab".repeat(32) },
        };
        let text = ft_plugin_store::index::encode(&ft_plugin_store::index::File { v: 1, generated: 0, plugins: vec![f] });
        ft_plugin_store::index::decode(&text, ft_plugin_store::RELEASES).unwrap().plugins.remove(0)
    }

    fn installed_now(id: &str, version: &str) -> InstalledNow {
        InstalledNow {
            id: id.into(),
            name: format!("{id} tool"),
            version: Version::parse(version).unwrap(),
            author: "FinalTools".into(),
            description: String::new(),
            keywords: vec![id.into()],
            custom_keywords: false,
            enabled: Some(true),
            background: false,
            stays: true,
            running: false,
            memory: None,
            hand_made: false,
            place: "1".into(),
            may_run: true,
            update: None,
        }
    }

    fn broken_now(id: &str, entry: Option<Entry>) -> BrokenNow {
        BrokenNow { id: id.into(), why: "plugin.json: no".into(), outdated: false, entry }
    }

    pub(crate) fn now() -> PluginsNow {
        PluginsNow { shot: ft_shot_core::watch::Status::Enabled, store_allowed: true, offline: None, index: IndexNow::NotFetched, installed: vec![], broken: vec![], wanted: vec![], busy: None, busy_plugin: None, alerts: vec![], outcome: None }
    }

    fn came(id: &str, ok: bool, text: &str) -> LastStep {
        LastStep { plugin: Some(id.into()), ok, text: text.into() }
    }

    fn set(now: PluginsNow) {
        *NOW.lock().unwrap() = Some(now);
    }

    fn current() -> Option<PluginsNow> {
        NOW.lock().unwrap().clone()
    }

    /// The fake app: a refresh brings two entries; an install adds the plug-in to the installed list; a removal
    /// takes it out; enable and keywords are applied.
    fn fake_act(a: PluginsAct) -> PluginsNow {
        ASKED.lock().unwrap().push(a.clone());
        let mut n = current().unwrap();
        match a {
            PluginsAct::Shot(on) => {
                use ft_shot_core::watch::Status;
                n.shot = if on { Status::Enabled } else { Status::Disabled };
            }
            PluginsAct::Refresh => n.index = IndexNow::Ready { entries: vec![entry("echo", "0.2.0"), entry("unit", "1.0.0")], age_secs: 0, refresh_failed: None },
            PluginsAct::Install { id, version } => {
                n.installed.retain(|p| p.id != id);
                n.broken.retain(|b| b.id != id);
                n.installed.push(installed_now(&id, &version.to_string()));
                n.outcome = Some(came(&id, true, &format!("installed {id}")));
            }
            PluginsAct::Want(id) => n.wanted.push(id),
            PluginsAct::Remove(id) => {
                n.installed.retain(|p| p.id != id);
                n.broken.retain(|b| b.id != id);
                n.outcome = Some(came(&id, true, &format!("removed {id}")));
            }
            PluginsAct::Enable(id, on) => {
                if let Some(p) = n.installed.iter_mut().find(|p| p.id == id) {
                    p.enabled = Some(on);
                }
            }
            PluginsAct::Background(id, on) => {
                if let Some(p) = n.installed.iter_mut().find(|p| p.id == id) {
                    p.stays = on;
                }
            }
            PluginsAct::End(id) => {
                if let Some(p) = n.installed.iter_mut().find(|p| p.id == id) {
                    (p.running, p.memory) = (false, None);
                }
            }
            PluginsAct::Allow { id, .. } => {
                if let Some(p) = n.installed.iter_mut().find(|p| p.id == id) {
                    p.may_run = true;
                }
            }
            PluginsAct::Keywords(id, k) => {
                if let Some(p) = n.installed.iter_mut().find(|p| p.id == id) {
                    p.custom_keywords = k.is_some();
                    p.keywords = k.unwrap_or_else(|| vec![id.clone()]);
                }
            }
        }
        set(n.clone());
        n
    }

    fn asked() -> Vec<PluginsAct> {
        std::mem::take(&mut *ASKED.lock().unwrap())
    }

    fn with_fake(now: PluginsNow, f: impl FnOnce() + Send + 'static) {
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        set(now);
        asked();
        *LEFT.lock().unwrap() = 0;
        std::thread::spawn(move || {
            install(PluginsHooks { current, act: fake_act, leave: || *LEFT.lock().unwrap() += 1 });
            f();
            forget();
        })
        .join()
        .unwrap();
    }

    fn items_now() -> Vec<Item> {
        let mut out = Vec::new();
        items(&mut out);
        out
    }

    fn list_rows(items: &[Item], id: Id) -> (Vec<(String, String)>, Option<usize>) {
        items
            .iter()
            .find_map(|i| match i {
                Item::List { id: l, rows, selected, .. } if *l == id => Some((rows.iter().map(|r| (r.first.clone(), r.mark.clone())).collect(), *selected)),
                _ => None,
            })
            .expect("the list")
    }

    /// The rows of 商店 and which is open.
    fn offers(items: &[Item]) -> (Vec<Offer>, Option<usize>) {
        items.iter().find_map(|i| if let Item::Catalog { id: ids::STORE_LIST, rows, open, .. } = i { Some((rows.clone(), *open)) } else { None }).expect("the catalogue")
    }

    /// The items with those of the catalogue: what lies under its rows, or what it shows with none.
    fn flat(items: &[Item]) -> Vec<Item> {
        let mut out = Vec::new();
        for i in items {
            match i {
                Item::Catalog { rows, empty, .. } if rows.is_empty() => out.extend(empty.clone()),
                Item::Catalog { rows, .. } => out.extend(rows.iter().flat_map(|r| r.under.clone())),
                i => out.push(i.clone()),
            }
        }
        out
    }

    fn act_of(label: &str, enabled: bool) -> End {
        End::Act { label: label.into(), enabled }
    }

    fn button(items: &[Item], id: Id) -> Option<kit::Button> {
        flat(items).iter().find_map(|i| match i {
            Item::Buttons(b) => b.iter().find(|b| b.id == id).cloned(),
            _ => None,
        })
    }

    fn field_value(items: &[Item], id: Id) -> Option<String> {
        items.iter().find_map(|i| match i {
            Item::Field { id: f, value, .. } if *f == id => Some(value.clone()),
            _ => None,
        })
    }

    fn texts(items: &[Item]) -> Vec<String> {
        flat(items)
            .into_iter()
            .filter_map(|i| match i {
                Item::Text { text, .. } | Item::Heading(text) => Some(text),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn opening_the_store_fetches_once_and_lists_search_and_install() {
        with_fake(now(), || {
            assert!(create(PageId::PluginStore));
            assert_eq!(asked(), [PluginsAct::Refresh], "the page opened: the index is fetched");
            let items = items_now();
            let (rows, open) = offers(&items);
            assert_eq!(rows.iter().map(|r| (r.name.as_str(), r.detail.as_str(), r.end.clone())).collect::<Vec<_>>(), [("echo tool", "0.2.0", act_of(text::INSTALL, true)), ("unit tool", "1.0.0", act_of(text::INSTALL, true))], "every row has its button");
            assert!(open.is_none() && rows.iter().all(|r| r.under.is_empty() && r.brief == "A test plug-in."));
            assert!(texts(&items).contains(&format!("{}{}", text::fetched(0), text::count(2))));
            // Opened again with the index in hand: no second fetch.
            forget();
            assert!(create(PageId::PluginStore));
            assert_eq!(asked(), []);
            // A search narrows the rows live; Esc clears it, and so does the button where the rows would be.
            assert!(event(&Event::Typed(ids::SEARCH, "UNIT".into())));
            assert_eq!(offers(&items_now()).0.len(), 1);
            for clear in [Event::Escape(ids::SEARCH), Event::Click(ids::CLEAR_SEARCH)] {
                assert!(event(&Event::Typed(ids::SEARCH, "zzz".into())));
                let items = items_now();
                assert!(offers(&items).0.is_empty() && texts(&items).contains(&text::NO_MATCH.to_string()));
                assert!(button(&items, ids::CLEAR_SEARCH).unwrap().enabled);
                assert!(event(&clear));
                assert_eq!(offers(&items_now()).0.len(), 2);
            }
            // 安装 opens the row: what it is, where it comes from, what a plug-in can do, and the button that does it.
            assert!(event(&Event::Press(ids::STORE_LIST, 0)));
            assert_eq!(asked(), [], "nothing is fetched before the confirm");
            let items = items_now();
            assert_eq!(offers(&items).1, Some(0));
            let t = texts(&items);
            assert!(t.contains(&"A test plug-in.".to_string()) && t.contains(&"作者：FinalTools · 1 KB · 触发关键字：echo".to_string()), "{t:?}");
            assert!(t.contains(&text::TRUST.to_string()) && !t.contains(&text::BACKGROUND.to_string()), "{t:?}");
            let b = button(&items, ids::INSTALL).unwrap();
            assert_eq!((b.label.as_str(), b.enabled, b.strong), (text::CONFIRM_INSTALL, true, true));
            assert_eq!(button(&items, ids::CLOSE).unwrap().label, text::CANCEL);
            assert!(event(&Event::Click(ids::INSTALL)));
            assert_eq!(asked(), [PluginsAct::Install { id: "echo".into(), version: Version::parse("0.2.0").unwrap() }]);
            // The row closed, and says what came of it and how to open the plug-in.
            let items = items_now();
            let (rows, open) = offers(&items);
            assert_eq!((open, &rows[0].end), (None, &End::Mark(text::HERE_MARK.into())));
            assert_eq!(rows[0].under, [kit::text("installed echo在输入窗输入「echo」就能用。"), kit::buttons([kit::button(ids::MANAGE, text::MANAGE)])]);
            assert!(rows[1].under.is_empty());
            assert!(event(&Event::Click(ids::INSTALL)) && event(&Event::Press(ids::STORE_LIST, 0)));
            assert_eq!((asked(), offers(&items_now()).1), (vec![], None), "there is nothing to install");
            // Another row opened: what came of the last step was seen.
            assert!(event(&Event::Select(ids::STORE_LIST, 1)) && event(&Event::Select(ids::STORE_LIST, 1)));
            assert!(offers(&items_now()).0[0].under.is_empty());
            // A refresh on the button.
            assert!(event(&Event::Click(ids::REFRESH)));
            assert_eq!(asked(), [PluginsAct::Refresh]);
        });
    }

    /// One row is open at a time; a press on it closes it, and so do 取消 and Esc, which takes one step back at a time
    /// and is the window's when there is none left.
    #[test]
    fn one_row_opens_at_a_time_and_escape_goes_back_step_by_step() {
        let mut n = now();
        n.index = IndexNow::Ready { entries: vec![entry("echo", "0.2.0"), entry("unit", "1.0.0")], age_secs: 1, refresh_failed: None };
        with_fake(n, || {
            assert!(create(PageId::PluginStore));
            let open = || offers(&items_now()).1;
            let mut was = None;
            for (pressed, now) in [(0, Some(0)), (1, Some(1)), (1, None), (0, Some(0))] {
                assert!(event(&Event::Select(ids::STORE_LIST, pressed)));
                assert_eq!(open(), now, "from {was:?}");
                was = now;
            }
            assert!(event(&Event::Click(ids::CLOSE)) && open().is_none());
            // On the rows what is open goes first, in the box what is typed.
            for (at, first) in [(ids::STORE_LIST, (None, 1)), (ids::SEARCH, (Some(0), 2))] {
                assert!(event(&Event::Typed(ids::SEARCH, "echo".into())) && event(&Event::Select(ids::STORE_LIST, 0)));
                assert!(event(&Event::Escape(at)));
                assert_eq!((open(), offers(&items_now()).0.len()), first);
                assert!(event(&Event::Escape(at)));
                assert_eq!((open(), offers(&items_now()).0.len()), (None, 2));
                assert!(!event(&Event::Escape(at)), "none left: the window's");
            }
            // A row the search leaves out closes.
            assert!(event(&Event::Select(ids::STORE_LIST, 0)) && event(&Event::Typed(ids::SEARCH, "unit".into())));
            assert!(event(&Event::Escape(ids::SEARCH)) && open().is_none());
        });
    }

    /// What a step does and what it came to stand on the row of the plug-in it is for; over the rows when that row is not
    /// among them, or the step was for none. What is wrong whatever the plug-in stands at the top.
    #[test]
    fn a_step_is_told_on_its_own_row_once() {
        let mut n = now();
        n.index = IndexNow::Ready { entries: vec![entry("echo", "0.2.0"), entry("unit", "1.0.0")], age_secs: 1, refresh_failed: None };
        with_fake(n.clone(), move || {
            assert!(create(PageId::PluginStore));
            let busy = PluginsNow { busy: Some(text::downloading("echo tool")), busy_plugin: Some("echo".into()), alerts: vec![text::STATE_UNKNOWN.into()], ..n.clone() };
            set(busy.clone());
            refresh();
            let items = items_now();
            let rows = offers(&items).0;
            assert_eq!((&rows[0].end, &rows[1].end), (&act_of(text::FETCHING, false), &act_of(text::INSTALL, false)));
            assert!(!texts(&items).contains(&text::downloading("echo tool")));
            assert_eq!(items[0], kit::warn(text::STATE_UNKNOWN));
            // The row opened meanwhile offers nothing.
            assert!(event(&Event::Select(ids::STORE_LIST, 0)));
            assert_eq!(button(&items_now(), ids::INSTALL).map(|b| (b.label, b.enabled)), Some((text::FETCHING.into(), false)));
            assert!(event(&Event::Click(ids::INSTALL)) && asked().is_empty() && event(&Event::Click(ids::CLOSE)));
            // Its row not shown: over the rows.
            assert!(event(&Event::Typed(ids::SEARCH, "unit".into())));
            assert!(items_now().contains(&kit::note(&text::downloading("echo tool"))));
            set(PluginsNow { outcome: Some(came("echo", false, text::DOWNLOAD_FAILED)), ..n.clone() });
            refresh();
            assert!(items_now().contains(&kit::warn(text::DOWNLOAD_FAILED)));
            assert!(event(&Event::Click(ids::CLEAR_SEARCH)));
            let items = items_now();
            assert!(!items.contains(&kit::warn(text::DOWNLOAD_FAILED)));
            let rows = offers(&items).0;
            assert_eq!((&rows[0].end, rows[0].under.as_slice()), (&act_of(text::INSTALL, true), [kit::warn(text::DOWNLOAD_FAILED)].as_slice()), "to be tried again");
            // Opened again it is still said if it failed, and no more if it was done.
            for (ok, said) in [(false, 1), (true, 0)] {
                set(PluginsNow { outcome: Some(came("echo", ok, "came")), ..n.clone() });
                forget();
                assert!(create(PageId::PluginStore));
                assert_eq!(offers(&items_now()).0[0].under.len(), said);
            }
            set(PluginsNow { outcome: Some(LastStep { plugin: None, ok: false, text: text::NOT_SAVED.into() }), ..n });
            refresh();
            assert!(items_now().contains(&kit::warn(text::NOT_SAVED)));
        });
    }

    /// 前往管理 names the plug-in of the open row, else the one just installed, and 已安装 chooses it.
    #[test]
    fn manage_goes_to_the_plug_in_on_the_installed_page() {
        let mut n = now();
        n.installed = vec![installed_now("echo", "0.2.0"), installed_now("unit", "1.0.0")];
        n.index = IndexNow::Ready { entries: vec![entry("echo", "0.2.0"), entry("unit", "1.0.0")], age_secs: 1, refresh_failed: None };
        n.outcome = Some(came("echo", true, "x"));
        with_fake(n, || {
            assert!(create(PageId::PluginStore));
            let manage = Event::Click(ids::MANAGE);
            assert_eq!((to_manage(&manage).as_deref(), to_manage(&Event::Click(ids::CLOSE))), (Some("echo"), None));
            assert!(event(&Event::Select(ids::STORE_LIST, 1)));
            let items = items_now();
            assert!(button(&items, ids::INSTALL).is_none() && button(&items, ids::MANAGE).is_some());
            assert_eq!(button(&items, ids::CLOSE).unwrap().label, text::CLOSE);
            assert_eq!(to_manage(&manage).as_deref(), Some("unit"));
            assert!(create(PageId::PluginsInstalled));
            choose_installed("unit");
            assert_eq!(list_rows(&items_now(), ids::INSTALLED_LIST).1, Some(1));
        });
    }

    #[test]
    fn where_plug_ins_come_from_is_said_once() {
        let mut n = now();
        n.installed = vec![installed_now("unit", "1.0.0")];
        n.index = IndexNow::Ready { entries: vec![entry("echo", "0.2.0"), entry("unit", "1.0.0")], age_secs: 1, refresh_failed: None };
        with_fake(n, || {
            assert!(create(PageId::PluginStore));
            let times = || texts(&items_now()).iter().filter(|t| *t == text::SOURCE).count();
            assert_eq!(times(), 1);
            for row in [0, 1] {
                assert!(event(&Event::Select(ids::STORE_LIST, row)));
                assert_eq!(times(), 1, "row {row}");
            }
        });
    }

    #[test]
    fn the_store_page_says_why_it_does_not_connect_and_offers_nothing_then() {
        let said = |line: Item| {
            let items = items_now();
            assert_eq!(flat(&items).iter().filter(|i| **i == line).count(), 1, "{line:?} in {items:?}");
        };
        with_fake(PluginsNow { store_allowed: false, ..now() }, move || {
            assert!(create(PageId::PluginStore));
            assert_eq!(asked(), [], "the switch is off: no fetch");
            said(kit::warn(text::STORE_OFF));
            let items = items_now();
            assert!(!button(&items, ids::REFRESH).unwrap().enabled && button(&items, ids::RETRY).is_none());
            assert!(event(&Event::Click(ids::REFRESH)));
            assert_eq!(asked(), [], "nor on the button");
        });
        // Turned off with a list in hand: the list stays, and offers nothing.
        with_fake(PluginsNow { store_allowed: false, index: IndexNow::Ready { entries: vec![entry("echo", "0.2.0")], age_secs: 1, refresh_failed: None }, ..now() }, move || {
            assert!(create(PageId::PluginStore));
            said(kit::warn(text::STORE_OFF));
            assert_eq!(offers(&items_now()).0[0].end, act_of(text::INSTALL, false));
            assert!(event(&Event::Press(ids::STORE_LIST, 0)));
            assert_eq!(offers(&items_now()).1, None);
            assert!(event(&Event::Select(ids::STORE_LIST, 0)));
            assert!(!button(&items_now(), ids::INSTALL).unwrap().enabled);
            assert!(event(&Event::Click(ids::INSTALL)));
            assert_eq!(asked(), []);
        });
        with_fake(PluginsNow { offline: Some(text::DEV_BUILD.into()), ..now() }, move || {
            assert!(create(PageId::PluginStore));
            assert_eq!(asked(), []);
            said(kit::warn(text::DEV_BUILD));
        });
        with_fake(PluginsNow { index: IndexNow::Fetching, busy: Some(text::LOADING.into()), ..now() }, move || {
            assert!(create(PageId::PluginStore));
            assert_eq!(asked(), [], "a fetch under way: not a second one");
            said(kit::note(text::LOADING));
            assert!(!button(&items_now(), ids::REFRESH).unwrap().enabled);
        });
        with_fake(PluginsNow { index: IndexNow::Failed(text::UNREACHABLE.into()), ..now() }, move || {
            assert!(create(PageId::PluginStore));
            assert_eq!(asked(), [], "a failed fetch is not retried on its own");
            said(kit::warn(text::UNREACHABLE));
            assert_eq!(button(&items_now(), ids::RETRY).unwrap().label, text::RETRY);
            assert!(event(&Event::Click(ids::RETRY)));
            assert_eq!(asked(), [PluginsAct::Refresh], "but on the button");
        });
    }

    #[test]
    fn an_update_is_offered_where_the_index_is_newer_and_a_later_host_is_said() {
        let mut n = now();
        n.installed = vec![installed_now("echo", "0.1.0")];
        with_fake(n, || {
            assert!(create(PageId::PluginStore));
            assert_eq!(asked(), [PluginsAct::Refresh]);
            let row = offers(&items_now()).0.remove(0);
            assert_eq!((row.detail.as_str(), row.end), ("0.1.0 → 0.2.0", act_of(text::UPDATE, true)));
            assert!(event(&Event::Press(ids::STORE_LIST, 0)));
            let b = button(&items_now(), ids::INSTALL).unwrap();
            assert_eq!((b.label.as_str(), b.enabled), (text::CONFIRM_UPDATE, true));
            // A plug-in for a later host API.
            let mut later = entry("future", "1.0.0");
            later.api = ft_plugin_core::API + 1;
            with_live(|l| l.now.index = IndexNow::Ready { entries: vec![later], age_secs: 5, refresh_failed: None });
            assert_eq!(offers(&items_now()).0[0].end, End::Mark(text::NEEDS_NEWER_MARK.into()));
            assert!(event(&Event::Select(ids::STORE_LIST, 0)));
            let items = items_now();
            assert!(button(&items, ids::INSTALL).is_none() && button(&items, ids::CLOSE).is_some());
            assert!(flat(&items).contains(&kit::warn(text::NEEDS_NEWER)));
            assert!(event(&Event::Click(ids::INSTALL)));
            assert_eq!(asked(), [], "there is nothing to install");
        });
    }

    #[test]
    fn paused_builtin_stays_checked_and_can_resume_or_disable() {
        use ft_shot_core::watch::Status;
        with_fake(PluginsNow { shot: Status::Paused, ..now() }, || {
            assert!(create(PageId::PluginsInstalled));
            let checked = || items_now().iter().any(|i| matches!(i, Item::Switch { id: ids::SHOT, label, on: true } if label == "截图与贴图（内置）"));
            assert!(checked());
            let items = items_now();
            assert_eq!(button(&items, ids::RESUME_SHOT).unwrap().label, "已暂停，点此重新启用");
            for id in [ids::REMOVE, ids::UPDATE, ids::SAVE_KEYWORDS] {
                assert!(button(&items, id).is_none());
            }
            assert!(event(&Event::Click(ids::RESUME_SHOT)));
            assert!(checked());
            assert!(button(&items_now(), ids::RESUME_SHOT).is_none());
            assert!(event(&Event::Click(ids::SHOT)));
            assert!(!checked());
            assert_eq!(asked(), [PluginsAct::Shot(true), PluginsAct::Shot(false)]);
        });
    }

    #[test]
    fn the_installed_page_enables_disables_updates_and_removes_after_a_confirm() {
        let mut n = now();
        n.installed = vec![installed_now("echo", "0.1.0"), InstalledNow { update: Some(entry("unit", "1.1.0")), ..installed_now("unit", "1.0.0") }];
        with_fake(n, || {
            assert!(create(PageId::PluginsInstalled));
            assert_eq!(asked(), [], "the installed page opened: no fetch");
            let items = items_now();
            let (rows, selected) = list_rows(&items, ids::INSTALLED_LIST);
            assert_eq!(rows, [("echo tool".to_string(), String::new()), ("unit tool".to_string(), text::UPDATE_MARK.to_string())]);
            assert_eq!(selected, None);
            assert_eq!(button(&items, ids::REMOVE), None);
            // Row 0 chosen: 停用, no update, 移除….
            assert!(event(&Event::Select(ids::INSTALLED_LIST, 0)));
            let items = items_now();
            assert_eq!(button(&items, ids::ENABLE).unwrap().label, text::DISABLE);
            assert!(!button(&items, ids::UPDATE).unwrap().enabled);
            assert!(event(&Event::Click(ids::ENABLE)));
            assert_eq!(asked(), [PluginsAct::Enable("echo".into(), false)]);
            let items = items_now();
            assert_eq!(button(&items, ids::ENABLE).unwrap().label, text::ENABLE);
            assert_eq!(list_rows(&items, ids::INSTALLED_LIST).0[0].1, text::DISABLED_MARK);
            // A plug-in whose state is unknown (the list of plug-ins turned off not read): 状态未知, never shown on,
            // and 停用/启用 not offered.
            with_live(|l| l.now.installed[0].enabled = None);
            let items = items_now();
            assert_eq!(list_rows(&items, ids::INSTALLED_LIST).0[0].1, text::STATE_UNKNOWN_MARK);
            assert!(!button(&items, ids::ENABLE).unwrap().enabled);
            assert!(event(&Event::Click(ids::ENABLE)));
            assert_eq!(asked(), [], "nothing to turn on or off");
            with_live(|l| l.now.installed[0].enabled = Some(false));
            assert!(event(&Event::Click(ids::UPDATE)));
            assert_eq!(asked(), [], "no update for this row: the click does nothing");
            // Row 1: the update button is live.
            assert!(event(&Event::Select(ids::INSTALLED_LIST, 1)));
            assert!(button(&items_now(), ids::UPDATE).unwrap().enabled);
            let t = texts(&items_now());
            assert!(t.contains(&text::SOURCE.to_string()) && t.contains(&text::TRUST.to_string()), "{t:?}");
            assert!(event(&Event::Click(ids::UPDATE)));
            assert_eq!(asked(), [PluginsAct::Install { id: "unit".into(), version: Version::parse("1.1.0").unwrap() }], "it goes on as it did: no second question");
            // 移除… asks first; 取消 takes it back; 移除 does it, and the row is gone with its selection.
            assert!(event(&Event::Click(ids::REMOVE)));
            assert_eq!(asked(), []);
            let items = items_now();
            assert!(items.contains(&kit::warn(&text::confirm_remove("unit tool"))));
            assert!(button(&items, ids::CONFIRM_REMOVE).is_some() && button(&items, ids::CANCEL_REMOVE).is_some());
            assert!(!button(&items, ids::REMOVE).unwrap().enabled);
            assert!(event(&Event::Click(ids::CANCEL_REMOVE)));
            assert_eq!(button(&items_now(), ids::CONFIRM_REMOVE), None);
            assert!(event(&Event::Click(ids::REMOVE)));
            assert!(event(&Event::Click(ids::CONFIRM_REMOVE)));
            assert_eq!(asked(), [PluginsAct::Remove("unit".into())]);
            let items = items_now();
            let (rows, selected) = list_rows(&items, ids::INSTALLED_LIST);
            assert_eq!(rows.len(), 1);
            assert_eq!(selected, None);
            assert_eq!(button(&items, ids::REMOVE), None, "nothing selected: no detail block");
            assert!(texts(&items).contains(&"removed unit".to_string()));
            // 检查插件更新 fetches the index.
            assert!(event(&Event::Click(ids::CHECK_UPDATES)));
            assert_eq!(asked(), [PluginsAct::Refresh]);
        });
    }

    #[test]
    fn keywords_are_saved_on_enter_checked_first_and_put_back_by_default() {
        let mut n = now();
        n.installed = vec![installed_now("echo", "0.1.0")];
        with_fake(n, || {
            assert!(create(PageId::PluginsInstalled));
            assert!(event(&Event::Select(ids::INSTALLED_LIST, 0)));
            let items = items_now();
            assert_eq!(field_value(&items, ids::KEYWORDS).as_deref(), Some("echo"));
            assert!(!button(&items, ids::DEFAULT_KEYWORDS).unwrap().enabled, "the manifest's keywords: nothing to put back");
            assert!(event(&Event::Typed(ids::KEYWORDS, "e 回声, e".into())));
            assert!(event(&Event::Enter(ids::KEYWORDS)));
            assert_eq!(asked(), [], "a repeat is refused before the app hears of it");
            assert!(items_now().contains(&kit::warn(text::KEYWORDS_REFUSED)));
            assert!(event(&Event::Typed(ids::KEYWORDS, "e 回声".into())));
            assert!(event(&Event::Click(ids::SAVE_KEYWORDS)));
            assert_eq!(asked(), [PluginsAct::Keywords("echo".into(), Some(vec!["e".into(), "回声".into()]))]);
            let items = items_now();
            assert!(items.contains(&kit::warn("")), "no refusal");
            assert_eq!(field_value(&items, ids::KEYWORDS).as_deref(), Some("e 回声"));
            assert!(button(&items, ids::DEFAULT_KEYWORDS).unwrap().enabled);
            assert!(event(&Event::Click(ids::DEFAULT_KEYWORDS)));
            assert_eq!(asked(), [PluginsAct::Keywords("echo".into(), None)]);
            assert_eq!(field_value(&items_now(), ids::KEYWORDS).as_deref(), Some("echo"));
            // Esc puts the saved text back without saving.
            assert!(event(&Event::Typed(ids::KEYWORDS, "typed".into())));
            assert!(event(&Event::Escape(ids::KEYWORDS)));
            assert_eq!(asked(), []);
            assert_eq!(field_value(&items_now(), ids::KEYWORDS).as_deref(), Some("echo"));
        });
    }

    #[test]
    fn a_step_under_way_disables_the_buttons_and_a_refresh_keeps_the_selection() {
        let mut n = now();
        n.installed = vec![installed_now("echo", "0.1.0")];
        n.index = IndexNow::Ready { entries: vec![entry("echo", "0.2.0")], age_secs: 1, refresh_failed: None };
        with_fake(n, || {
            assert!(create(PageId::PluginsInstalled));
            assert!(event(&Event::Select(ids::INSTALLED_LIST, 0)));
            set(PluginsNow { busy: Some(text::downloading("echo tool")), ..current().unwrap() });
            refresh();
            let items = items_now();
            assert!(!button(&items, ids::ENABLE).unwrap().enabled && !button(&items, ids::REMOVE).unwrap().enabled && !button(&items, ids::SAVE_KEYWORDS).unwrap().enabled);
            assert!(texts(&items).contains(&text::downloading("echo tool")));
            assert_eq!(list_rows(&items, ids::INSTALLED_LIST).1, Some(0), "the selection survives a refresh");
            assert!(event(&Event::Click(ids::REMOVE)));
            assert_eq!(button(&items_now(), ids::CONFIRM_REMOVE), None, "no confirm while a step runs");
            // The step ended with the plug-in gone: the selection goes with it.
            set(PluginsNow { busy: None, installed: vec![], outcome: Some(came("echo", true, "x")), ..current().unwrap() });
            refresh();
            assert_eq!(list_rows(&items_now(), ids::INSTALLED_LIST).1, None);
        });
    }
    #[test]
    fn an_update_that_starts_to_run_all_the_time_says_so_and_asks_first_on_either_page() {
        let newer = entry_with("echo", "0.2.0", true);
        let mut n = now();
        n.installed = vec![InstalledNow { update: Some(newer.clone()), ..installed_now("echo", "0.1.0") }];
        n.index = IndexNow::Ready { entries: vec![newer.clone()], age_secs: 1, refresh_failed: None };
        let newer = newer.clone();
        with_fake(n, move || {
            // 已安装: that the new version runs all the time, the source and what a plug-in can do, before anything.
            assert!(create(PageId::PluginsInstalled));
            assert!(event(&Event::Select(ids::INSTALLED_LIST, 0)));
            let items = items_now();
            let t = texts(&items);
            assert!(t.contains(&text::BACKGROUND.to_string()) && t.contains(&text::SOURCE.to_string()) && t.contains(&text::TRUST.to_string()), "{t:?}");
            // 更新 asks; nothing is fetched yet.
            assert!(event(&Event::Click(ids::UPDATE)));
            assert_eq!(asked(), []);
            let items = items_now();
            assert!(items.contains(&kit::warn(&text::confirm_update("echo tool", &newer.version))));
            assert!(button(&items, ids::CONFIRM_UPDATE).unwrap().enabled && button(&items, ids::CANCEL_UPDATE).is_some());
            assert!(!button(&items, ids::UPDATE).unwrap().enabled, "no second confirm over the first");
            // 取消 takes it back; 更新 again and 确认更新 installs the version shown.
            assert!(event(&Event::Click(ids::CANCEL_UPDATE)));
            assert_eq!(button(&items_now(), ids::CONFIRM_UPDATE), None);
            assert_eq!(asked(), []);
            assert!(event(&Event::Click(ids::UPDATE)));
            assert!(event(&Event::Click(ids::CONFIRM_UPDATE)));
            assert_eq!(asked(), [PluginsAct::Install { id: "echo".into(), version: newer.version }]);
            assert_eq!(button(&items_now(), ids::CONFIRM_UPDATE), None, "the confirm is gone with the update done");
        });
        let mut n = now();
        n.installed = vec![InstalledNow { update: Some(newer.clone()), ..installed_now("echo", "0.1.0") }];
        n.index = IndexNow::Ready { entries: vec![newer.clone()], age_secs: 1, refresh_failed: None };
        let newer = newer.clone();
        with_fake(n, move || {
            // 商店: the one confirm there is says it too.
            assert!(create(PageId::PluginStore));
            assert_eq!(offers(&items_now()).0[0].tags, [text::BACKGROUND_TAG]);
            assert!(event(&Event::Press(ids::STORE_LIST, 0)));
            assert_eq!(asked(), []);
            let items = items_now();
            assert!(flat(&items).contains(&kit::warn(&text::confirm_update("echo tool", &newer.version))));
            assert!(!texts(&items).contains(&text::BACKGROUND.to_string()), "once");
            // The list is fetched again: the row waits for it. It changed (a newer version listed): the row closes, and
            // installs nothing.
            let was = current().unwrap();
            set(PluginsNow { index: IndexNow::Fetching, ..was.clone() });
            refresh();
            assert!(offers(&items_now()).1.is_none() && event(&Event::Click(ids::INSTALL)) && asked().is_empty());
            set(was.clone());
            refresh();
            assert_eq!(offers(&items_now()).1, Some(0));
            let newest = entry_with("echo", "0.3.0", true);
            set(PluginsNow { installed: vec![InstalledNow { update: Some(newest.clone()), ..installed_now("echo", "0.1.0") }], index: IndexNow::Ready { entries: vec![newest], age_secs: 0, refresh_failed: None }, ..was });
            refresh();
            assert_eq!(offers(&items_now()).1, None);
            assert!(event(&Event::Click(ids::INSTALL)));
            assert_eq!(asked(), []);
        });
    }

    #[test]
    fn a_failed_refresh_keeps_the_list_and_says_it_failed() {
        let mut n = now();
        n.index = IndexNow::Ready { entries: vec![entry("echo", "0.2.0")], age_secs: 60, refresh_failed: Some(text::UNREACHABLE.into()) };
        with_fake(n, || {
            assert!(create(PageId::PluginStore));
            assert_eq!(asked(), [], "a list in hand: not fetched on opening");
            let items = items_now();
            assert!(items.contains(&kit::warn(&text::refresh_failed(text::UNREACHABLE))));
            assert_eq!(offers(&items).0.len(), 1, "the old list stays");
            assert!(button(&items, ids::REFRESH).unwrap().enabled);
            forget();
            assert!(create(PageId::PluginsInstalled));
            assert!(items_now().contains(&kit::warn(&text::refresh_failed(text::UNREACHABLE))), "检查插件更新 failing says so too");
        });
    }

    #[test]
    fn leaving_the_pages_tells_the_app_once_and_only_when_a_page_was_shown() {
        with_fake(now(), || {
            leave();
            assert_eq!(*LEFT.lock().unwrap(), 0, "no 插件 page shown: nothing to stop");
            assert!(create(PageId::PluginStore));
            assert_eq!(asked(), [PluginsAct::Refresh]);
            leave();
            assert_eq!(*LEFT.lock().unwrap(), 1);
            assert!(items_now().is_empty(), "the pages' state is gone");
            leave();
            assert_eq!(*LEFT.lock().unwrap(), 1);
        });
    }

    #[test]
    fn a_plug_in_that_does_not_load_stands_apart_and_offers_reinstall_or_remove() {
        // The index lists it at a version that runs all the time: no update from 0.0.0, no confirm that could come to
        // nothing.
        let listed = entry_with("echo", "0.2.0", true);
        let mut n = now();
        n.installed = vec![installed_now("unit", "1.0.0")];
        n.broken = vec![broken_now("echo", Some(listed.clone()))];
        n.index = IndexNow::Ready { entries: vec![listed.clone(), entry("unit", "1.0.0")], age_secs: 1, refresh_failed: None };
        with_fake(n.clone(), move || {
            assert!(create(PageId::PluginsInstalled));
            let items = items_now();
            let (rows, _) = list_rows(&items, ids::INSTALLED_LIST);
            assert_eq!(rows, [("unit tool".to_string(), String::new()), ("echo".to_string(), text::BROKEN_MARK.to_string())], "after the ones that load");
            assert!(event(&Event::Select(ids::INSTALLED_LIST, 1)));
            let items = items_now();
            let t = texts(&items);
            assert!(items.contains(&kit::warn(&text::broken_line("plugin.json: no"))), "{t:?}");
            assert!(t.contains(&text::reinstall_line(&listed.version)) && t.contains(&text::BACKGROUND.to_string()), "{t:?}");
            assert!(t.contains(&text::SOURCE.to_string()) && t.contains(&text::TRUST.to_string()));
            assert!(!t.iter().any(|t| t.starts_with("版本")), "no version: {t:?}");
            assert_eq!((button(&items, ids::ENABLE), button(&items, ids::UPDATE), field_value(&items, ids::KEYWORDS)), (None, None, None), "nothing to enable, update or name");
            let b = button(&items, ids::REINSTALL).unwrap();
            assert_eq!((b.label.as_str(), b.enabled), (text::REINSTALL, true));
            assert!(button(&items, ids::REMOVE).unwrap().enabled);
            // Clicks on what is not there do nothing.
            for id in [ids::ENABLE, ids::UPDATE, ids::SAVE_KEYWORDS, ids::DEFAULT_KEYWORDS, ids::CONFIRM_UPDATE] {
                assert!(event(&Event::Click(id)));
            }
            assert_eq!(asked(), []);
            // 重新安装 asks the app for the index's version, at once: the page showed what it does.
            assert!(event(&Event::Click(ids::REINSTALL)));
            assert_eq!(asked(), [PluginsAct::Install { id: "echo".into(), version: listed.version }]);
            assert_eq!(list_rows(&items_now(), ids::INSTALLED_LIST).0[1], ("echo tool".to_string(), String::new()), "it loads now, and stays selected");
            assert_eq!(list_rows(&items_now(), ids::INSTALLED_LIST).1, Some(1));
        });
        // 移除 asks first, then removes; the selection goes with the row.
        with_fake(n.clone(), || {
            assert!(create(PageId::PluginsInstalled));
            assert!(event(&Event::Select(ids::INSTALLED_LIST, 1)));
            assert!(event(&Event::Click(ids::REMOVE)));
            let items = items_now();
            assert!(items.contains(&kit::warn(&text::confirm_remove("echo"))));
            assert!(!button(&items, ids::REINSTALL).unwrap().enabled, "not under the confirm");
            assert!(event(&Event::Click(ids::CONFIRM_REMOVE)));
            assert_eq!(asked(), [PluginsAct::Remove("echo".into())]);
            assert_eq!(list_rows(&items_now(), ids::INSTALLED_LIST), (vec![("unit tool".to_string(), String::new())], None));
        });
        // The store page: a reinstall, never an update.
        with_fake(n.clone(), || {
            assert!(create(PageId::PluginStore));
            let row = offers(&items_now()).0.remove(0);
            assert_eq!((row.detail.as_str(), row.tags, row.end), ("0.2.0", vec![text::BACKGROUND_TAG.to_string(), text::BROKEN_MARK.to_string()], act_of(text::REINSTALL, true)));
            assert!(event(&Event::Press(ids::STORE_LIST, 0)));
            let items = flat(&items_now());
            assert!(items.contains(&kit::warn(&text::broken_line("plugin.json: no"))) && items.contains(&kit::text(text::BACKGROUND)));
            let b = button(&items, ids::INSTALL).unwrap();
            assert_eq!((b.label.as_str(), b.enabled), (text::CONFIRM_REINSTALL, true));
            assert!(event(&Event::Click(ids::INSTALL)));
            assert_eq!(asked(), [PluginsAct::Install { id: "echo".into(), version: Version::parse("0.2.0").unwrap() }]);
        });
        // Nothing to reinstall: the line says why, and 移除 is the one button. No list yet; a list without it; a
        // list whose version this build does not run.
        let mut later = entry("echo", "1.0.0");
        later.api = ft_plugin_core::API + 1;
        let cases = [
            (IndexNow::NotFetched, None, kit::note(text::REINSTALL_NEEDS_LIST)),
            (IndexNow::Ready { entries: vec![entry("unit", "1.0.0")], age_secs: 1, refresh_failed: None }, None, kit::note(text::NOT_IN_STORE)),
            (IndexNow::Ready { entries: vec![later.clone()], age_secs: 1, refresh_failed: None }, Some(later), kit::warn(text::NEEDS_NEWER)),
        ];
        for (index, listed, line) in cases {
            let n = PluginsNow { index, broken: vec![broken_now("echo", listed)], ..now() };
            with_fake(n, move || {
                assert!(create(PageId::PluginsInstalled));
                assert!(event(&Event::Select(ids::INSTALLED_LIST, 0)));
                let items = items_now();
                assert!(items.contains(&line), "{line:?} in {items:?}");
                assert_eq!(button(&items, ids::REINSTALL), None);
                assert!(button(&items, ids::REMOVE).unwrap().enabled);
                assert!(event(&Event::Click(ids::REINSTALL)));
                assert_eq!(asked(), []);
            });
        }
    }

    #[test]
    fn a_plug_in_for_an_earlier_finaltools_offers_an_update_and_one_nobody_updated_is_not_installed() {
        let mut n = now();
        n.broken = vec![BrokenNow { outdated: true, ..broken_now("echo", Some(entry("echo", "0.2.0"))) }];
        let mut old = entry("unit", "1.0.0");
        old.api = ft_plugin_core::API - 1;
        n.index = IndexNow::Ready { entries: vec![entry("echo", "0.2.0"), old], age_secs: 1, refresh_failed: None };
        with_fake(n.clone(), || {
            assert!(create(PageId::PluginsInstalled));
            assert_eq!(list_rows(&items_now(), ids::INSTALLED_LIST).0, [("echo".to_string(), text::OUTDATED_MARK.to_string())]);
            assert!(event(&Event::Select(ids::INSTALLED_LIST, 0)));
            let items = items_now();
            assert!(items.contains(&kit::warn(text::OUTDATED)) && texts(&items).contains(&text::update_line(&Version::parse("0.2.0").unwrap())));
            assert_eq!(button(&items, ids::REINSTALL).unwrap().label, text::UPDATE);
            assert!(event(&Event::Click(ids::REINSTALL)));
            assert_eq!(asked(), [PluginsAct::Install { id: "echo".into(), version: Version::parse("0.2.0").unwrap() }]);
        });
        with_fake(n, || {
            assert!(create(PageId::PluginStore));
            let row = offers(&items_now()).0.remove(0);
            assert_eq!((row.tags, row.end), (vec![text::OUTDATED_MARK.to_string()], act_of(text::UPDATE, true)));
            assert_eq!(offers(&items_now()).0[1].end, End::Mark(text::NOT_UPDATED_MARK.into()));
            assert!(event(&Event::Select(ids::STORE_LIST, 1)));
            let items = items_now();
            assert!(flat(&items).contains(&kit::warn(text::NOT_UPDATED)) && button(&items, ids::INSTALL).is_none());
            assert!(event(&Event::Click(ids::INSTALL)));
            assert_eq!(asked(), []);
        });
    }

    #[test]
    fn an_update_of_one_for_an_earlier_finaltools_that_starts_to_run_all_the_time_asks_first() {
        let newer = entry_with("echo", "0.2.0", true);
        let mut n = now();
        n.broken = vec![BrokenNow { outdated: true, ..broken_now("echo", Some(newer.clone())) }];
        n.index = IndexNow::Ready { entries: vec![newer.clone()], age_secs: 1, refresh_failed: None };
        let version = newer.version;
        with_fake(n.clone(), move || {
            assert!(create(PageId::PluginsInstalled));
            assert!(event(&Event::Select(ids::INSTALLED_LIST, 0)));
            assert!(event(&Event::Click(ids::REINSTALL)));
            assert_eq!(asked(), []);
            refresh();
            let items = items_now();
            assert!(items.contains(&kit::warn(&text::confirm_update("echo tool", &version))));
            assert!(!button(&items, ids::REINSTALL).unwrap().enabled);
            assert!(event(&Event::Click(ids::CONFIRM_UPDATE)));
            assert_eq!(asked(), [PluginsAct::Install { id: "echo".into(), version }]);
        });
        with_fake(n, move || {
            assert!(create(PageId::PluginStore));
            assert!(event(&Event::Press(ids::STORE_LIST, 0)));
            assert!(flat(&items_now()).contains(&kit::warn(&text::confirm_update("echo tool", &version))));
            assert!(event(&Event::Click(ids::INSTALL)));
            assert_eq!(asked(), [PluginsAct::Install { id: "echo".into(), version }]);
        });
    }

    #[test]
    fn that_a_plug_in_runs_all_the_time_is_said_once() {
        for (runs, will, times) in [(true, None, 0), (true, Some(true), 1), (true, Some(false), 0), (false, Some(true), 1), (false, Some(false), 0)] {
            let mut n = now();
            n.installed = vec![InstalledNow { background: runs, update: will.map(|b| entry_with("echo", "0.2.0", b)), ..installed_now("echo", "0.1.0") }];
            with_fake(n, move || {
                assert!(create(PageId::PluginsInstalled));
                assert!(event(&Event::Select(ids::INSTALLED_LIST, 0)));
                assert_eq!(texts(&items_now()).iter().filter(|t| *t == text::BACKGROUND).count(), times, "{runs} {will:?}");
                // Of the one installed the switch says it.
                assert_eq!(items_now().contains(&kit::switch(ids::STAYS, text::STAYS, true)), runs, "{runs} {will:?}");
            });
        }
    }

    #[test]
    fn what_runs_shows_its_memory_and_can_be_ended() {
        let mut n = now();
        n.installed = vec![InstalledNow { background: true, running: true, memory: Some(3 << 19), ..installed_now("echo", "0.1.0") }, installed_now("unit", "0.1.0")];
        with_fake(n, || {
            assert!(create(PageId::PluginsInstalled));
            assert!(event(&Event::Select(ids::INSTALLED_LIST, 0)));
            assert!(texts(&items_now()).contains(&"正在运行，占用内存 1.5 MB。".to_string()));
            assert!(event(&Event::Click(ids::END)));
            assert_eq!(asked(), [PluginsAct::End("echo".into())]);
            assert!(texts(&items_now()).contains(&text::NOT_RUNNING.to_string()) && button(&items_now(), ids::END).is_none());
            assert!(event(&Event::Click(ids::END)));
            assert_eq!(asked(), [], "there is nothing to end");
            assert!(event(&Event::Click(ids::STAYS)));
            assert_eq!(asked(), [PluginsAct::Background("echo".into(), false)]);
            assert!(!texts(&items_now()).contains(&text::NOT_RUNNING.to_string()));
            // One that has a panel alone has neither.
            assert!(event(&Event::Select(ids::INSTALLED_LIST, 1)));
            assert!(event(&Event::Click(ids::STAYS)) && event(&Event::Click(ids::END)));
            assert_eq!(asked(), []);
        });
    }

    #[test]
    fn the_page_is_drawn_again_only_when_what_it_shows_changed() {
        let mut n = now();
        n.installed = vec![InstalledNow { running: true, memory: Some(1), ..installed_now("echo", "0.1.0") }];
        with_fake(n, || {
            assert!(create(PageId::PluginsInstalled));
            assert!(!look());
            let mut n = current().unwrap();
            n.installed[0].memory = Some(2);
            set(n);
            assert!(look() && !look());
        });
    }

    #[test]
    fn a_folder_made_by_hand_says_what_a_plug_in_can_do_until_it_is_allowed() {
        let mut n = now();
        n.installed = vec![InstalledNow { hand_made: true, may_run: false, ..installed_now("echo", "0.1.0") }];
        with_fake(n, || {
            assert!(create(PageId::PluginsInstalled));
            assert_eq!(list_rows(&items_now(), ids::INSTALLED_LIST).0[0].1, text::HAND_MADE_MARK);
            assert!(event(&Event::Select(ids::INSTALLED_LIST, 0)));
            let items = items_now();
            assert!(texts(&items).contains(&text::HAND_MADE.to_string()) && items.contains(&kit::warn(text::TRUST)));
            assert!(event(&Event::Click(ids::ALLOW)));
            assert_eq!(asked(), [PluginsAct::Allow { id: "echo".into(), place: "1".into() }]);
            let items = items_now();
            assert_eq!((button(&items, ids::ALLOW), list_rows(&items, ids::INSTALLED_LIST).0[0].1.as_str()), (None, ""));
            assert!(texts(&items).contains(&text::HAND_MADE.to_string()), "it still says where it came from");
            assert!(event(&Event::Click(ids::ALLOW)));
            assert_eq!(asked(), []);
        });
    }

    /// Every enabled button of the two pages comes to something: an act asked of the app, or a confirm opened (whose
    /// own buttons act). Every page state the tests above set up, every row selected, every button pressed.
    #[test]
    fn every_enabled_button_comes_to_something() {
        let newer = entry_with("echo", "0.2.0", true);
        let mut n = now();
        n.installed = vec![InstalledNow { update: Some(newer.clone()), ..installed_now("echo", "0.1.0") }, InstalledNow { custom_keywords: true, enabled: None, hand_made: true, may_run: false, ..installed_now("unit", "1.0.0") }];
        n.broken = vec![BrokenNow { outdated: true, ..broken_now("gone", Some(entry("gone", "1.0.0"))) }, broken_now("lost", None)];
        n.index = IndexNow::Ready { entries: vec![newer, entry("unit", "1.0.0"), entry("gone", "1.0.0"), entry("new", "1.0.0")], age_secs: 1, refresh_failed: None };
        fn list_of(page: PageId) -> Id {
            if page == PageId::PluginStore { ids::STORE_LIST } else { ids::INSTALLED_LIST }
        }
        fn enabled_buttons() -> Vec<Id> {
            flat(&items_now()).into_iter().filter_map(|i| if let Item::Buttons(b) = i { Some(b) } else { None }).flatten().filter(|b| b.enabled).map(|b| b.id).collect()
        }
        let mut pressed = 0;
        for page in [PageId::PluginStore, PageId::PluginsInstalled] {
            for row in 0..4 {
                with_fake(n.clone(), move || {
                    assert!(create(page));
                    assert!(event(&Event::Select(list_of(page), row)));
                    *ENABLED.lock().unwrap() = enabled_buttons();
                });
                let all = std::mem::take(&mut *ENABLED.lock().unwrap());
                for id in all {
                    with_fake(n.clone(), move || {
                        assert!(create(page));
                        asked();
                        assert!(event(&Event::Select(list_of(page), row)));
                        assert!(event(&Event::Click(id)));
                        let opened = with_live(|l| l.confirm_update.is_some() || l.confirm_remove.is_some()).unwrap_or(false);
                        let closed = id == ids::CLOSE && offers(&items_now()).1.is_none();
                        let goes = to_manage(&Event::Click(id)).is_some();
                        assert!(!asked().is_empty() || opened || closed || goes, "{page:?} row {row}: button {id} came to nothing");
                        // A confirm's own buttons act too.
                        for confirm in enabled_buttons().into_iter().filter(|b| *b == ids::CONFIRM_UPDATE || *b == ids::CONFIRM_REMOVE) {
                            assert!(event(&Event::Click(confirm)));
                            assert!(!asked().is_empty(), "{page:?} row {row}: the confirm {confirm} came to nothing");
                        }
                    });
                    pressed += 1;
                }
            }
        }
        assert!(pressed >= 20, "{pressed} buttons pressed");
    }

    /// The enabled buttons one pass of [`every_enabled_button_comes_to_something`] found.
    static ENABLED: Mutex<Vec<Id>> = Mutex::new(Vec::new());

    #[test]
    fn the_keywords_field_follows_an_update_unless_typed_in() {
        let mut n = now();
        n.installed = vec![installed_now("echo", "0.1.0")];
        with_fake(n, || {
            assert!(create(PageId::PluginsInstalled));
            assert!(event(&Event::Select(ids::INSTALLED_LIST, 0)));
            assert_eq!(field_value(&items_now(), ids::KEYWORDS).as_deref(), Some("echo"));
            // An update brought new default keywords.
            set(PluginsNow { installed: vec![InstalledNow { keywords: vec!["echo".into(), "回声".into()], ..installed_now("echo", "0.2.0") }], ..current().unwrap() });
            refresh();
            assert_eq!(field_value(&items_now(), ids::KEYWORDS).as_deref(), Some("echo 回声"));
            // What the person is typing is not replaced.
            assert!(event(&Event::Typed(ids::KEYWORDS, "mine".into())));
            set(PluginsNow { installed: vec![InstalledNow { keywords: vec!["e3".into()], ..installed_now("echo", "0.3.0") }], ..current().unwrap() });
            refresh();
            assert_eq!(with_live(|l| l.keywords.text().to_string()).as_deref(), Some("mine"));
            assert_eq!(field_value(&items_now(), ids::KEYWORDS).as_deref(), Some("echo 回声"), "the field is not shown anew");
        });
    }
}
