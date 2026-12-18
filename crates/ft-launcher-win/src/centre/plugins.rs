//! The 插件 function's two pages: 商店 (search, the list, a plug-in's details, install or update) and 已安装 (enable
//! or disable, update, remove, the trigger keywords). As every page, these hold no value of their own: what they
//! show comes from the app through [`PluginsHooks`] ([`PluginsNow`]), and what the person does goes back as a
//! [`PluginsAct`], answered with the values as they stand after it. A network step the app starts (the index, a
//! package) reports later through [`super::plugins_changed`], and the page reads the values again.
//!
//! The page's own state is what the person has in hand here: the search text, the selected row of each list, the
//! keywords typed and not saved, and a removal waiting for its confirm (an inline row whose 取消 gets the keyboard,
//! SAFE-404).

use std::cell::RefCell;

use ft_plugin_core::manifest::Files;
use ft_plugin_core::version::Version;
use ft_plugin_store::catalog::{self, Standing};
use ft_plugin_store::index::Entry;
use ft_plugin_store::record::{check_keywords, join_keywords, parse_keywords};
use ft_plugin_store::text;

use super::kit::{self, Event, FieldText, Id, Item, Row};
use super::page::PageId;

/// The controls' ids.
pub mod ids {
    use super::Id;
    pub const SEARCH: Id = 1601;
    pub const STORE_LIST: Id = 1602;
    pub const REFRESH: Id = 1603;
    pub const INSTALL: Id = 1604;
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
}

/// The index as the app holds it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IndexNow {
    /// Never fetched in this run.
    NotFetched,
    Fetching,
    Ready { entries: Vec<Entry>, age_secs: u64 },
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
    pub enabled: bool,
    pub files: Files,
    pub net: Vec<String>,
    /// A newer version the index offers.
    pub update: Option<Version>,
    /// The folder does not load: why.
    pub broken: Option<String>,
}

/// What the two pages show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginsNow {
    pub store_allowed: bool,
    /// Why this build never connects, if it never does (a development build, no key); the store page says it.
    pub offline: Option<String>,
    pub index: IndexNow,
    pub installed: Vec<InstalledNow>,
    /// A step under way, as a line; nothing else is started while it is.
    pub busy: Option<String>,
    /// What the last step came to.
    pub line: String,
}

/// What the person asked of the app.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PluginsAct {
    /// Fetch the index (the store page opened, 刷新, 检查插件更新).
    Refresh,
    /// Install or update the plug-in the index lists under this id.
    Install(String),
    Remove(String),
    Enable(String, bool),
    /// The person's keywords, or `None` for the manifest's.
    Keywords(String, Option<Vec<String>>),
}

#[derive(Clone, Copy)]
pub struct PluginsHooks {
    /// The values the pages show now; `None` before the app's service started.
    pub current: fn() -> Option<PluginsNow>,
    pub act: fn(PluginsAct) -> PluginsNow,
}

struct Live {
    page: PageId,
    now: PluginsNow,
    query: FieldText,
    store_selected: Option<String>,
    installed_selected: Option<String>,
    keywords: FieldText,
    /// The id whose removal waits for its confirm.
    confirm_remove: Option<String>,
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
    let mut live = Live { page: id, now, query: FieldText::new(), store_selected: None, installed_selected: None, keywords: FieldText::new(), confirm_remove: None, keywords_line: String::new() };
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
    with_live(|l| l.now = now);
    settle_selection();
}

pub fn forget() {
    LIVE.with(|l| *l.borrow_mut() = None);
}

/// One act through the hooks; the answer is what the pages show.
fn act(a: PluginsAct) {
    let Some(h) = hooks() else { return };
    let now = (h.act)(a);
    with_live(|l| l.now = now);
    settle_selection();
}

/// A row that is gone (removed) is no longer selected, and a confirm does not outlive its row or a step begun.
fn settle_selection() {
    with_live(|l| {
        if let Some(id) = &l.installed_selected {
            if !l.now.installed.iter().any(|p| &p.id == id) {
                l.installed_selected = None;
                l.confirm_remove = None;
                l.keywords.show("");
            }
        }
        if l.confirm_remove.is_some() && l.now.busy.is_some() {
            l.confirm_remove = None;
        }
    });
}

/// The keywords of the selected installed plug-in as the field shows them.
fn shown_keywords(l: &Live) -> String {
    l.installed_selected.as_ref().and_then(|id| l.now.installed.iter().find(|p| &p.id == id)).map(|p| join_keywords(&p.keywords)).unwrap_or_default()
}

/// The store rows for the search as typed, in the index's order, each standing against the installed list as the
/// app shows it.
fn store_rows(now: &PluginsNow, query: &str) -> Vec<(Entry, Standing)> {
    let IndexNow::Ready { entries, .. } = &now.index else { return Vec::new() };
    entries
        .iter()
        .filter(|e| catalog::found(e, query))
        .map(|e| {
            let standing = match now.installed.iter().find(|p| p.id == e.id) {
                Some(p) if p.version < e.version && e.runnable() => Standing::Updatable { installed: p.version },
                Some(p) => Standing::Installed(p.version),
                None if e.runnable() => Standing::Available,
                None => Standing::NeedsNewerHost,
            };
            (e.clone(), standing)
        })
        .collect()
}

fn mark(standing: &Standing) -> &'static str {
    match standing {
        Standing::Available => "",
        Standing::NeedsNewerHost => text::NEEDS_NEWER,
        Standing::Installed(_) => text::INSTALLED_MARK,
        Standing::Updatable { .. } => text::UPDATE_MARK,
    }
}

/// The selected store entry's row: the row chosen, if it is still among the rows shown.
fn store_selection(rows: &[(Entry, Standing)], selected: &Option<String>) -> Option<usize> {
    selected.as_ref().and_then(|id| rows.iter().position(|(e, _)| &e.id == id))
}

fn installed_selection(now: &PluginsNow, selected: &Option<String>) -> Option<usize> {
    selected.as_ref().and_then(|id| now.installed.iter().position(|p| &p.id == id))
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
            with_live(|l| l.query.typed(text.clone()));
            true
        }
        Event::Escape(ids::SEARCH) => {
            with_live(|l| l.query.show(""));
            true
        }
        Event::Select(ids::STORE_LIST, row) => {
            with_live(|l| {
                let rows = store_rows(&l.now, l.query.text());
                l.store_selected = rows.get(*row).map(|(e, _)| e.id.clone());
            });
            true
        }
        Event::Click(ids::REFRESH) => {
            if with_live(|l| can_connect(&l.now)).unwrap_or(false) {
                act(PluginsAct::Refresh);
            }
            true
        }
        Event::Click(ids::INSTALL) => {
            let id = with_live(|l| {
                if !can_connect(&l.now) {
                    return None;
                }
                let rows = store_rows(&l.now, l.query.text());
                store_selection(&rows, &l.store_selected).and_then(|i| rows.get(i)).filter(|(_, s)| matches!(s, Standing::Available | Standing::Updatable { .. })).map(|(e, _)| e.id.clone())
            })
            .flatten();
            if let Some(id) = id {
                act(PluginsAct::Install(id));
            }
            true
        }
        _ => false,
    }
}

/// Whether a network step may start now: the switch on, a build that connects, no step under way.
fn can_connect(now: &PluginsNow) -> bool {
    now.store_allowed && now.offline.is_none() && now.busy.is_none()
}

fn installed_event(event: &Event) -> bool {
    let selected = || with_live(|l| l.installed_selected.clone()).flatten();
    let free = || with_live(|l| l.now.busy.is_none()).unwrap_or(false);
    match event {
        Event::Select(ids::INSTALLED_LIST, row) => {
            with_live(|l| {
                let chosen = l.now.installed.get(*row).map(|p| p.id.clone());
                if chosen != l.installed_selected {
                    l.installed_selected = chosen;
                    l.confirm_remove = None;
                    l.keywords_line.clear();
                    let shown = shown_keywords(l);
                    l.keywords.show(&shown);
                }
            });
            true
        }
        Event::Click(ids::CHECK_UPDATES) => {
            if with_live(|l| can_connect(&l.now)).unwrap_or(false) {
                act(PluginsAct::Refresh);
            }
            true
        }
        Event::Click(ids::ENABLE) => {
            if let Some(id) = selected().filter(|_| free()) {
                let on = with_live(|l| l.now.installed.iter().find(|p| p.id == id).filter(|p| p.broken.is_none()).map(|p| p.enabled)).flatten();
                if let Some(on) = on {
                    act(PluginsAct::Enable(id, !on));
                }
            }
            true
        }
        Event::Click(ids::UPDATE) => {
            let id = with_live(|l| l.installed_selected.clone().filter(|id| can_connect(&l.now) && l.now.installed.iter().any(|p| &p.id == id && p.update.is_some()))).flatten();
            if let Some(id) = id {
                act(PluginsAct::Install(id));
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
            if free() {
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
            if let Some(id) = selected().filter(|_| free()) {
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
    act(PluginsAct::Keywords(id.clone(), Some(words)));
    with_live(|l| {
        let saved = l.now.installed.iter().any(|p| p.id == id && p.custom_keywords);
        l.keywords_line = if saved { String::new() } else { l.now.line.clone() };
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
    out.push(kit::note(text::SOURCE));
    out.push(l.query.wide(ids::SEARCH, "", text::SEARCH));
    out.push(kit::buttons([kit::button_if(ids::REFRESH, text::REFRESH, can_connect(now))]));
    let (status, warn) = store_status(now);
    out.push(if warn { kit::warn(&status) } else { kit::note(&status) });
    let rows = store_rows(now, l.query.text());
    let empty = match &now.index {
        IndexNow::Ready { entries, .. } if entries.is_empty() => text::EMPTY_STORE,
        IndexNow::Ready { .. } => text::NO_MATCH,
        _ => "",
    };
    let selected = store_selection(&rows, &l.store_selected);
    out.push(Item::List {
        id: ids::STORE_LIST,
        rows: rows.iter().map(|(e, s)| Row { first: e.name.clone(), second: format!("{} · {} · {}", e.version, e.author, e.description), mark: mark(s).to_string() }).collect(),
        selected,
        visible: 6,
        two_lines: true,
        empty: empty.to_string(),
        sortable: false,
    });
    if let Some((e, standing)) = selected.and_then(|i| rows.get(i)) {
        out.push(Item::Gap);
        out.push(kit::heading(&e.name));
        out.push(kit::text(&match standing {
            Standing::Updatable { installed } => text::version_update_line(installed, &e.version),
            Standing::Installed(v) if *v != e.version => text::version_installed_newer(v, &e.version),
            _ => text::version_line(&e.version),
        }));
        out.push(kit::text(&text::author_line(&e.author)));
        if !e.description.is_empty() {
            out.push(kit::text(&e.description));
        }
        out.push(kit::note(&text::keywords_line(&e.keywords)));
        out.push(kit::text(&text::permissions_line(e.files, &e.net)));
        out.push(kit::note(text::SANDBOX));
        let (label, can) = match standing {
            Standing::Available => (text::INSTALL, true),
            Standing::Updatable { .. } => (text::UPDATE, true),
            Standing::Installed(_) | Standing::NeedsNewerHost => (text::INSTALL, false),
        };
        out.push(kit::buttons([kit::button_if(ids::INSTALL, label, can && can_connect(now))]));
        if *standing == Standing::NeedsNewerHost {
            out.push(kit::warn(text::NEEDS_NEWER));
        }
    } else if !rows.is_empty() {
        out.push(kit::note(text::PICK_ONE));
    }
    out.push(kit::text(now.busy.as_deref().unwrap_or(&now.line)));
}

fn installed_items(l: &Live, out: &mut Vec<Item>) {
    let now = &l.now;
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
                let mark = if p.broken.is_some() {
                    text::BROKEN_MARK
                } else if !p.enabled {
                    text::DISABLED_MARK
                } else if p.update.is_some() {
                    text::UPDATE_MARK
                } else {
                    ""
                };
                Row { first: p.name.clone(), second: format!("{} · {}", p.version, p.author), mark: mark.to_string() }
            })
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
            Some(v) => text::version_update_line(&p.version, v),
            None => text::version_line(&p.version),
        }));
        out.push(kit::text(&text::author_line(&p.author)));
        if !p.description.is_empty() {
            out.push(kit::text(&p.description));
        }
        out.push(kit::text(&text::permissions_line(p.files, &p.net)));
        if let Some(why) = &p.broken {
            out.push(kit::warn(&text::broken_line(why)));
        }
        let free = now.busy.is_none();
        out.push(l.keywords.wide(ids::KEYWORDS, text::KEYWORDS, ""));
        out.push(kit::buttons([kit::button_if(ids::SAVE_KEYWORDS, text::SAVE_KEYWORDS, free), kit::button_if(ids::DEFAULT_KEYWORDS, text::DEFAULT_KEYWORDS, free && p.custom_keywords)]));
        out.push(kit::warn(&l.keywords_line));
        let confirming = l.confirm_remove.as_deref() == Some(p.id.as_str());
        out.push(kit::buttons([
            kit::button_if(ids::ENABLE, if p.enabled { text::DISABLE } else { text::ENABLE }, free && p.broken.is_none()),
            kit::button_if(ids::UPDATE, text::UPDATE, p.update.is_some() && can_connect(now)),
            kit::button_if(ids::REMOVE, text::REMOVE, free && !confirming),
        ]));
        if confirming {
            out.push(kit::warn(&text::confirm_remove(&p.name)));
            out.push(kit::buttons([kit::button(ids::CONFIRM_REMOVE, text::CONFIRM_REMOVE), kit::button(ids::CANCEL_REMOVE, text::CANCEL)]));
        }
    }
    out.push(kit::text(now.busy.as_deref().unwrap_or(&now.line)));
}

/// Test builds only: the page's own state, `plugins_page\t<page>\t<search>\t<store row>\t<installed row>`.
#[cfg(feature = "desktop-tests")]
pub fn test_lines() -> String {
    with_live(|l| format!("plugins_page\t{:?}\t{}\t{}\t{}\n", l.page, l.query.text(), l.store_selected.as_deref().unwrap_or("-"), l.installed_selected.as_deref().unwrap_or("-"))).unwrap_or_default()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::sync::Mutex;

    /// The app as a test has it: what it shows, and what was asked of it.
    static ASKED: Mutex<Vec<PluginsAct>> = Mutex::new(Vec::new());
    static NOW: Mutex<Option<PluginsNow>> = Mutex::new(None);
    /// One test at a time on the shared fake.
    static ONE: Mutex<()> = Mutex::new(());

    pub(crate) fn entry(id: &str, version: &str) -> Entry {
        let f = ft_plugin_store::index::EntryFile {
            id: id.into(),
            name: format!("{id} tool"),
            version: version.into(),
            author: "FinalTools".into(),
            description: "A test plug-in.".into(),
            api: ft_plugin_core::API,
            keywords: vec![id.into()],
            permissions: ft_plugin_core::manifest::Permissions { files: vec![ft_plugin_core::manifest::FileAccess::Read], net: vec![] },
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
            enabled: true,
            files: Files { read: true, write: false },
            net: vec![],
            update: None,
            broken: None,
        }
    }

    pub(crate) fn now() -> PluginsNow {
        PluginsNow { store_allowed: true, offline: None, index: IndexNow::NotFetched, installed: vec![], busy: None, line: String::new() }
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
            PluginsAct::Refresh => n.index = IndexNow::Ready { entries: vec![entry("echo", "0.2.0"), entry("unit", "1.0.0")], age_secs: 0 },
            PluginsAct::Install(id) => {
                n.installed.retain(|p| p.id != id);
                n.installed.push(installed_now(&id, if id == "echo" { "0.2.0" } else { "1.0.0" }));
                n.line = format!("installed {id}");
            }
            PluginsAct::Remove(id) => {
                n.installed.retain(|p| p.id != id);
                n.line = format!("removed {id}");
            }
            PluginsAct::Enable(id, on) => {
                if let Some(p) = n.installed.iter_mut().find(|p| p.id == id) {
                    p.enabled = on;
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
        std::thread::spawn(move || {
            install(PluginsHooks { current, act: fake_act });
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

    fn list_empty(items: &[Item], id: Id) -> String {
        items
            .iter()
            .find_map(|i| match i {
                Item::List { id: l, empty, .. } if *l == id => Some(empty.clone()),
                _ => None,
            })
            .expect("the list")
    }

    fn button(items: &[Item], id: Id) -> Option<kit::Button> {
        items.iter().find_map(|i| match i {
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
        items
            .iter()
            .filter_map(|i| match i {
                Item::Text { text, .. } | Item::Heading(text) => Some(text.clone()),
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
            let (rows, selected) = list_rows(&items, ids::STORE_LIST);
            assert_eq!(rows, [("echo tool".to_string(), String::new()), ("unit tool".to_string(), String::new())]);
            assert_eq!(selected, None);
            assert!(texts(&items).contains(&text::PICK_ONE.to_string()));
            assert_eq!(button(&items, ids::INSTALL), None, "no row chosen: no install button");
            // Opened again with the index in hand: no second fetch.
            forget();
            assert!(create(PageId::PluginStore));
            assert_eq!(asked(), []);
            // A search narrows the rows live; Esc clears it.
            assert!(event(&Event::Typed(ids::SEARCH, "UNIT".into())));
            assert_eq!(list_rows(&items_now(), ids::STORE_LIST).0.len(), 1);
            assert!(event(&Event::Typed(ids::SEARCH, "zzz".into())));
            let items = items_now();
            assert_eq!(list_rows(&items, ids::STORE_LIST).0.len(), 0);
            assert_eq!(list_empty(&items, ids::STORE_LIST), text::NO_MATCH);
            assert!(event(&Event::Escape(ids::SEARCH)));
            assert_eq!(list_rows(&items_now(), ids::STORE_LIST).0.len(), 2);
            // A row chosen: its details, the permissions, the sandbox note and 安装.
            assert!(event(&Event::Select(ids::STORE_LIST, 0)));
            let items = items_now();
            let t = texts(&items);
            assert!(t.contains(&"echo tool".to_string()) && t.contains(&"版本 0.2.0".to_string()) && t.contains(&"作者：FinalTools".to_string()), "{t:?}");
            assert!(t.contains(&"权限：读取你交给它的文件".to_string()) && t.contains(&text::SANDBOX.to_string()), "{t:?}");
            let b = button(&items, ids::INSTALL).unwrap();
            assert_eq!((b.label.as_str(), b.enabled), (text::INSTALL, true));
            assert!(event(&Event::Click(ids::INSTALL)));
            assert_eq!(asked(), [PluginsAct::Install("echo".into())]);
            let items = items_now();
            assert_eq!(list_rows(&items, ids::STORE_LIST).0[0].1, text::INSTALLED_MARK);
            assert!(!button(&items, ids::INSTALL).unwrap().enabled, "installed at this version: nothing to install");
            assert!(texts(&items).contains(&"installed echo".to_string()), "the app's line shows");
            assert!(event(&Event::Click(ids::INSTALL)));
            assert_eq!(asked(), [], "a disabled button's click installs nothing");
            // A refresh on the button.
            assert!(event(&Event::Click(ids::REFRESH)));
            assert_eq!(asked(), [PluginsAct::Refresh]);
        });
    }

    #[test]
    fn the_store_page_says_why_it_does_not_connect_and_offers_nothing_then() {
        with_fake(PluginsNow { store_allowed: false, ..now() }, || {
            assert!(create(PageId::PluginStore));
            assert_eq!(asked(), [], "the switch is off: no fetch");
            let items = items_now();
            assert!(items.contains(&kit::warn(text::STORE_OFF)));
            assert!(!button(&items, ids::REFRESH).unwrap().enabled);
            assert!(event(&Event::Click(ids::REFRESH)));
            assert_eq!(asked(), [], "nor on the button");
        });
        with_fake(PluginsNow { offline: Some(text::DEV_BUILD.into()), ..now() }, || {
            assert!(create(PageId::PluginStore));
            assert_eq!(asked(), []);
            assert!(items_now().contains(&kit::warn(text::DEV_BUILD)));
        });
        with_fake(PluginsNow { index: IndexNow::Fetching, busy: Some(text::LOADING.into()), ..now() }, || {
            assert!(create(PageId::PluginStore));
            assert_eq!(asked(), [], "a fetch under way: not a second one");
            let items = items_now();
            assert!(items.contains(&kit::note(text::LOADING)));
            assert!(!button(&items, ids::REFRESH).unwrap().enabled);
        });
        with_fake(PluginsNow { index: IndexNow::Failed(text::UNREACHABLE.into()), ..now() }, || {
            assert!(create(PageId::PluginStore));
            assert_eq!(asked(), [], "a failed fetch is not retried on its own");
            assert!(items_now().contains(&kit::warn(text::UNREACHABLE)));
            assert!(event(&Event::Click(ids::REFRESH)));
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
            assert!(event(&Event::Select(ids::STORE_LIST, 0)));
            let items = items_now();
            assert_eq!(list_rows(&items, ids::STORE_LIST).0[0].1, text::UPDATE_MARK);
            let b = button(&items, ids::INSTALL).unwrap();
            assert_eq!((b.label.as_str(), b.enabled), (text::UPDATE, true));
            assert!(texts(&items).contains(&"已安装 0.1.0，可更新到 0.2.0".to_string()));
            // A plug-in for a later host API.
            let mut later = entry("future", "1.0.0");
            later.api = ft_plugin_core::API + 1;
            with_live(|l| l.now.index = IndexNow::Ready { entries: vec![later], age_secs: 5 });
            assert!(event(&Event::Select(ids::STORE_LIST, 0)));
            let items = items_now();
            assert_eq!(list_rows(&items, ids::STORE_LIST).0[0].1, text::NEEDS_NEWER);
            assert!(!button(&items, ids::INSTALL).unwrap().enabled);
            assert!(items.contains(&kit::warn(text::NEEDS_NEWER)));
            assert!(event(&Event::Click(ids::INSTALL)));
            assert_eq!(asked(), [], "a disabled button's click installs nothing");
        });
    }

    #[test]
    fn the_installed_page_enables_disables_updates_and_removes_after_a_confirm() {
        let mut n = now();
        n.installed = vec![installed_now("echo", "0.1.0"), InstalledNow { update: Some(Version::parse("1.1.0").unwrap()), ..installed_now("unit", "1.0.0") }];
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
            assert!(event(&Event::Click(ids::UPDATE)));
            assert_eq!(asked(), [], "no update for this row: the click does nothing");
            // Row 1: the update button is live.
            assert!(event(&Event::Select(ids::INSTALLED_LIST, 1)));
            assert!(button(&items_now(), ids::UPDATE).unwrap().enabled);
            assert!(event(&Event::Click(ids::UPDATE)));
            assert_eq!(asked(), [PluginsAct::Install("unit".into())]);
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
        n.index = IndexNow::Ready { entries: vec![entry("echo", "0.2.0")], age_secs: 1 };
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
            set(PluginsNow { busy: None, installed: vec![], line: "x".into(), ..current().unwrap() });
            refresh();
            assert_eq!(list_rows(&items_now(), ids::INSTALLED_LIST).1, None);
        });
    }
}
