//! The 扩展 group's three pages. 商店 has the box at the top to itself, which searches it, and each plug-in
//! is one row with one button. 发现 has the first few of each category, and the tabs over the page ([`Tab`]) have each whole. A row opens the plug-in's own page: its screenshots, what it does, what is new, and the
//! facts about it. 我的扩展 is in 管理中心: the installed ones are listed under its row in the column of pages ([`fold`]), and
//! the page is the one chosen (enable or disable, update, remove, the trigger keywords). As every page, these hold no value of their own: what they show comes
//! from the app through [`PluginsHooks`] ([`PluginsNow`]), and what the person does goes back as a [`PluginsAct`],
//! answered with the values as they stand after it. A network step the app starts (the index, a package, a picture)
//! reports later through [`super::plugins_changed`], and the page reads the values again.
//!
//! The pages' own state is what the person has in hand here: the store's search and the tab chosen, which stay while its
//! plug-ins' pages are looked at; the plug-in whose page it is, and those whose pages led there; the installed one chosen, the keywords typed and not saved; a
//! removal waiting for its confirm (an inline row whose 取消 gets the keyboard, SAFE-404); and an install or update
//! waiting for its. That one lies over the window ([`Ask`]), the same from either page of the store: what a plug-in can
//! do ([`text::TRUST`]) and whether it runs all the time stand on it, and nothing is fetched before its button is
//! pressed. On 我的扩展 what a plug-in can do stands beside 更新, which asks again only when the update starts to run all
//! the time.
//!
//! What a step is doing, and what it came to, the store says on the row of the plug-in it is for; while that row is not
//! among those shown, over the rows. What is wrong whatever the plug-in ([`PluginsNow::alerts`]) stands at the top.
//!
//! A plug-in whose folder is there and does not load stands apart ([`BrokenNow`]): it has no version (so the store
//! never offers it an update), nothing to enable and no keywords; it says why it does not load, and it offers
//! 重新安装 (the index's version, shown as for a first install) when the index lists one this build
//! runs, and 移除 always. One made for an earlier FinalTools is not broken: it says 需要更新插件 and offers 更新. One
//! whose folder was put there by hand is not started until 允许运行 was pressed. Every button that is enabled acts: one
//! that cannot act is not enabled.
//!
//! On each of the pages a folder or a zip let go over the window is a plug-in to install ([`HandedNow`]), one the person made or
//! a version the store does not have; 从文件安装… on 我的扩展 is the way there without the pointer.

use ft_common::lang::Text;
use ft_common::tr;
use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use ft_common::matcher::Matcher;
use ft_common::name::IndexedName;
use ft_common::text::Query;
use ft_plugin_core::manifest::App;
use ft_plugin_core::settings::{Page, Value};
use ft_plugin_core::version::Version;
use ft_plugin_store::catalog::{self, Standing};
use ft_plugin_store::front::{self, Ago, Card, Front};
use ft_plugin_store::index::Entry;
use ft_plugin_store::news::{self, Kind, News};
use ft_plugin_store::page::{Category, Image};
use ft_plugin_store::record::{check_keywords, join_keywords, parse_keywords};
use ft_plugin_store::text;
use ft_ui::centre::{Act, Banner, Bar, Block, Board, Cell, Comes, Cover, Fact, Fold, Group, Hero, Leaf, Set, Setting, Sheet, Shelf, Shot, Sign, Tabs, Tale, Together, Told, Ware, SEARCH, SHEET};
use ft_ui::picture::Picture;

use super::kit::{self, Button, Event, FieldText, Id, Item, Says, Tone};
use super::own::{self, Did, Own};
use super::page::PageId;

/// The switch of the built-in screenshot helper, on 截图与贴图.
pub const SHOT_SWITCH: Text = Text::new("启用截图与贴图", "Turn on Screenshots & Pins");

/// The controls' ids.
pub mod ids {
    use super::Id;
    /// What of the store is shown.
    pub const TABS: Id = 1601;
    pub const STORE_LIST: Id = 1602;
    pub const REFRESH: Id = 1603;
    /// 安装, 更新 or 重新安装, on what asks first.
    pub const INSTALL: Id = 1604;
    /// 取消 there.
    pub const CLOSE: Id = 1605;
    pub const MANAGE: Id = 1606;
    /// All there is, from where nothing was found.
    pub const SHOW_ALL: Id = 1607;
    pub const RETRY: Id = 1608;
    /// On a plug-in's page: 安装, 更新 or 重新安装, which asks first.
    pub const GET: Id = 1609;
    pub const SHOTS: Id = 1610;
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
    pub const REINSTALL: Id = 1623;
    pub const SHOT: Id = 1624;
    pub const RESUME_SHOT: Id = 1625;
    pub const ALLOW: Id = 1626;
    pub const STAYS: Id = 1627;
    pub const END: Id = 1628;
    /// 打开: the plug-in comes up in the input window.
    pub const OPEN: Id = 1629;
    pub const SOURCE: Id = 1630;
    /// To the store from 我的扩展: to all of it, and to the plug-in chosen.
    pub const TO_STORE: Id = 1632;
    pub const VIEW: Id = 1633;
    pub const UPDATE_ALL: Id = 1635;
    pub const IN_ROW: Id = 1636;
    /// To go on without the plug-in that is asked before its removal.
    pub const WAIT_NO_LONGER: Id = 1637;
    /// The row the keywords' field is on.
    pub const KEYWORDS_ROW: Id = 1638;
    /// The plug-ins like the one whose page it is.
    pub const ALIKE: Id = 1639;
    /// To the plug-ins an update waits for.
    pub const TO_UPDATES: Id = 1640;
    /// 查看全部 of the first category, and from there on of each in its turn.
    pub const SEE_ALL: Id = 1641;
    /// The large cards of what is new.
    pub const BOARD: Id = 1650;
    /// To all that is new.
    pub const ALL_NEW: Id = 1651;
    /// The plug-ins that go together.
    pub const SETS: Id = 1652;
    /// From a plug-in's page to what its feature changed, and from there to its page.
    pub const STORY: Id = 1653;
    pub const DETAILS: Id = 1654;
    /// To where FinalTools itself is updated.
    pub const TO_UPDATE: Id = 1655;
    /// The plug-ins of one that goes together.
    pub const GROUP: Id = 1656;
    /// On the page of all that is new, for today, yesterday and earlier: the cards, and the plug-ins without one.
    pub const CARDS: Id = 1660;
    pub const UPDATED: Id = 1665;
    /// Installing from files of the person's own: the way there, the two kinds there are, and the answer to what it asks.
    pub const FROM_FILE: Id = 1670;
    pub const PICK_ZIP: Id = 1671;
    pub const PICK_FOLDER: Id = 1672;
    pub const TAKE: Id = 1673;
    /// From one of those to the store's.
    pub const BACK_TO_STORE: Id = 1674;
}

/// The index as the app holds it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IndexNow {
    /// Never fetched in this run.
    NotFetched,
    Fetching,
    /// The list in hand; `refresh_failed` is the line of the last fetch when it failed after this list came.
    Ready { entries: Arc<Vec<Entry>>, front: Arc<Front>, age_secs: u64, refresh_failed: Option<String> },
    /// The line that says why.
    Failed(String),
}

/// One installed plug-in as the 我的扩展 page shows it.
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
    /// off, and 启用 not offered).
    pub enabled: Option<bool>,
    /// It is made to run all the time.
    pub background: bool,
    /// It may, once the person says so.
    pub may_stay: bool,
    /// It does, as far as the person is concerned.
    pub stays: bool,
    /// Whether it shows in the input row; `None` for one that is not made to.
    pub in_row: Option<bool>,
    /// It has settings of its own.
    pub settings: bool,
    pub running: bool,
    /// The bytes of memory of its own while it runs, when Windows says.
    pub memory: Option<u64>,
    /// Its folder was not made by the store.
    pub hand_made: bool,
    /// Which folder that is, of all there ever were under its name.
    pub place: String,
    /// False for one made by hand that the person has not allowed yet: it is not started.
    pub may_run: bool,
    /// The service of the person's it works with, and what it does there.
    pub app: Option<App>,
    /// It has something to say before it is removed, and asks itself.
    pub asks: bool,
    /// The index's entry for a newer version: what an update would install.
    pub update: Option<Entry>,
}

impl InstalledNow {
    /// Whether the person may have it run all the time.
    fn can_stay(&self) -> bool {
        self.background || self.may_stay
    }

    /// Whether they have.
    fn stays(&self) -> bool {
        self.can_stay() && self.stays
    }

    /// Whether its keyword brings it up, in a panel or in a window of its own.
    pub(crate) fn opens(&self) -> bool {
        self.may_run && self.enabled == Some(true)
    }
}

/// A folder under `plugins/` named like an id that does not load, as the 我的扩展 page shows it, apart from the
/// plug-ins that do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BrokenNow {
    pub id: String,
    /// Why it does not load.
    pub why: String,
    /// It was made for an earlier host API: an update puts it right, and nothing else is wrong.
    pub outdated: bool,
    /// As with [`InstalledNow::asks`].
    pub asks: bool,
    /// The index's entry under its id, when the index in hand lists one: what 重新安装 would install.
    pub entry: Option<Entry>,
}

/// A plug-in that is being fetched and installed, or waits for that.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GettingNow {
    pub id: String,
    /// What is done with it.
    pub line: String,
    /// Others go first.
    pub waits: bool,
    /// How much of it has come, in hundredths, when that is known.
    pub part: Option<u8>,
}

/// The plug-in that is asked before its removal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LeavingNow {
    pub id: String,
    pub step: Leaving,
}

/// How far that is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Leaving {
    /// It has the word.
    Asked,
    /// It gave no answer: this is what the person is told, and they decide without it.
    Unheard(String),
    /// It is to go, once no other step is under way. There is no way back: it may have deleted its data already.
    Goes,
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

/// Files of the person's own that were handed over.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HandedNow {
    /// They are a plug-in: it is asked whether it is to be installed.
    Offer(Box<OfferNow>),
    /// They are none, or it could not be installed.
    Refused { title: String, why: String },
}

/// The plug-in they are.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OfferNow {
    /// Another for each that is asked about.
    pub number: u64,
    /// Where the files are.
    pub path: String,
    pub id: String,
    pub name: String,
    pub version: Version,
    pub author: String,
    pub size: u64,
    pub background: bool,
    pub app: Option<App>,
    pub picture: Option<Picture>,
    /// What lies beside them and does not come along.
    pub left: Vec<String>,
}

/// The page of a plug-in's own settings, with its pictures as they are drawn.
#[derive(Clone, Debug)]
pub struct OwnPage {
    /// Another for each page that came.
    number: u64,
    pub page: Arc<Page>,
    pub pictures: Vec<Option<Picture>>,
    /// The colour the first of them gives a strip.
    pub tint: Option<(f32, f32)>,
}

impl OwnPage {
    pub fn new(page: Arc<Page>, pictures: Vec<Option<Picture>>) -> OwnPage {
        static MADE: AtomicU64 = AtomicU64::new(0);
        OwnPage { number: MADE.fetch_add(1, Ordering::Relaxed), page, tint: pictures.first().and_then(|p| p.as_ref()?.tint()), pictures }
    }
}

impl PartialEq for OwnPage {
    fn eq(&self, other: &OwnPage) -> bool {
        self.number == other.number
    }
}

impl Eq for OwnPage {}

/// The settings of its own that the plug-in chosen has, once the page asked for them ([`PluginsAct::Own`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OwnNow {
    /// It starts, or has not said what they are yet.
    Coming,
    Here(Arc<OwnPage>),
    /// It is over; why.
    Gone(String),
}

/// What the pages show.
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
    /// How many updates 全部更新 brings in: not those the person confirms one by one.
    pub together: usize,
    /// The plug-ins being installed or waiting for it ([`PluginsAct::Want`]).
    pub wanted: Vec<String>,
    /// The list being fetched, or updates being brought in without a press for each, as a line. Only plug-ins that are not
    /// among them are installed meanwhile, and none while the list is on its way.
    pub busy: Option<String>,
    /// The plug-ins being fetched, those of that step among them, and those that wait for it.
    pub getting: Vec<GettingNow>,
    pub leaving: Option<LeavingNow>,
    /// What is wrong whatever the plug-in, until it is put right: files of settings not read or not written.
    pub alerts: Vec<String>,
    /// What the last step came to, or each of several that were under way together; the last one last.
    pub outcomes: Vec<LastStep>,
    pub handed: Option<HandedNow>,
    /// The settings of a plug-in's own that are open, and whose they are.
    pub own: Option<(String, OwnNow)>,
    /// The installed plug-ins' own icons, by id.
    pub icons: HashMap<String, Picture>,
    /// The store's pictures that are there, by their SHA-256 as the index writes it.
    pub pictures: HashMap<String, Picture>,
    /// The version of FinalTools that runs.
    pub program: &'static str,
}

impl PluginsNow {
    /// The alerts and what the last step came to, on one line.
    pub fn line(&self) -> String {
        self.alerts.iter().chain(self.said().map(|o| &o.text)).map(String::as_str).collect::<Vec<_>>().join(" ")
    }

    /// What there is to say where the plug-ins have no rows of their own: the last outcome, and whatever failed.
    fn said(&self) -> impl Iterator<Item = &LastStep> {
        let last = self.outcomes.len().saturating_sub(1);
        self.outcomes.iter().enumerate().filter(move |(at, o)| *at == last || !o.ok).map(|(_, o)| o)
    }

    /// How far plug-in `id` is, while it is being fetched or waits for that.
    pub fn getting(&self, id: &str) -> Option<&GettingNow> {
        self.getting.iter().find(|g| g.id == id)
    }

    /// How many of the installed plug-ins an update waits for.
    pub fn updates(&self) -> usize {
        self.installed.iter().filter(|p| p.update.is_some()).count() + self.broken.iter().filter(|b| waits(b)).count()
    }
}

/// What the person asked of the app.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PluginsAct {
    Shot(bool),
    /// Fetch the index (刷新, 检查扩展更新).
    Refresh,
    /// The same because a page opened. What the last step came to is still said.
    Renew,
    /// A page of the store shows: the icons the index names are fetched, and the screenshots of this plug-in first.
    Look(Option<String>),
    /// The store shows these for what is looked for, each with its first screenshot: those are fetched too.
    Found(Vec<String>),
    /// What is new shows these pictures, or is about to: they alone of its pictures are kept as they are drawn.
    New(Vec<(Image, Cut)>),
    /// Install or update the plug-in the index lists under this id, at the version the page showed.
    Install { id: String, version: Version },
    /// Bring in every update that needs no answer of its own ([`PluginsNow::together`]).
    UpdateAll,
    /// Read these files of the person's own, and ask about the plug-in they are ([`PluginsNow::handed`]).
    Hand(Vec<String>),
    /// Install the one with this [`OfferNow::number`].
    TakeHanded(u64),
    /// It is not to be installed; or the person read why it is none.
    DropHanded,
    /// Install the plug-in with this id as the store lists it, the index fetched first if there is none (快速设置).
    Want(String),
    /// The person said on the page that it is to go.
    Remove(String),
    /// The page asked nothing, since the plug-in does ([`InstalledNow::asks`]): it never goes without another answer.
    AskToLeave(String),
    /// The person does not wait any longer for the plug-in that is asked before its removal.
    WaitNoLonger(String),
    /// The person decided about that plug-in: to remove it though it could not say anything, or not to.
    Leave(String, bool),
    /// Bring the plug-in up in the input window, which is there, with this text for it.
    Open(String, String),
    /// Its source, in the browser.
    Source(String),
    Enable(String, bool),
    /// Whether the plug-in, made to run all the time, does.
    Background(String, bool),
    InRow(String, bool),
    /// The page shows this plug-in's own settings from now on: they open, and any other's close. With `again` the person wants
    /// one started that ended.
    Own { id: Option<String>, again: bool },
    /// They set a row of them.
    Set { id: String, row: String, value: Value },
    /// End the plug-in's process.
    End(String),
    /// Start the plug-in from now on, though the store did not install it: the folder the page showed, by its `place`.
    Allow { id: String, place: String },
    /// The person's keywords, or `None` for the manifest's.
    Keywords(String, Option<Vec<String>>),
}

/// How large a picture of what is new is needed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cut {
    /// For a large card.
    Large,
    /// For a small one.
    Small,
    /// Beside what is told of a feature.
    Beside,
}

impl Cut {
    /// What the picture with this SHA-256 is kept under.
    pub fn key(self, sha256: &str) -> String {
        let cut = match self {
            Cut::Large => "card",
            Cut::Small => "small card",
            Cut::Beside => "beside",
        };
        format!("{sha256} {cut}")
    }
}

/// What the page that is no tab of the store ([`PageId::PluginPage`]) is about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Place {
    /// The plug-in with this id.
    Plugin(String),
    /// The new feature of that one.
    Story(String),
    /// The new feature of FinalTools itself with this title.
    Own(String),
    /// All that is new.
    News,
    /// The plug-ins that go together under this title.
    Together(String),
}

impl Place {
    /// The plug-in it is about.
    fn plugin(&self) -> Option<&str> {
        match self {
            Place::Plugin(id) | Place::Story(id) => Some(id),
            Place::Own(_) | Place::News | Place::Together(_) => None,
        }
    }
}

impl From<String> for Place {
    fn from(id: String) -> Place {
        Place::Plugin(id)
    }
}

impl From<&str> for Place {
    fn from(id: &str) -> Place {
        Place::Plugin(id.into())
    }
}

#[derive(Clone, Copy)]
pub struct PluginsHooks {
    /// The values the pages show now; `None` before the app's service started.
    pub current: fn() -> Option<PluginsNow>,
    pub act: fn(PluginsAct) -> PluginsNow,
    /// The 插件 pages were left (another page, or the window closed): an index fetch under way stops.
    pub leave: fn(),
}

/// Another page, or another window, that something on these leads to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Way {
    /// The store, looking for this.
    Store(String),
    /// The page of this plug-in, or another of the store's.
    Page(Place),
    /// The settings page on which FinalTools itself is updated.
    Update,
    /// 我的扩展, with this plug-in chosen.
    Manage(String),
    /// The input window, with this plug-in up.
    Open(String),
    /// The same, with this text for it.
    OpenWith(String, String),
}

/// The store's categories in the order they stand.
const CATEGORIES: [Category; 4] = [Category::Files, Category::Ask, Category::Media, Category::System];
/// How many of a category 发现 shows, and how many like it the page of a plug-in does.
const FIRST: usize = 4;

/// What of the store is shown while nothing is looked for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Tab {
    #[default]
    Front,
    Of(Category),
    All,
}

impl Tab {
    fn title(self) -> &'static str {
        match self {
            Tab::Front => text::FRONT.s(),
            Tab::Of(category) => text::category(category).s(),
            Tab::All => text::ALL.s(),
        }
    }
}

/// Some of what the store lists, under a title or alone.
struct Part<'a> {
    of: Option<Category>,
    title: String,
    entries: Vec<&'a Entry>,
}

struct Live {
    page: PageId,
    now: PluginsNow,
    /// The last list there was: what the pages show while another is fetched.
    entries: Arc<Vec<Entry>>,
    front: Arc<Front>,
    /// The day it is here, `YYYY-MM-DD`.
    today: String,
    /// The large card that shows, and the one that did before it.
    card: Option<String>,
    card_before: Option<String>,
    /// The cards that are in sight on the page of all that is new.
    in_sight: Vec<(Id, usize)>,
    /// The pictures of what is new that were asked for last.
    asked: Vec<(Image, Cut)>,
    /// The store's box, and what it shows while that is empty.
    query: String,
    tab: Tab,
    /// How often something was looked for: what is found each time is a place of its own.
    searches: u32,
    /// The plug-ins whose first screenshots were asked for last.
    found: Vec<String>,
    /// What [`PageId::PluginPage`] is about.
    of: Option<Place>,
    /// The pages that led to it, the last one last, each with the number of its place; and the number of this one.
    trail: Vec<(Place, u32)>,
    visit: u32,
    /// The last number given to one: none is given twice, so that no page begins where another was left.
    visits: u32,
    /// The install or update that waits for its confirm: the id, and the version the confirm shows, which is the one it
    /// installs.
    ask: Option<(String, Version)>,
    /// It is asked whether a zip or a folder is to be installed from.
    from_file: bool,
    /// Where what was just done leads.
    onward: Option<Way>,
    /// The screenshot made large.
    large: Option<usize>,
    /// What was seen of the outcomes: the store says no more of these.
    seen: Vec<LastStep>,
    chosen: Option<String>,
    keywords: FieldText,
    /// The id whose removal waits for its confirm.
    confirm_remove: Option<String>,
    /// Why the keywords were not saved.
    keywords_line: String,
    own: Own,
    /// The plug-ins shown on 我的扩展 since it was entered, each with the page of its own settings: each is scrolled by itself.
    places: Vec<(Option<String>, Option<String>)>,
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
    matches!(id, PageId::PluginStore | PageId::PluginPage | PageId::PluginsInstalled)
}

fn with_live<R>(f: impl FnOnce(&mut Live) -> R) -> Option<R> {
    LIVE.with(|l| l.borrow_mut().as_mut().map(f))
}

/// A list this old, in seconds, is what a fetch would bring: going from one page to the other asks for none.
const FRESH: u64 = 10;

/// Whether entering `id` fetches the index: 商店 and 我的扩展 each time, so that what is new shows without a press; a plug-in's
/// page only when there is no list at all.
fn wants_index(id: PageId, back: bool, now: &PluginsNow) -> bool {
    let listed = id != PageId::PluginPage;
    now.busy.is_none()
        && match &now.index {
            IndexNow::NotFetched => true,
            IndexNow::Fetching => false,
            IndexNow::Failed(_) => listed && !back,
            IndexNow::Ready { age_secs, .. } => listed && !back && *age_secs >= FRESH,
        }
}

/// Page `id` is entered; `back` from the page of one of its plug-ins, and then as it was left. 商店 and 我的扩展 fetch the
/// index ([`wants_index`]) when the app may connect: opening the page is one of the three moments the store goes online.
pub fn create(id: PageId, back: bool) -> bool {
    let Some(h) = hooks() else { return false };
    // What was typed on the page that showed is not lost with it.
    tell(with_live(|l| l.own.commit_all()));
    let Some(now) = (h.current)() else { return false };
    let was = LIVE.with(|l| l.borrow_mut().take());
    let of = was.as_ref().and_then(|l| l.of.clone());
    // While another list is fetched the page shows the one there was.
    let (entries, front) = was.as_ref().map(|l| (l.entries.clone(), l.front.clone())).unwrap_or_default();
    if id == PageId::PluginPage && of.is_none() {
        LIVE.with(|l| *l.borrow_mut() = was);
        return false;
    }
    // Those a page no longer shows are let go by what the next one asks for ([`look_at_what_is_new`]).
    let asked = was.as_ref().map(|l| l.asked.clone()).unwrap_or_default();
    let kept = was.filter(|_| back || id == PageId::PluginPage);
    let mut live = match kept {
        Some(l) => Live { page: id, ask: None, from_file: false, onward: None, large: None, confirm_remove: None, card_before: None, in_sight: Vec::new(), trail: Vec::new(), visit: l.visits + 1, visits: l.visits + 1, ..l },
        None => Live {
            page: id,
            // A step that came to nothing is said when the page is next opened; one that did what was asked shows on the
            // row.
            seen: now.outcomes.iter().filter(|o| o.ok).cloned().collect(),
            now: now.clone(),
            entries,
            front,
            today: today(),
            card: None,
            card_before: None,
            in_sight: Vec::new(),
            asked,
            query: String::new(),
            tab: Tab::default(),
            searches: 0,
            found: Vec::new(),
            of,
            trail: Vec::new(),
            visit: 0,
            visits: 0,
            ask: None,
            from_file: false,
            onward: None,
            large: None,
            chosen: None,
            keywords: FieldText::new(),
            confirm_remove: None,
            keywords_line: String::new(),
            own: Own::default(),
            places: Vec::new(),
        },
    };
    take(&mut live, now);
    LIVE.with(|l| *l.borrow_mut() = Some(live));
    settle();
    own_at_once();
    if with_live(|l| may_connect(&l.now)).unwrap_or(false) {
        if id != PageId::PluginsInstalled {
            look_first(with_live(|l| l.of.as_ref().filter(|_| id == PageId::PluginPage).and_then(with_shots)).flatten());
        }
        if with_live(|l| wants_index(id, back, &l.now)).unwrap_or(false) {
            act(PluginsAct::Renew);
        }
    }
    true
}

/// The app's values changed (a step came back): the page shows them again; what the person has in hand stays.
pub fn refresh() {
    let Some(h) = hooks() else { return };
    let Some(now) = (h.current)() else { return };
    with_live(|l| take(l, now));
    settle();
}

/// What was said is in the language from before: it goes.
pub fn language_changed() {
    with_live(|l| l.keywords_line.clear());
    refresh();
}

/// The app's values as they stand now. An outcome is news again once it was gone: the next step for its plug-in begun.
fn take(l: &mut Live, now: PluginsNow) {
    l.seen.retain(|o| now.outcomes.contains(o));
    match &now.index {
        IndexNow::Ready { entries, front, .. } => {
            l.entries.clone_from(entries);
            l.front.clone_from(front);
        }
        IndexNow::Fetching => {}
        IndexNow::NotFetched | IndexNow::Failed(_) => (l.entries, l.front) = Default::default(),
    }
    l.today = today();
    // The list that came has none of the category shown, and so no tab for it.
    if matches!(now.index, IndexNow::Ready { .. }) && !tabs(l).contains(&l.tab) {
        l.tab = Tab::Front;
    }
    // One thing is asked at a time, and this is the last thing the person did.
    if now.handed.is_some() && now.handed != l.now.handed {
        (l.ask, l.large, l.from_file, l.confirm_remove) = (None, None, false, None);
        super::focus_on(ids::CLOSE);
    }
    l.now = now;
}

/// The 我的扩展 page looks again at what runs, now and then; whether anything it shows is another.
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
    tell(with_live(|l| l.own.commit_all()));
    if LIVE.with(|l| l.borrow().is_some()) {
        if let Some(h) = hooks() {
            (h.leave)();
        }
    }
    forget();
}

/// The values as they stand, for the pages of other functions.
pub(super) fn current() -> Option<PluginsNow> {
    (hooks()?.current)()
}

/// One act through the hooks; the answer is what the pages show.
pub(super) fn act(a: PluginsAct) {
    let Some(h) = hooks() else { return };
    let now = (h.act)(a);
    with_live(|l| take(l, now));
    settle();
}

/// A confirm does not outlive what it was for: the version it showed listed, a row, nothing under way with it. The keywords field follows the plug-in's
/// keywords (an update changes the defaults) unless the person typed in it.
fn settle() {
    with_live(|l| {
        let stands = |(id, version): &(String, Version)| !is_held(&l.now, id) && l.entries.iter().any(|e| &e.id == id && &e.version == version && word_of(l, e).is_some());
        if l.ask.as_ref().is_some_and(|a| !stands(a)) {
            l.ask = None;
        }
        let shots = shown_entry(l).and_then(Entry::shown_page).map_or(0, |p| p.shots.len());
        l.large = l.large.filter(|at| *at < shots);
        // The installed plug-in shown is one that is there: with the one chosen gone, the first.
        if !l.chosen.as_ref().is_some_and(|id| is_here(&l.now, id)) {
            choose(l, listed(&l.now).into_iter().next());
        }
        let shown = shown_keywords(l);
        l.keywords.show_unless_typed(&shown);
        if l.confirm_remove.as_ref().is_some_and(|id| !is_free(&l.now, id)) {
            l.confirm_remove = None;
        }
        l.own.follow(l.chosen.as_deref(), &l.now);
        let place = (l.chosen.clone(), l.own.place().map(String::from));
        if !l.places.contains(&place) {
            l.places.push(place);
        }
    });
    look_at_what_is_new();
}

/// The app hears which pictures of what is new the page needs, when those are others.
fn look_at_what_is_new() {
    let new = with_live(|l| {
        let new = new_pictures(l);
        (new != l.asked).then(|| l.asked.clone_from(&new)).map(|()| new)
    });
    if let Some(new) = new.flatten() {
        act(PluginsAct::New(new));
    }
}

/// The plug-in chosen hears what its settings are set to.
fn tell(acts: Option<Vec<PluginsAct>>) {
    for a in acts.into_iter().flatten() {
        act(a);
    }
}

/// The settings that are to open once the person stays with the plug-in chosen for a moment, by its id. Those of one that
/// is not shown any more close now.
pub(super) fn own_wanted() -> Option<String> {
    let stale = with_live(|l| own::left_open(&l.now, loaded(l).filter(|_| l.page == PageId::PluginsInstalled))).unwrap_or(false);
    if stale {
        act(PluginsAct::Own { id: None, again: false });
    }
    with_live(|l| own::wanted(&l.now, loaded(l)).filter(|_| l.page == PageId::PluginsInstalled)).flatten()
}

/// The person stayed with it.
pub fn own_due() {
    if let Some(id) = own_wanted() {
        act(PluginsAct::Own { id: Some(id), again: false });
    }
}

/// They open at once in a process that is there anyway: only one that has to be started waits for the person to stay.
fn own_at_once() {
    if with_live(|l| loaded(l).is_some_and(|p| p.running)).unwrap_or(false) {
        own_due();
    }
}

/// Which of the places on the page shows, by a number of its own: each is scrolled by itself.
pub fn place() -> u32 {
    with_live(|l| {
        match l.page {
            PageId::PluginPage => return l.visit,
            PageId::PluginStore if is_searching(l) => return CATEGORIES.len() as u32 + 2 + l.searches,
            PageId::PluginStore => {
                return match l.tab {
                    Tab::Front => 0,
                    Tab::All => 1,
                    Tab::Of(category) => 2 + CATEGORIES.iter().position(|c| *c == category).unwrap_or(0) as u32,
                }
            }
            _ => {}
        }
        let own = (l.chosen.as_deref(), l.own.place());
        l.places.iter().position(|(id, at)| (id.as_deref(), at.as_deref()) == own).unwrap_or(0) as u32
    })
    .unwrap_or(0)
}

/// From a page of a plug-in's own settings, or the page of one that another's led to, to the one it was opened from; false
/// where there is none.
pub(super) fn step_back() -> bool {
    let up = with_live(|l| {
        let (place, visit) = l.trail.pop().filter(|_| l.page == PageId::PluginPage)?;
        (l.ask, l.large, l.visit, l.of) = (None, None, visit, Some(place.clone()));
        l.in_sight.clear();
        Some(place)
    });
    if let Some(place) = up.flatten() {
        look_at(&place);
        return true;
    }
    let below = with_live(|l| (l.page == PageId::PluginsInstalled && l.own.place().is_some()).then(|| l.own.commit_all())).flatten();
    let Some(told) = below else { return false };
    tell(Some(told));
    with_live(|l| l.own.step_back());
    settle();
    true
}

/// The keys the person pressed for a hotkey of the plug-in's.
pub(super) fn recorded(keys: ft_common::summon::Hotkey, taken: bool) {
    tell(with_live(|l| l.own.recorded(keys, taken).into_iter().collect()));
}

fn choose(l: &mut Live, id: Option<String>) {
    if l.chosen == id {
        return;
    }
    l.chosen = id;
    l.confirm_remove = None;
    l.keywords_line.clear();
    let shown = shown_keywords(l);
    l.keywords.show(&shown);
}

/// What the store's box holds.
pub fn query() -> String {
    with_live(|l| l.query.clone()).unwrap_or_default()
}

/// The store looks for `text`.
pub fn search(text: &str) {
    with_live(|l| looks_for(l, text));
    look_at_what_is_new();
}

fn is_searching(l: &Live) -> bool {
    !l.query.trim().is_empty()
}

/// The store shows 发现, where what is new stands.
fn shows_front(l: &Live) -> bool {
    l.tab == Tab::Front && !is_searching(l)
}

fn looks_for(l: &mut Live, text: &str) {
    let was = is_searching(l);
    l.query = text.to_string();
    if is_searching(l) && !was {
        l.searches += 1;
    }
}

/// The page that is the one to show next.
pub fn turn_to(place: &Place) {
    with_live(|l| l.of = Some(place.clone()));
}

/// From the page of a plug-in, or another like it, to that of `place`; false where no such page shows.
pub(super) fn go_on(place: &Place) -> bool {
    let goes = with_live(|l| {
        let from = l.of.clone().filter(|_| l.page == PageId::PluginPage)?;
        l.trail.push((from, l.visit));
        l.visits += 1;
        (l.ask, l.large, l.visit, l.of) = (None, None, l.visits, Some(place.clone()));
        l.in_sight.clear();
        Some(())
    });
    if goes.flatten().is_some() {
        look_at(place);
        return true;
    }
    false
}

/// The pictures of the plug-in whose page shows now are fetched first.
fn look_at(place: &Place) {
    settle();
    if with_live(|l| may_connect(&l.now)).unwrap_or(false) {
        look_first(with_shots(place));
    }
}

/// The plug-in whose screenshots the page shows.
fn with_shots(place: &Place) -> Option<String> {
    if let Place::Plugin(id) = place { Some(id.clone()) } else { None }
}

/// The pictures of this plug-in, or only the icons, are fetched, and no longer those of what was found before.
fn look_first(of: Option<String>) {
    with_live(|l| l.found.clear());
    act(PluginsAct::Look(of));
}

/// What a page is called where the way back leads to it.
fn called(l: &Live, place: &Place) -> String {
    match place {
        Place::Plugin(id) => l.entries.iter().find(|e| e.id == *id).map_or(id.as_str(), Entry::shown_name).to_string(),
        Place::Story(_) | Place::Own(_) => text::STORY.to_string(),
        Place::News => text::ALL_NEW.to_string(),
        Place::Together(title) => together(l, title).map_or(title.as_str(), |c| c.shown().0).to_string(),
    }
}

/// Where the way back from a plug-in's page, or another like it, leads, when that is the store or another such page.
pub fn leads_back(store: bool) -> Option<String> {
    with_live(|l| match l.trail.last() {
        Some((place, _)) => Some(called(l, place)),
        None if !store => None,
        None if is_searching(l) => Some(tr!("搜索结果", "Search Results").to_string()),
        None => Some(l.tab.title().to_string()),
    })
    .flatten()
}

/// The plug-ins shown for what is looked for, while their first screenshots were not asked for yet; none of them once those
/// asked for are no longer shown.
pub(super) fn found_wanted() -> Option<Vec<String>> {
    with_live(|l| {
        let shown = l.page == PageId::PluginStore && is_searching(l) && may_connect(&l.now);
        let found: Vec<String> = if shown { listed_here(l).iter().map(|e| e.id.clone()).collect() } else { Vec::new() };
        (found != l.found).then_some(found)
    })
    .flatten()
}

/// The person looked at them for a moment.
pub(super) fn found_due() {
    if let Some(found) = found_wanted() {
        with_live(|l| l.found.clone_from(&found));
        act(PluginsAct::Found(found));
    }
}

/// 我的扩展 shows plug-in `id`, if it is there.
pub fn choose_installed(id: &str) {
    if with_live(|l| l.chosen.as_deref() == Some(id) || !is_here(&l.now, id)).unwrap_or(true) {
        return;
    }
    tell(with_live(|l| l.own.commit_all()));
    with_live(|l| choose(l, Some(id.to_string())));
    settle();
    own_at_once();
}

/// Whether the app connects at all.
pub(super) fn may_connect(now: &PluginsNow) -> bool {
    now.store_allowed && now.offline.is_none()
}

/// Whether a network step may start now: the switch on, a build that connects, no step under way.
pub(super) fn can_connect(now: &PluginsNow) -> bool {
    may_connect(now) && now.busy.is_none()
}

/// Whether the list is on its way, or plug-in `id` is: it is not installed or updated now.
fn is_held(now: &PluginsNow, id: &str) -> bool {
    now.index == IndexNow::Fetching || now.getting(id).is_some() || leaving_of(now, id).is_some()
}

/// Whether plug-in `id` may be installed or updated now, whatever others are on their way.
pub(super) fn can_get(now: &PluginsNow, id: &str) -> bool {
    may_connect(now) && !is_held(now, id)
}

/// Whether plug-in `id`, which is here, may be changed or removed now.
fn is_free(now: &PluginsNow, id: &str) -> bool {
    now.busy.is_none() && now.getting(id).is_none() && leaving_of(now, id).is_none()
}

/// Plug-in `id`, while it is asked before its removal.
fn leaving_of<'a>(now: &'a PluginsNow, id: &str) -> Option<&'a LeavingNow> {
    now.leaving.as_ref().filter(|l| l.id == id)
}

/// Whether plug-in `id` asks itself before it is removed: then the page does not.
fn asks_itself(now: &PluginsNow, id: &str) -> bool {
    installed_of(now, id).map(|p| p.asks).or_else(|| broken_of(now, id).map(|b| b.asks)).unwrap_or(false)
}

fn installed_of<'a>(now: &'a PluginsNow, id: &str) -> Option<&'a InstalledNow> {
    now.installed.iter().find(|p| p.id == id)
}

fn broken_of<'a>(now: &'a PluginsNow, id: &str) -> Option<&'a BrokenNow> {
    now.broken.iter().find(|b| b.id == id)
}

/// Whether an update waits for one made for an earlier FinalTools.
fn waits(b: &BrokenNow) -> bool {
    b.outdated && b.entry.as_ref().is_some_and(Entry::runnable)
}

/// Whether the plug-in would run all the time after an update to `entry`, and does not now: one made for an earlier host
/// never did.
fn starts_to_stay(now: &PluginsNow, entry: &Entry) -> bool {
    let mut runs_now = now.installed.iter().filter(|p| p.id == entry.id).map(|p| p.background || p.stays()).chain(broken_of(now, &entry.id).filter(|b| b.outdated).map(|_| false));
    runs_now.any(|b| catalog::moves_to_background(b, entry))
}

/// Whether an update to `entry` does more with a service of the person's than they agreed to when the one here was installed.
fn asks_for_more(now: &PluginsNow, entry: &Entry) -> bool {
    installed_of(now, &entry.id).is_some_and(|p| catalog::asks_for_more(p.app.as_ref(), entry))
}

/// How an entry stands against the installed list as the app shows it. A folder that does not load has no version: its
/// entry is a reinstall, never an update.
pub(super) fn standing(now: &PluginsNow, e: &Entry) -> Standing {
    catalog::standing(e, installed_of(now, &e.id).map(|p| p.version), broken_of(now, &e.id).is_some())
}

/// Whether plug-in `id` has a folder here, one that loads or not.
fn is_here(now: &PluginsNow, id: &str) -> bool {
    installed_of(now, id).is_some() || broken_of(now, id).is_some()
}

fn category_of(e: &Entry) -> Option<Category> {
    e.page.as_ref().and_then(|p| p.category)
}

/// The tabs there are: no category without a plug-in.
fn tabs(l: &Live) -> Vec<Tab> {
    let some = CATEGORIES.into_iter().filter(|c| l.entries.iter().any(|e| category_of(e) == Some(*c)));
    std::iter::once(Tab::Front).chain(some.map(Tab::Of)).chain([Tab::All]).collect()
}

/// What the store lists now, in the parts it is shown in; in each in the index's order.
fn parts(l: &Live) -> Vec<Part<'_>> {
    let all = || l.entries.iter();
    if l.entries.is_empty() {
        return Vec::new();
    }
    if is_searching(l) {
        let matches = catalog::prepare_search(&l.query);
        let found: Vec<&Entry> = all().filter(|e| matches(e)).collect();
        return vec![Part { of: None, title: text::found(found.len()), entries: found }];
    }
    match l.tab {
        Tab::All => vec![Part { of: None, title: String::new(), entries: all().collect() }],
        Tab::Of(category) => vec![Part { of: None, title: String::new(), entries: all().filter(|e| category_of(e) == Some(category)).collect() }],
        Tab::Front => {
            let mut parts: Vec<Part> = CATEGORIES
                .into_iter()
                .map(|c| Part { of: Some(c), title: text::category(c).into(), entries: all().filter(|e| category_of(e) == Some(c)).take(FIRST).collect() })
                .filter(|p| !p.entries.is_empty())
                .collect();
            // One in no category is shown here all the same. A list from before there were any has no others.
            let others: Vec<&Entry> = all().filter(|e| category_of(e).is_none()).collect();
            if !others.is_empty() {
                let title = if parts.is_empty() { String::new() } else { text::OTHERS.into() };
                parts.push(Part { of: None, title, entries: others });
            }
            parts
        }
    }
}

/// The same, row after row.
fn listed_here(l: &Live) -> Vec<&Entry> {
    parts(l).into_iter().flat_map(|p| p.entries).collect()
}

/// Others of the category of the plug-in whose page it is.
fn alike(l: &Live) -> Vec<&Entry> {
    let of = shown_entry(l).filter(|_| matches!(l.of, Some(Place::Plugin(_))));
    let Some((e, category)) = of.and_then(|e| Some((e, category_of(e)?))) else { return Vec::new() };
    l.entries.iter().filter(|other| category_of(other) == Some(category) && other.id != e.id).take(FIRST).collect()
}

/// The plug-in on row `row` of one of the store's lists, or whose card it is.
fn on_list(l: &Live, list: Id, row: usize) -> Option<&Entry> {
    let rows = match (l.page, list, &l.of) {
        (PageId::PluginStore, ids::STORE_LIST, _) => listed_here(l),
        (PageId::PluginPage, ids::ALIKE, _) => alike(l),
        (PageId::PluginPage, ids::GROUP, Some(Place::Together(title))) => together(l, title).map(|c| of_these(l, &c.plugins)).unwrap_or_default(),
        (PageId::PluginPage, _, Some(Place::News)) if list >= ids::UPDATED => updated_then(l, GROUPS.get((list - ids::UPDATED) as usize)?.0),
        _ => return on_card(l, list, row)?.entry,
    };
    rows.get(row).copied()
}

/// The card on place `at` of one of the rows of cards.
fn on_card(l: &Live, list: Id, at: usize) -> Option<Card<'_>> {
    let cards = match (l.page, list, &l.of) {
        (PageId::PluginStore, ids::BOARD, _) => cards(l),
        (PageId::PluginPage, _, Some(Place::News)) if (ids::CARDS..ids::UPDATED).contains(&list) => news_then(l, GROUPS.get((list - ids::CARDS) as usize)?.0),
        _ => return None,
    };
    cards.get(at).copied()
}

/// The page that a press on a row, a card or what goes together leads to.
fn behind(l: &Live, list: Id, at: usize) -> Option<Place> {
    if (l.page, list) == (PageId::PluginStore, ids::SETS) {
        return l.front.collections.get(at).map(|c| Place::Together(c.title.clone()));
    }
    Some(match on_card(l, list, at) {
        Some(Card { entry: None, news }) => Place::Own(news.title.clone()),
        Some(Card { entry: Some(e), news }) if news.kind == Kind::Feature => Place::Story(e.id.clone()),
        Some(Card { entry: Some(e), .. }) => e.id.clone().into(),
        None => on_list(l, list, at)?.id.clone().into(),
    })
}

/// The times of what is new, each a part of the page of it.
const GROUPS: [(Ago, Text); 3] = [(Ago::Today, text::TODAY), (Ago::Yesterday, text::YESTERDAY), (Ago::Earlier, text::EARLIER)];

/// All that is new, and of it the large cards.
fn news(l: &Live) -> Vec<Card<'_>> {
    front::news(&l.front.news, &l.entries, &l.today)
}

fn cards(l: &Live) -> Vec<Card<'_>> {
    let mut all = news(l);
    all.truncate(front::MAX_CARDS);
    all
}

/// What is new of one of [`GROUPS`]: with a card, and without.
fn news_then(l: &Live, ago: Ago) -> Vec<Card<'_>> {
    cards_then(l, &news(l), ago)
}

fn updated_then(l: &Live, ago: Ago) -> Vec<&Entry> {
    rows_then(l, &front::updated(&l.entries, &l.today), ago)
}

/// The same, of all there is.
fn cards_then<'a>(l: &Live, all: &[Card<'a>], ago: Ago) -> Vec<Card<'a>> {
    all.iter().filter(|c| front::ago(&c.news.date, &l.today) == ago).copied().collect()
}

fn rows_then<'a>(l: &Live, all: &[(&'a Entry, &str)], ago: Ago) -> Vec<&'a Entry> {
    all.iter().filter(|(_, day)| front::ago(day, &l.today) == ago).map(|(e, _)| *e).collect()
}

/// What tells a card from the others.
fn key_of(card: &Card) -> String {
    card.entry.map_or_else(|| format!("FinalTools {}", card.news.title), |e| e.id.clone())
}

/// The large card that shows, of `cards`.
fn card_shown(l: &Live, cards: &[Card]) -> usize {
    l.card.as_ref().and_then(|key| cards.iter().position(|c| key_of(c) == *key)).unwrap_or(0)
}

fn together<'a>(l: &'a Live, title: &str) -> Option<&'a news::Collection> {
    l.front.collections.iter().find(|c| c.title == title)
}

fn of_these<'a>(l: &'a Live, ids: &[String]) -> Vec<&'a Entry> {
    ids.iter().filter_map(|id| l.entries.iter().find(|e| e.id == *id)).collect()
}

/// The news that the page tells of.
fn told_of(l: &Live) -> Option<Card<'_>> {
    match l.of.as_ref()? {
        Place::Own(title) => l.front.news.iter().find(|n| n.title == *title).map(|news| Card { entry: None, news }),
        // The list that came meanwhile may have other news of it.
        Place::Story(_) => shown_entry(l).and_then(|e| Some(Card { entry: Some(e), news: e.page.as_ref()?.news.as_ref().filter(|n| n.kind == Kind::Feature)? })),
        _ => None,
    }
}

/// The pictures of what is new for what shows. Of the large ones no more than four are kept: the card that shows, those
/// beside it, and the one it came after, which is on its way out.
fn new_pictures(l: &Live) -> Vec<(Image, Cut)> {
    let of = |news: &News, cut: Cut| (news.cover.image.clone(), cut);
    let mut out: Vec<(Image, Cut)> = Vec::new();
    if !may_connect(&l.now) || !matches!(l.page, PageId::PluginStore | PageId::PluginPage) {
        return out;
    }
    let all = news(l);
    let cards = &all[..all.len().min(front::MAX_CARDS)];
    let (at, many) = (card_shown(l, cards), cards.len());
    let shown = cards.get(at).map(|c| of(c.news, Cut::Large));
    if l.page == PageId::PluginStore {
        // On no other tab, and not among what is found.
        if !shows_front(l) {
            return out;
        }
        let before = l.card_before.as_ref().and_then(|key| cards.iter().find(|c| key_of(c) == *key));
        let beside = [1, many.saturating_sub(1)].into_iter().filter(|_| many > 1).map(|by| &cards[(at + by) % many]);
        out.extend(shown);
        out.extend(beside.chain(before).map(|c| of(c.news, Cut::Large)));
    } else {
        if let Some(card) = told_of(l) {
            out.push(of(card.news, Cut::Large));
            out.extend(card.news.sections.iter().filter_map(|s| Some((s.image.clone()?, Cut::Beside))));
        }
        if matches!(l.of, Some(Place::News)) {
            let groups = GROUPS.map(|(ago, _)| cards_then(l, &all, ago));
            out.extend(l.in_sight.iter().filter_map(|(list, at)| groups.get(list.checked_sub(ids::CARDS)? as usize)?.get(*at)).map(|c| of(c.news, Cut::Small)));
        }
        // It is there when the way leads back to it.
        out.extend(shown.filter(|s| l.asked.contains(s)));
    }
    let mut keys = Vec::new();
    out.retain(|(image, cut)| {
        let key = cut.key(&image.sha256);
        let first = !keys.contains(&key);
        keys.push(key);
        first
    });
    out
}

/// The day it is by this computer's calendar. In a test it is always the same.
fn today() -> String {
    if cfg!(test) {
        return "2027-01-01".into();
    }
    let day = crate::shots::today();
    format!("{:04}-{:02}-{:02}", day.year, day.month, day.day)
}

/// The entry of the plug-in whose page it is.
fn shown_entry(l: &Live) -> Option<&Entry> {
    let id = l.of.as_ref()?.plugin()?;
    l.entries.iter().find(|e| e.id == id)
}

/// Why this build cannot install an entry that stands so.
pub(super) fn cannot(standing: &Standing) -> &'static str {
    match standing {
        Standing::NeedsNewerHost => text::NEEDS_NEWER.s(),
        Standing::NotUpdated => text::NOT_UPDATED.s(),
        _ => "",
    }
}

/// What installing an entry that stands so is: the word for it.
fn verb(standing: &Standing, broken: Option<&BrokenNow>) -> Option<&'static str> {
    match standing {
        Standing::Available => Some(text::INSTALL.s()),
        Standing::Updatable { .. } => Some(text::UPDATE.s()),
        Standing::Broken if broken.is_some_and(|b| b.outdated) => Some(text::UPDATE.s()),
        Standing::Broken => Some(text::REINSTALL.s()),
        Standing::Installed(_) | Standing::NeedsNewerHost | Standing::NotUpdated => None,
    }
}

fn verb_of(l: &Live, e: &Entry) -> Option<&'static str> {
    verb(&standing(&l.now, e), broken_of(&l.now, &e.id))
}

/// The same, or the word for putting the store's version in the place of one of the person's own.
fn word_of(l: &Live, e: &Entry) -> Option<&'static str> {
    verb_of(l, e).or_else(|| goes_back(&l.now, e).then_some(text::BACK_TO_STORE.s()))
}

/// Whether `e` would put the store's version in the place of one of the person's own that is as new, or newer.
fn goes_back(now: &PluginsNow, e: &Entry) -> bool {
    e.runnable() && installed_of(now, &e.id).is_some_and(|p| p.hand_made && p.version >= e.version)
}

fn broken_mark(b: &BrokenNow) -> &'static str {
    if b.outdated { text::OUTDATED_MARK.s() } else { text::BROKEN_MARK.s() }
}

/// Why a folder does not load.
fn why(b: &BrokenNow) -> String {
    if b.outdated { text::OUTDATED.to_string() } else { text::broken_line(&b.why) }
}

/// What 重新安装 would install for the folder `id` that does not load: the index's entry, if this build runs it.
fn reinstall_entry<'a>(now: &'a PluginsNow, id: &str) -> Option<&'a Entry> {
    broken_of(now, id).and_then(|b| b.entry.as_ref()).filter(|e| e.runnable())
}

/// The one line about a plug-in.
pub(super) fn summary(e: &Entry) -> String {
    e.shown_summary().to_string()
}

/// The picture of plug-in `id`: the store's, else its own.
fn icon(now: &PluginsNow, entries: &[Entry], id: &str) -> Option<Picture> {
    picture(now, entries.iter().find(|e| e.id == id), id)
}

/// The same, for one the store lists as `entry`.
pub(super) fn picture(now: &PluginsNow, entry: Option<&Entry>, id: &str) -> Option<Picture> {
    let listed = entry.and_then(|e| e.page.as_ref()?.icon.as_ref());
    listed.and_then(|i| now.pictures.get(&i.sha256)).or_else(|| now.icons.get(id)).cloned()
}

/// The installed plug-ins in the order the column lists them: those an update waits for, then the others, the folders that
/// do not load last.
fn listed_ids(now: &PluginsNow) -> impl Iterator<Item = &String> {
    let installed = |updated: bool| now.installed.iter().filter(move |p| p.update.is_some() == updated).map(|p| &p.id);
    let broken = |outdated: bool| now.broken.iter().filter(move |b| waits(b) == outdated).map(|b| &b.id);
    installed(true).chain(broken(true)).chain(installed(false)).chain(broken(false))
}

fn listed(now: &PluginsNow) -> Vec<String> {
    listed_ids(now).cloned().collect()
}

/// Keep the first occurrence, just like the individual lookups.
fn first_by_id<T>(items: &[T], id: impl Fn(&T) -> &str) -> HashMap<&str, &T> {
    let mut by_id = HashMap::with_capacity(items.len());
    for item in items {
        by_id.entry(id(item)).or_insert(item);
    }
    by_id
}

/// Search in column order by id, name or keyword. Page navigation only needs the first match.
fn matching_ids(now: &PluginsNow, q: Query) -> impl Iterator<Item = &String> {
    let mut matcher = Matcher::new();
    let mut lookups = 0usize;
    let mut index = None;
    listed_ids(now).filter(move |id| {
        let mut hit = |s: &str| matcher.match_name(&q, &IndexedName::new(s)).is_some();
        if hit(id) {
            return true;
        }
        // As in leaves, index only after enough rows need a lookup. Even a long list can match on ids alone.
        lookups += 1;
        if lookups == 256 {
            index = Some((first_by_id(&now.installed, |p| &p.id), first_by_id(&now.broken, |b| &b.id)));
        }
        let installed = index.as_ref().map_or_else(|| installed_of(now, id), |(installed, _)| installed.get(id.as_str()).copied());
        if let Some(p) = installed {
            return hit(&p.name) || p.keywords.iter().any(|k| hit(k));
        }
        let broken = index.as_ref().map_or_else(|| broken_of(now, id), |(_, broken)| broken.get(id.as_str()).copied());
        broken.is_some_and(|b| hit(broken_name(b)))
    })
}

fn matching(now: &PluginsNow, text: &str) -> Vec<String> {
    let Some(q) = Query::parse(text.trim()) else { return Vec::new() };
    matching_ids(now, q).cloned().collect()
}

/// The rows under 我的扩展 for `text` in the box: what it finds, and all of them when it finds none (it is empty, or it is
/// the page it found).
fn rows(now: &PluginsNow, text: &str) -> Vec<String> {
    Some(matching(now, text)).filter(|m| !m.is_empty()).unwrap_or_else(|| listed(now))
}

/// The first installed plug-in that `text` in the box over the column finds.
pub(super) fn first_found(text: &str) -> Option<String> {
    if text.trim().is_empty() {
        return None;
    }
    current().and_then(|now| matching_ids(&now, Query::parse(text.trim())?).next().cloned())
}

/// The plug-in on this row under 我的扩展, for the same text.
pub fn on_row(text: &str, row: usize) -> Option<String> {
    with_live(|l| rows(&l.now, text)).or_else(|| current().map(|now| rows(&now, text)))?.into_iter().nth(row)
}

/// What the column lists under 我的扩展; `app` is what the app shows now, `folded` that the person closed it. Nothing with no
/// plug-in here. It is open on its own page, and wherever the box's text finds some of them.
pub fn fold(app: Option<&PluginsNow>, text: &str, folded: bool) -> Option<Fold> {
    let made = |now: &PluginsNow, entries: &[Entry], chosen: Option<&String>| {
        if now.installed.is_empty() && now.broken.is_empty() {
            return None;
        }
        let ids = if folded {
            Vec::new()
        } else if chosen.is_some() {
            rows(now, text)
        } else {
            matching(now, text)
        };
        let open = !ids.is_empty();
        let selected = chosen.and_then(|id| ids.iter().position(|r| r == id));
        Some(Fold { id: ids::INSTALLED_LIST, open, rows: leaves(now, entries, &ids), selected })
    };
    // The page's own values, once there is one: they have the list while another is fetched.
    with_live(|l| made(&l.now, &l.entries, l.chosen.as_ref().filter(|_| l.page == PageId::PluginsInstalled))).unwrap_or_else(|| {
        let now = app?;
        made(now, if let IndexNow::Ready { entries, .. } = &now.index { entries } else { &[] }, None)
    })
}

fn broken_name(b: &BrokenNow) -> &str {
    b.entry.as_ref().map_or(&b.id, Entry::shown_name)
}

/// The keywords of the installed plug-in chosen as the field shows them.
fn shown_keywords(l: &Live) -> String {
    l.chosen.as_deref().and_then(|id| installed_of(&l.now, id)).map(|p| join_keywords(&p.keywords)).unwrap_or_default()
}

/// The installed plug-in chosen, if it loads (the one the keywords and 启用 are for).
fn loaded(l: &Live) -> Option<&InstalledNow> {
    l.chosen.as_deref().and_then(|id| installed_of(&l.now, id))
}

/// 安装, 更新 or 重新安装 pressed for `id`: asked first, over the window, with 取消 under the keyboard.
fn ask(id: &str) {
    let asks = with_live(|l| {
        let e = l.entries.iter().find(|e| e.id == id).filter(|e| can_get(&l.now, id) && word_of(l, e).is_some())?;
        l.ask = Some((e.id.clone(), e.version));
        // What came of it, what was said of no plug-in, and what did what was asked: one that failed is still said.
        l.seen = l.now.outcomes.iter().filter(|o| o.ok || l.seen.contains(o) || o.plugin.as_deref().is_none_or(|of| of == id)).cloned().collect();
        Some(())
    });
    if asks.flatten().is_some() {
        super::focus_on(ids::CLOSE);
    }
}

/// 更新 or 重新安装 pressed on 我的扩展, where what it does stands beside it: at once, unless it starts to run all the time or
/// does more with a service of the person's.
fn update(entry: Option<Entry>) {
    let Some(e) = entry else { return };
    if with_live(|l| starts_to_stay(&l.now, &e) || asks_for_more(&l.now, &e)).unwrap_or(false) {
        ask(&e.id);
    } else {
        act(PluginsAct::Install { id: e.id, version: e.version });
    }
}

/// Where what the person did leads, when it is off the page.
pub fn leads(event: &Event) -> Option<Way> {
    with_live(|l| {
        let shown = || l.of.as_ref()?.plugin().filter(|id| is_here(&l.now, id)).map(String::from);
        match (l.page, event) {
            (_, Event::Select(list, row)) => behind(l, *list, *row).map(Way::Page),
            (PageId::PluginStore, Event::Enter(SEARCH)) if is_searching(l) => listed_here(l).first().map(|e| Way::Page(e.id.clone().into())),
            (_, Event::Press(list, row)) => {
                let card = on_card(l, *list, *row);
                if card.is_some_and(|c| c.entry.is_none() && is_to_come(l, c.news)) {
                    return Some(Way::Update);
                }
                let e = card.map_or_else(|| on_list(l, *list, *row), |c| c.entry).filter(|e| verb_of(l, e).is_none())?;
                let p = installed_of(&l.now, &e.id)?;
                Some(if p.opens() { Way::Open(e.id.clone()) } else { Way::Manage(e.id.clone()) })
            }
            (PageId::PluginStore, Event::Click(ids::TO_UPDATES)) => listed_ids(&l.now).next().cloned().map(Way::Manage),
            (PageId::PluginStore, Event::Click(ids::ALL_NEW)) => Some(Way::Page(Place::News)),
            (PageId::PluginPage, Event::Click(ids::STORY)) => shown_entry(l).map(|e| Way::Page(Place::Story(e.id.clone()))),
            (PageId::PluginPage, Event::Click(ids::DETAILS)) => shown_entry(l).map(|e| Way::Page(e.id.clone().into())),
            (PageId::PluginPage, Event::Click(ids::TO_UPDATE)) => told_of(l).filter(|c| c.entry.is_none() && is_to_come(l, c.news)).map(|_| Way::Update),
            (PageId::PluginPage, Event::Click(ids::MANAGE)) => shown().map(Way::Manage),
            (PageId::PluginPage, Event::Click(ids::OPEN)) => shown().filter(|id| installed_of(&l.now, id).is_some_and(InstalledNow::opens)).map(Way::Open),
            (PageId::PluginsInstalled, Event::Click(ids::OPEN)) => loaded(l).filter(|p| p.opens()).map(|p| Way::Open(p.id.clone())),
            (PageId::PluginsInstalled, Event::Click(ids::VIEW)) => l.chosen.clone().filter(|id| l.entries.iter().any(|e| &e.id == id)).map(|id| Way::Page(id.into())),
            (PageId::PluginsInstalled, Event::Click(ids::TO_STORE)) => Some(Way::Store(String::new())),
            (PageId::PluginsInstalled, Event::Click(id)) => l.own.opens(*id).and_then(|input| Some(Way::OpenWith(loaded(l)?.id.clone(), input))),
            _ => None,
        }
    })
    .flatten()
}

/// What the person did on one of the pages; true when the page took it.
pub fn event(event: &Event) -> bool {
    let Some(page) = with_live(|l| l.page) else { return false };
    if handed_event(event) {
        return true;
    }
    let over = match event {
        Event::Escape(SHEET) | Event::Click(ids::CLOSE) if with_live(|l| l.ask.is_some() || l.large.is_some()).unwrap_or(false) => {
            with_live(|l| (l.ask, l.large) = (None, None));
            true
        }
        Event::Click(ids::CLOSE) => true,
        Event::Click(ids::INSTALL) => {
            // The version the confirm showed. The app installs it, or says why not (the list changed, the plug-in is no
            // longer listed): the click always comes to something.
            let asked = with_live(|l| {
                let (id, version) = l.ask.take()?;
                l.seen.retain(|o| o.plugin.as_deref().is_some_and(|of| of != id));
                can_get(&l.now, &id).then_some((id, version))
            });
            if let Some((id, version)) = asked.flatten() {
                act(PluginsAct::Install { id, version });
            }
            true
        }
        _ => false,
    };
    over || match page {
        PageId::PluginStore => store_event(event),
        PageId::PluginPage => page_event(event),
        PageId::PluginsInstalled => installed_event(event),
        _ => false,
    }
}

/// What the person did was for installing from files of their own.
fn handed_event(event: &Event) -> bool {
    let closes = matches!(event, Event::Escape(SHEET) | Event::Click(ids::CLOSE));
    let (handed, from_file) = with_live(|l| (l.now.handed.clone(), l.from_file)).unwrap_or_default();
    match (event, handed) {
        (Event::Dropped(paths), _) => act(PluginsAct::Hand(paths.clone())),
        (_, Some(_)) if closes => act(PluginsAct::DropHanded),
        (Event::Click(ids::TAKE), Some(HandedNow::Offer(offer))) => {
            act(PluginsAct::TakeHanded(offer.number));
            with_live(|l| {
                // To what there is now to set and to open.
                if l.now.handed.is_none() && is_here(&l.now, &offer.id) {
                    l.onward = Some(Way::Manage(offer.id.clone()));
                }
            });
        }
        (Event::Click(ids::FROM_FILE), _) => {
            with_live(|l| l.from_file = true);
            super::focus_on(ids::CLOSE);
        }
        _ if closes && from_file => drop(with_live(|l| l.from_file = false)),
        (Event::Click(kind @ (ids::PICK_ZIP | ids::PICK_FOLDER)), _) if from_file => {
            with_live(|l| l.from_file = false);
            pick(*kind == ids::PICK_FOLDER);
        }
        _ => return false,
    }
    true
}

/// The system's dialog for a folder, or for a zip; what is chosen is handed over.
fn pick(folder: bool) {
    let Some(owner) = super::window() else { return };
    super::dirty();
    let title = text::FROM_FILE_TITLE.s();
    let picked = if folder { crate::dialogs::pick_folder(owner, title) } else { crate::dialogs::pick_file(owner, title, (text::ZIP_FILES.s(), "*.zip")) };
    // While it was up the program went on.
    if let Some(path) = picked.filter(|_| with_live(|_| ()).is_some()) {
        act(PluginsAct::Hand(vec![path]));
    }
}

/// Where what the person just did leads, once.
pub(super) fn onward() -> Option<Way> {
    with_live(|l| l.onward.take()).flatten()
}

fn fetch_index() {
    if with_live(|l| can_connect(&l.now)).unwrap_or(false) {
        act(PluginsAct::Refresh);
    }
}

/// 全部更新 pressed, on 商店 or on 我的扩展.
fn bring_all() {
    if with_live(|l| update_all(l).is_some_and(|b| b.enabled)).unwrap_or(false) {
        act(PluginsAct::UpdateAll);
    }
}

/// The button of a row that installs, updates or reinstalls its plug-in asks first.
fn press_on(list: Id, row: usize) {
    if let Some(id) = with_live(|l| on_list(l, list, row).map(|e| e.id.clone())).flatten() {
        ask(&id);
    }
}

/// The store shows `tab`, and looks for nothing any more.
fn turn_tab(tab: impl FnOnce(&Live) -> Option<Tab>) {
    let emptied = with_live(|l| {
        l.tab = tab(l)?;
        Some(!std::mem::take(&mut l.query).is_empty())
    });
    look_at_what_is_new();
    if emptied.flatten() == Some(true) {
        super::boxed();
    }
}

fn store_event(event: &Event) -> bool {
    match event {
        Event::Search(text) => search(text),
        Event::Choose(ids::TABS, at) => turn_tab(|l| tabs(l).get(*at).copied()),
        Event::Click(ids::SHOW_ALL) => turn_tab(|_| Some(Tab::All)),
        Event::Click(id) if (ids::SEE_ALL..ids::SEE_ALL + CATEGORIES.len() as Id).contains(id) => turn_tab(|_| CATEGORIES.get((id - ids::SEE_ALL) as usize).map(|c| Tab::Of(*c))),
        Event::Press(list @ (ids::STORE_LIST | ids::BOARD), row) => press_on(*list, *row),
        Event::Choose(ids::BOARD, at) => turn_card(*at),
        Event::Click(ids::REFRESH | ids::RETRY) => fetch_index(),
        Event::Click(ids::UPDATE_ALL) if with_live(|l| updates(l).is_some()).unwrap_or(false) => bring_all(),
        _ => return false,
    }
    true
}

/// Another of the large cards shows.
fn turn_card(at: usize) {
    with_live(|l| {
        let all = cards(l);
        let shown = all.get(card_shown(l, &all)).map(key_of);
        let Some(next) = all.get(at).map(key_of).filter(|next| shown.as_ref() != Some(next)) else { return };
        (l.card_before, l.card) = (shown, Some(next));
    });
    settle();
}

fn page_event(event: &Event) -> bool {
    match event {
        Event::Click(ids::GET) => {
            if let Some(id) = with_live(|l| l.of.as_ref()?.plugin().map(String::from)).flatten() {
                ask(&id);
            }
        }
        Event::Press(list, row) => press_on(*list, *row),
        Event::Seen(list, at, seen) => {
            with_live(|l| {
                l.in_sight.retain(|one| *one != (*list, *at));
                if *seen {
                    l.in_sight.push((*list, *at));
                }
            });
            settle();
        }
        Event::Click(ids::RETRY) => fetch_index(),
        Event::Choose(ids::SHOTS | SHEET, at) => {
            with_live(|l| {
                let there = shown_entry(l).and_then(Entry::shown_page).is_some_and(|p| *at < p.shots.len());
                l.large = there.then_some(*at);
            });
        }
        Event::Click(ids::SOURCE) => {
            if let Some(id) = with_live(|l| shown_entry(l).map(|e| e.id.clone())).flatten() {
                act(PluginsAct::Source(id));
            }
        }
        _ => return false,
    }
    true
}

fn installed_event(event: &Event) -> bool {
    let loaded_id = || with_live(|l| loaded(l).map(|p| p.id.clone())).flatten();
    let free = || with_live(|l| l.chosen.as_ref().is_some_and(|id| is_free(&l.now, id))).unwrap_or(false);
    let leaving = || with_live(|l| leaving_of(&l.now, l.chosen.as_deref()?).cloned()).flatten();
    if let Some(did) = with_live(|l| l.own.event(event)).flatten() {
        own_did(did);
        return true;
    }
    match event {
        Event::Escape(SHEET) => drop(with_live(|l| l.confirm_remove = None)),
        Event::Click(ids::CHECK_UPDATES) => fetch_index(),
        Event::Click(ids::UPDATE_ALL) => bring_all(),
        Event::Click(ids::ENABLE) => {
            let on = with_live(|l| loaded(l).and_then(|p| Some((p.id.clone(), p.enabled?)))).flatten();
            if let Some((id, on)) = on.filter(|_| free()) {
                act(PluginsAct::Enable(id, !on));
            }
        }
        Event::Click(ids::STAYS) => {
            if let Some((id, on)) = with_live(|l| loaded(l).filter(|p| p.can_stay()).map(|p| (p.id.clone(), p.stays))).flatten() {
                act(PluginsAct::Background(id, !on));
            }
        }
        Event::Click(ids::IN_ROW) => {
            if let Some((id, on)) = with_live(|l| loaded(l).and_then(|p| Some((p.id.clone(), p.in_row?)))).flatten() {
                act(PluginsAct::InRow(id, !on));
            }
        }
        Event::Click(ids::END) => {
            if let Some(id) = with_live(|l| loaded(l).filter(|p| p.running).map(|p| p.id.clone())).flatten() {
                act(PluginsAct::End(id));
            }
        }
        Event::Click(ids::ALLOW) => {
            let waits = with_live(|l| loaded(l).filter(|p| !p.may_run).map(|p| PluginsAct::Allow { id: p.id.clone(), place: p.place.clone() })).flatten();
            if let Some(allow) = waits.filter(|_| free()) {
                act(allow);
            }
        }
        Event::Click(ids::UPDATE) => update(with_live(|l| loaded(l).filter(|p| can_get(&l.now, &p.id)).and_then(|p| p.update.clone())).flatten()),
        Event::Click(ids::BACK_TO_STORE) => {
            if let Some(id) = loaded_id() {
                ask(&id);
            }
        }
        Event::Click(ids::REINSTALL) => {
            update(with_live(|l| l.chosen.as_deref().filter(|id| can_get(&l.now, id) && l.confirm_remove.is_none()).and_then(|id| reinstall_entry(&l.now, id)).cloned()).flatten());
        }
        Event::Click(ids::REMOVE) => {
            if !free() {
                return true;
            }
            match with_live(|l| l.chosen.clone().filter(|id| asks_itself(&l.now, id))).flatten() {
                Some(id) => act(PluginsAct::AskToLeave(id)),
                None => drop(with_live(|l| l.confirm_remove.clone_from(&l.chosen))),
            }
            super::focus_on(ids::CANCEL_REMOVE);
        }
        Event::Click(ids::CANCEL_REMOVE) => match leaving() {
            Some(l) => act(PluginsAct::Leave(l.id, false)),
            None => drop(with_live(|l| l.confirm_remove = None)),
        },
        Event::Click(ids::WAIT_NO_LONGER) => {
            if let Some(l) = leaving() {
                act(PluginsAct::WaitNoLonger(l.id));
                super::focus_on(ids::CANCEL_REMOVE);
            }
        }
        Event::Click(ids::CONFIRM_REMOVE) => {
            if let Some(l) = leaving().filter(|l| matches!(l.step, Leaving::Unheard(_))) {
                act(PluginsAct::Leave(l.id, true));
                return true;
            }
            let id = with_live(|l| l.confirm_remove.take()).flatten();
            if let Some(id) = id.filter(|_| free()) {
                act(PluginsAct::Remove(id));
            }
        }
        Event::Typed(ids::KEYWORDS, text) => {
            with_live(|l| {
                l.keywords.typed(text.clone());
                l.keywords_line.clear();
            });
        }
        Event::Enter(ids::KEYWORDS) | Event::Click(ids::SAVE_KEYWORDS) => {
            if let Some(id) = loaded_id().filter(|_| free()) {
                save_keywords(&id);
            }
        }
        Event::Escape(ids::KEYWORDS) => {
            with_live(|l| {
                let shown = shown_keywords(l);
                l.keywords.show(&shown);
                l.keywords_line.clear();
            });
        }
        Event::Click(ids::DEFAULT_KEYWORDS) => {
            if let Some(id) = loaded_id().filter(|_| free()) {
                act(PluginsAct::Keywords(id, None));
                with_live(|l| {
                    let shown = shown_keywords(l);
                    l.keywords.show(&shown);
                    l.keywords_line.clear();
                });
            }
        }
        _ => return false,
    }
    true
}

/// What the person did with the plug-in's own settings is carried out.
fn own_did(did: Did) {
    match did {
        Did::Acts(acts) => tell(Some(acts)),
        Did::Asks(cancel) => super::focus_on(cancel),
        Did::Records => super::own_record(),
        // The page is not held while the menu is up: what it shows may come meanwhile.
        Did::Menu { of, row, options, entries, at } => {
            if let Some(option) = super::popup(&entries, at).and_then(|i| options.get(i)) {
                tell(with_live(|l| l.own.chose(&of, &row, option).into_iter().collect()));
            }
        }
    }
    settle();
}

/// The keywords typed, checked and saved through the hooks; a refusal shows under the field and the text stays.
fn save_keywords(id: &str) {
    let words = parse_keywords(&with_live(|l| l.keywords.text().to_string()).unwrap_or_default());
    if check_keywords(&words).is_err() {
        with_live(|l| l.keywords_line = text::KEYWORDS_REFUSED.to_string());
        return;
    }
    act(PluginsAct::Keywords(id.to_string(), Some(words.clone())));
    with_live(|l| {
        let saved = l.now.installed.iter().any(|p| p.id == id && p.keywords == words);
        l.keywords_line = if saved { String::new() } else { l.now.line() };
        let shown = shown_keywords(l);
        l.keywords.show(&shown);
    });
}

/// Why the list is not a fresh one, or none; true for a line to show as a warning.
pub(super) fn store_status(now: &PluginsNow) -> Option<(String, bool)> {
    if let Some(why) = &now.offline {
        return Some((why.clone(), true));
    }
    if !now.store_allowed {
        return Some((text::STORE_OFF.to_string(), true));
    }
    match &now.index {
        IndexNow::NotFetched => Some((text::NOT_FETCHED.to_string(), false)),
        IndexNow::Fetching => Some((text::LOADING.to_string(), false)),
        IndexNow::Ready { refresh_failed, .. } => refresh_failed.as_ref().map(|why| (text::refresh_failed(why), true)),
        IndexNow::Failed(why) => Some((why.clone(), true)),
    }
}

fn line((text, warns): &(String, bool)) -> Item {
    if *warns { kit::warn(text) } else { kit::note(text) }
}

/// Why there is no list, and the button that may put that right.
fn no_list(now: &PluginsNow) -> Vec<Item> {
    let status = store_status(now).unwrap_or_default();
    let mut out = vec![line(&status)];
    if matches!(now.index, IndexNow::Failed(_) | IndexNow::NotFetched) && can_connect(now) {
        out.push(kit::buttons([kit::strong_if(ids::RETRY, if status.1 { text::RETRY.s() } else { text::REFRESH.s() }, true)]));
    }
    out
}

/// What of the window is these pages': the page's items, and what stands around them.
#[derive(Default)]
pub struct Drawn {
    pub items: Vec<Item>,
    pub foot: Vec<Item>,
    /// At the end of the title's line.
    pub lead: Vec<Button>,
    /// Over the page: what of the store it shows.
    pub tabs: Option<Tabs>,
    pub sheet: Option<Sheet>,
    /// Over the page, and from where the page comes.
    pub bar: Option<Bar>,
    pub comes: Comes,
}

/// `recording`: keys pressed are recorded for a setting of the plug-in's own; and what was said of the last ones.
pub fn drawn(recording: bool, said: Option<&str>) -> Drawn {
    with_live(|l| {
        let mut out = match l.page {
            PageId::PluginStore => store_drawn(l),
            PageId::PluginPage => Drawn { items: page_items(l), sheet: large(l), ..Drawn::default() },
            PageId::PluginsInstalled => installed_drawn(l, recording, said),
            _ => Drawn::default(),
        };
        if let Some(asks) = handed(l).or_else(|| asks(l)) {
            out.sheet = Some(asks);
        }
        out
    })
    .unwrap_or_default()
}

fn store_drawn(l: &Live) -> Drawn {
    let now = &l.now;
    let mut items: Vec<Item> = now.alerts.iter().map(|a| kit::warn(a)).collect();
    let status = store_status(now);
    let nothing = l.entries.is_empty() && !matches!(now.index, IndexNow::Ready { .. });
    let mut empty = Vec::new();
    if nothing {
        empty = no_list(now);
    } else {
        items.extend(status.as_ref().filter(|(_, warns)| *warns).map(line));
        if l.entries.is_empty() {
            empty.push(kit::note(text::EMPTY_STORE.s()));
        } else {
            empty.extend([Item::Heading(text::not_found(l.query.trim())), kit::note(text::TRY_ANOTHER.s()), kit::buttons([kit::button(ids::SHOW_ALL, text::SHOW_ALL.s())])]);
        }
    }
    let parts = parts(l);
    // Of those with a row it is said there; that the list is being fetched, in the list's place.
    let shown = |id: &str| parts.iter().flat_map(|p| &p.entries).any(|e| e.id == id);
    items.extend(now.getting.iter().filter(|g| !g.waits && !shown(&g.id)).map(|g| kit::note(&g.line)));
    items.extend(now.outcomes.iter().filter(|o| !l.seen.contains(o) && !o.plugin.as_deref().is_some_and(shown)).map(|o| line(&(o.text.clone(), !o.ok))));
    let searching = is_searching(l);
    if shows_front(l) {
        items.extend(board(l).into_iter().flat_map(|b| [Item::Board(b), Item::Gap]));
    }
    items.extend(updates(l).into_iter().flat_map(|b| [Item::Banner(b), Item::Gap]));
    if shows_front(l) && !l.front.collections.is_empty() {
        items.extend([Item::Sets { id: ids::SETS, sets: l.front.collections.iter().map(|c| set(l, c)).collect() }, Item::Gap]);
    }
    let some = parts.iter().any(|p| !p.entries.is_empty());
    let shelves = parts.iter().map(|p| Shelf {
        title: p.title.clone(),
        more: p.of.and_then(|of| CATEGORIES.iter().position(|c| *c == of)).map(|at| kit::button(ids::SEE_ALL + at as Id, text::SEE_ALL.s())),
        rows: p.entries.iter().map(|e| Ware { shot: first_shot(now, e).filter(|_| searching), ..ware(l, e) }).collect(),
    });
    items.push(Item::Goods { id: ids::STORE_LIST, shelves: shelves.collect(), empty });
    if some {
        let listed = match (&now.index, &status) {
            (IndexNow::Ready { age_secs, .. }, _) => text::listed(l.entries.len(), *age_secs),
            (_, Some((text, _))) => text.clone(),
            _ => String::new(),
        };
        items.extend([Item::Gap, kit::note(&listed), kit::note(text::SOURCE.s())]);
    }
    let tabs = (!nothing).then(|| {
        let all = tabs(l);
        Tabs {
            id: ids::TABS,
            options: all.iter().map(|t| t.title().to_string()).collect(),
            selected: all.iter().position(|t| *t == l.tab).filter(|_| !searching),
            // Refresh.
            button: Some(kit::button_if(ids::REFRESH, "\u{E72C}", can_connect(now))),
        }
    });
    Drawn { items, tabs, ..Drawn::default() }
}

/// On 发现, the plug-ins an update waits for: all of them are brought in at once, or where each has to be answered for, they
/// are looked at.
fn updates(l: &Live) -> Option<Banner> {
    let now = &l.now;
    let waiting: Vec<&String> = listed_ids(now).take(now.updates()).collect();
    if waiting.is_empty() || l.tab != Tab::Front || is_searching(l) {
        return None;
    }
    let name = |id: &str| installed_of(now, id).map(|p| p.name.clone()).or_else(|| broken_of(now, id).map(|b| broken_name(b).to_string())).unwrap_or_default();
    Some(Banner {
        pictures: waiting.iter().map(|id| icon(now, &l.entries, id)).collect(),
        name: text::updates(waiting.len()),
        line: waiting.iter().map(|id| name(id)).collect::<Vec<_>>().join(tr!("、", ", ")),
        button: Some(update_all(l).unwrap_or_else(|| kit::button(ids::TO_UPDATES, text::SEE.s()))),
    })
}

/// The large cards, and the way to all that is new, which is there without a card too.
fn board(l: &Live) -> Option<Board> {
    let cards = cards(l);
    let all = !cards.is_empty() || !front::updated(&l.entries, &l.today).is_empty();
    all.then(|| Board { id: ids::BOARD, shown: card_shown(l, &cards), tales: cards.iter().map(|c| tale(l, c, Cut::Large)).collect(), all: Some(kit::button(ids::ALL_NEW, text::SEE_NEW.s())) })
}

/// A card, with its picture so large.
fn tale(l: &Live, card: &Card, cut: Cut) -> Tale {
    let news = card.news.shown();
    let (picture, name, end) = match card.entry {
        Some(e) => (icon(&l.now, &l.entries, &e.id), e.shown_name().to_string(), act_of(l, e)),
        None => (logo(), PROGRAM.to_string(), is_to_come(l, &news).then(|| Act { label: text::UPDATE.into(), enabled: true, ..Act::default() })),
    };
    let feature = news.kind == Kind::Feature;
    Tale {
        key: key_of(card),
        cover: Cover { picture: l.now.pictures.get(&cut.key(&news.cover.image.sha256)).cloned(), ground: news::colour(&news.cover.background).unwrap_or_default(), ink: news.cover.ink.rgb() },
        mark: if feature { text::NEW_FEATURE } else { text::IS_NEW }.into(),
        fresh: !feature,
        when: text::came(&news.date, &l.today, feature.then_some(news.since.as_str())),
        title: news.title.clone(),
        line: news.lead.clone(),
        points: news.points.clone(),
        picture,
        name,
        end,
        more: if feature { text::STORY.into() } else { String::new() },
    }
}

/// What the program itself is called, in either language.
const PROGRAM: &str = "FinalTools";

/// The program's logo as it stands where a plug-in has its icon.
fn logo() -> Option<Picture> {
    thread_local!(static LOGO: Option<Picture> = crate::app::large_logo());
    LOGO.with(Clone::clone)
}

/// Whether a feature of FinalTools itself is of a version later than the one that runs.
fn is_to_come(l: &Live, news: &News) -> bool {
    Version::parse(&news.since).zip(Version::parse(l.now.program)).is_some_and(|(since, runs)| runs < since)
}

/// Plug-ins that go together, as a card.
fn set(l: &Live, c: &news::Collection) -> Together {
    let (title, line) = c.shown();
    Together { key: c.title.clone(), title: title.into(), line: line.into(), ground: news::colour(&c.background).unwrap_or_default(), ink: c.ink.rgb(), pictures: of_these(l, &c.plugins).into_iter().map(|e| icon(&l.now, &l.entries, &e.id)).collect() }
}

/// What a picture of the store is kept under where it is only shown small.
pub fn small(sha256: &str) -> String {
    format!("{sha256} small")
}

/// The first screenshot of a plug-in, as it is there: small, or large from its own page.
fn first_shot(now: &PluginsNow, e: &Entry) -> Option<Shot> {
    let page = e.shown_page()?;
    let first = page.shots.first()?;
    let kept = |key: &str| now.pictures.get(key).cloned();
    Some(Shot { title: first.title.clone(), picture: kept(&small(&first.image.sha256)).or_else(|| kept(&first.image.sha256)) })
}

/// A row of the store, whose line says what a step does with the plug-in while there is something to say of it.
fn ware(l: &Live, e: &Entry) -> Ware {
    let now = &l.now;
    let standing = standing(now, e);
    let (line, tone) = said_of(l, e, true).unwrap_or_else(|| match &standing {
        Standing::NeedsNewerHost | Standing::NotUpdated => (cannot(&standing).to_string(), Tone::Warning),
        Standing::Broken => (broken_of(now, &e.id).map(why).unwrap_or_default(), Tone::Warning),
        _ => (summary(e), Tone::Secondary),
    });
    Ware { key: e.id.clone(), picture: icon(&l.now, &l.entries, &e.id), name: e.shown_name().to_string(), line, tone, end: act_of(l, e), ..Ware::default() }
}

/// The button of a plug-in's row, or card.
fn act_of(l: &Live, e: &Entry) -> Option<Act> {
    let now = &l.now;
    if let Some(g) = now.getting(&e.id) {
        Some(Act { label: underway(g).into(), sign: ring(g), ..Act::default() })
    } else if let Some(label) = verb_of(l, e) {
        Some(Act { label: label.into(), strong: false, enabled: can_get(now, &e.id), sign: None })
    } else {
        installed_of(now, &e.id).map(|p| Act { label: if p.opens() { text::OPEN } else { text::MANAGE }.into(), strong: false, enabled: true, sign: None })
    }
}

/// In the button's place while it comes: how much of it has, when that is known.
fn ring(g: &GettingNow) -> Option<Sign> {
    (!g.waits).then(|| g.part.map_or(Sign::Busy, Sign::Part))
}

/// In place of the word on the button of one that is on its way.
fn underway(g: &GettingNow) -> &'static str {
    if g.waits { text::WAITING.s() } else { text::FETCHING.s() }
}

/// What a step does with a plug-in, or what the last one came to; `hints` how to open one that was installed.
fn said_of(l: &Live, e: &Entry, hints: bool) -> Option<(String, Tone)> {
    let now = &l.now;
    if let Some(g) = now.getting(&e.id) {
        return Some((g.line.clone(), Tone::Secondary));
    }
    let o = now.outcomes.iter().find(|o| !l.seen.contains(o) && o.plugin.as_ref() == Some(&e.id))?;
    let opens = installed_of(now, &e.id).filter(|p| hints && o.ok && p.opens()).and_then(|p| p.keywords.first());
    Some((ft_common::lang::sentences([&*o.text, &opens.map(|k| text::try_it(k)).unwrap_or_default()]), if o.ok { Tone::Text } else { Tone::Warning }))
}

fn fact(name: &str, text: impl Into<String>) -> Option<Fact> {
    let text = text.into();
    (!text.is_empty()).then(|| Fact { name: name.into(), text, ..Fact::default() })
}

/// The page that is no tab of the store.
fn page_items(l: &Live) -> Vec<Item> {
    let now = &l.now;
    let mut out: Vec<Item> = now.alerts.iter().map(|a| kit::warn(a)).collect();
    if l.entries.is_empty() && !matches!(now.index, IndexNow::Ready { .. }) {
        out.extend(no_list(now));
        return out;
    }
    let shown = match &l.of {
        Some(Place::Plugin(_)) => shown_entry(l).map(|e| plugin_items(l, e)),
        Some(Place::Story(_) | Place::Own(_)) => told_of(l).map(|card| story_items(l, &card)),
        Some(Place::News) => Some(news_items(l)),
        Some(Place::Together(title)) => together(l, title).map(|c| together_items(l, c)),
        None => None,
    };
    out.extend(shown.unwrap_or_else(|| vec![kit::note(text::NOT_LISTED.s())]));
    out
}

/// What of a step with plug-ins no row on the page says: what the last one came to, and that the list could not be had.
fn said_here(l: &Live, shown: &dyn Fn(&str) -> bool) -> Vec<Item> {
    let now = &l.now;
    let status = store_status(now).filter(|(_, warns)| *warns);
    let said = now.outcomes.iter().filter(|o| !l.seen.contains(o) && !o.plugin.as_deref().is_some_and(shown));
    status.iter().map(line).chain(said.map(|o| line(&(o.text.clone(), !o.ok)))).collect()
}

/// All that is new, by when it came.
fn news_items(l: &Live) -> Vec<Item> {
    let mut out = vec![Item::Name { title: text::ALL_NEW.into(), note: String::new() }];
    let (told, listed) = (news(l), front::updated(&l.entries, &l.today));
    out.extend(said_here(l, &|id| listed.iter().any(|(e, _)| e.id == id)));
    let mut some = false;
    for (at, (ago, title)) in GROUPS.iter().enumerate() {
        let (cards, rows) = (cards_then(l, &told, *ago), rows_then(l, &listed, *ago));
        let mut title = title.to_string();
        some |= !cards.is_empty() || !rows.is_empty();
        if !cards.is_empty() {
            let tales = cards.iter().map(|c| tale(l, c, Cut::Small)).collect();
            out.extend([Item::Gap, Item::Tales { id: ids::CARDS + at as Id, title: std::mem::take(&mut title), tales }]);
        }
        if !rows.is_empty() {
            let brought = |e: &Entry| text::version_brought(&e.version, e.shown_page().and_then(|p| p.changes.first().cloned()).as_deref());
            let rows = rows.into_iter().map(|e| {
                let ware = ware(l, e);
                // A step, or why it cannot be installed, goes before what is new.
                if said_of(l, e, true).is_none() && ware.tone == Tone::Secondary { Ware { line: brought(e), ..ware } } else { ware }
            });
            out.extend([Item::Gap, Item::Goods { id: ids::UPDATED + at as Id, shelves: vec![Shelf { title, more: None, rows: rows.collect() }], empty: Vec::new() }]);
        }
    }
    if !some {
        out.extend([Item::Gap, kit::note(text::NOTHING_NEW.s())]);
    }
    out
}

/// The plug-ins that go together.
fn together_items(l: &Live, c: &news::Collection) -> Vec<Item> {
    let (title, note) = c.shown();
    let mut out = vec![Item::Name { title: title.into(), note: note.into() }];
    out.extend(said_here(l, &|id| c.plugins.iter().any(|p| p == id)));
    out.extend([Item::Gap, Item::Goods { id: ids::GROUP, shelves: vec![Shelf { title: String::new(), more: None, rows: of_these(l, &c.plugins).into_iter().map(|e| ware(l, e)).collect() }], empty: Vec::new() }]);
    out
}

/// What a feature changed, and how to use it.
fn story_items(l: &Live, card: &Card) -> Vec<Item> {
    let now = &l.now;
    let news = card.news.shown();
    let opening = tale(l, card, Cut::Large);
    let (picture, name) = (opening.picture.clone(), opening.name.clone());
    let mut out = vec![Item::Opening(Box::new(opening))];
    match card.entry {
        Some(e) => {
            let standing = standing(now, e);
            let button = match verb_of(l, e) {
                Some(label) => {
                    let (label, sign) = now.getting(&e.id).map_or((label, None), |g| (underway(g), ring(g)));
                    Some(Button { sign, ..kit::strong_if(ids::GET, label, can_get(now, &e.id)) })
                }
                None if installed_of(now, &e.id).is_some_and(InstalledNow::opens) => Some(kit::strong_if(ids::OPEN, text::OPEN.s(), true)),
                None => is_here(now, &e.id).then(|| kit::button(ids::MANAGE, text::MANAGE.s())),
            };
            out.push(Item::Banner(Banner { pictures: vec![picture], name, line: summary(e), button }));
            out.extend(said_of(l, e, true).map(|(text, tone)| Item::Text { text, tone }));
            if !cannot(&standing).is_empty() {
                out.push(kit::warn(cannot(&standing)));
            }
            out.extend(store_status(now).filter(|(_, warns)| *warns).as_ref().map(line));
        }
        None => {
            let button = is_to_come(l, &news).then(|| kit::strong_if(ids::TO_UPDATE, text::UPDATE.s(), true));
            out.push(Item::Banner(Banner { pictures: vec![picture], name, line: text::version_here(now.program), button }));
        }
    }
    if !news.before.is_empty() {
        out.extend([Item::Gap, Item::Change([(text::BEFORE.into(), news.before.clone()), (text::NOW.into(), news.now.clone())])]);
    }
    let told = news.sections.iter().map(|s| Told { title: s.title.clone(), text: s.text.clone(), shown: s.image.as_ref().map(|i| now.pictures.get(&Cut::Beside.key(&i.sha256)).cloned()) });
    out.extend([Item::Gap, Item::Told { title: text::CHANGED.into(), told: told.collect() }, Item::Gap, Item::Steps { title: text::HOW.into(), steps: news.steps.clone() }]);
    if !news.requires.is_empty() {
        out.push(kit::note(&text::requires(&news.requires)));
    }
    if let Some(e) = card.entry {
        let page = e.shown_page().map(Cow::into_owned).unwrap_or_default();
        if news.since == e.version.to_string() && !page.changes.is_empty() {
            let block = Block { title: text::version_of(&news.since), note: text::day(&page.released), lines: page.changes, ..Block::default() };
            out.extend([Item::Gap, Item::About { title: text::IN_FULL.into(), blocks: vec![block] }]);
        }
        out.extend([Item::Gap, kit::buttons([kit::button(ids::DETAILS, text::DETAILS.s())])]);
    }
    out
}

fn plugin_items(l: &Live, e: &Entry) -> Vec<Item> {
    let now = &l.now;
    let mut out: Vec<Item> = Vec::new();
    let standing = standing(now, e);
    let (broken, installed) = (broken_of(now, &e.id), installed_of(now, &e.id));
    let mut buttons: Vec<Button> = Vec::new();
    if let Some(label) = verb(&standing, broken) {
        let (label, sign) = now.getting(&e.id).map_or((label, None), |g| (underway(g), ring(g)));
        buttons.push(Button { sign, ..kit::strong_if(ids::GET, label, can_get(now, &e.id)) });
    } else if installed.is_some_and(InstalledNow::opens) {
        buttons.push(kit::strong_if(ids::OPEN, text::OPEN.s(), true));
    }
    if installed.is_some() || broken.is_some() {
        buttons.push(kit::button(ids::MANAGE, text::MANAGE.s()));
    }
    let version = match &standing {
        Standing::Updatable { installed } => text::from_to(installed, &e.version),
        Standing::Installed(v) => v.to_string(),
        _ => e.version.to_string(),
    };
    let keys = installed.map_or(&e.keywords, |p| &p.keywords);
    let note = keys.first().map(|k| text::try_it(k)).unwrap_or_default();
    let page = e.shown_page().map(Cow::into_owned).unwrap_or_default();
    out.push(Item::Hero(Hero { picture: icon(&l.now, &l.entries, &e.id), icon: None, name: e.shown_name().to_string(), line: summary(e), note, tags: broken.map(|b| broken_mark(b).to_string()).into_iter().collect(), buttons, switch: None, large: true }));
    out.extend(said_of(l, e, false).map(|(text, tone)| Item::Text { text, tone }));
    out.extend(broken.map(|b| kit::warn(&why(b))));
    if !cannot(&standing).is_empty() {
        out.push(kit::warn(cannot(&standing)));
    }
    if let Standing::Installed(v) = &standing {
        if *v != e.version {
            out.push(kit::note(&text::version_installed_newer(v, &e.version)));
        }
    }
    if let Some((status, true)) = store_status(now) {
        out.push(kit::warn(&status));
    }
    let cell = |name: ft_common::lang::Text, text: &str, note: &str| Cell { name: name.into(), text: text.into(), note: note.into() };
    let mut cells = Vec::new();
    cells.extend(keys.first().map(|k| cell(text::OPENS_WITH, k, text::TYPE_IT.s())));
    cells.extend(page.online.map(|online| cell(text::NETWORK, if online { text::ONLINE } else { text::OFFLINE }.s(), "")));
    cells.push(cell(text::IN_BACKGROUND, if e.background { text::STAYS_RUNNING } else { text::ENDS }.s(), ""));
    cells.push(cell(text::SIZE, &text::size(e.size), &text::version_of(&version)));
    out.push(Item::Cells(cells));
    let news = front::news(&[], std::slice::from_ref(e), &l.today).into_iter().find(|c| c.news.kind == Kind::Feature);
    if let Some(news) = news.map(|c| c.news.shown()) {
        out.push(Item::Banner(Banner { pictures: Vec::new(), name: text::CHANGED.into(), line: news.points.join(" · "), button: Some(kit::button(ids::STORY, text::STORY.s())) }));
    }
    if !page.shots.is_empty() {
        out.push(Item::Shots { id: ids::SHOTS, shots: page.shots.iter().map(|s| shot(now, s)).collect() });
    }
    let does = if page.features.is_empty() { vec![e.shown_description().to_string()] } else { page.features };
    let mut blocks = vec![Block { title: text::DOES.into(), lines: does, ..Block::default() }];
    if !page.changes.is_empty() {
        let updates = matches!(standing, Standing::Updatable { .. });
        let day = text::day(&page.released);
        let note = if day.is_empty() { e.version.to_string() } else { format!("{} · {day}", e.version) };
        blocks.push(Block { title: if updates { text::THIS_UPDATE } else { text::NEWS }.into(), note, lines: page.changes, ..Block::default() });
    }
    out.extend([Item::Gap, Item::About { title: String::new(), blocks }]);
    let running = if page.running.is_empty() && e.background { text::BACKGROUND.to_string() } else { page.running };
    // Globe, and what goes on by itself.
    let told = [(text::NETWORK, '\u{E774}', page.network), (text::IN_BACKGROUND, '\u{E895}', running)];
    let blocks: Vec<Block> = told.into_iter().filter(|(_, _, line)| !line.is_empty()).map(|(title, glyph, line)| Block { glyph: Some(glyph), title: title.into(), lines: vec![line], ..Block::default() }).collect();
    if !blocks.is_empty() {
        out.extend([Item::Gap, Item::About { title: text::PRIVACY.into(), blocks }]);
    }
    let facts = [
        fact(tr!("开发者", "Developer"), e.author.clone()),
        fact(tr!("需要", "Requires"), page.needs),
        fact(tr!("费用", "Price"), page.cost),
        keys.get(1..).filter(|more| !more.is_empty()).map(|more| Fact { name: text::ALSO.into(), keys: more.to_vec(), ..Fact::default() }),
        fact(tr!("说明", "Notes"), page.note),
        Some(Fact { name: tr!("源代码", "Source Code").into(), text: text::ON_GITHUB.into(), link: Some(ids::SOURCE), ..Fact::default() }),
    ];
    out.extend([Item::Gap, Item::Facts { title: text::ABOUT.into(), facts: facts.into_iter().flatten().collect() }]);
    let alike = alike(l);
    if !alike.is_empty() {
        out.extend([Item::Gap, Item::Goods { id: ids::ALIKE, shelves: vec![Shelf { title: text::ALIKE.into(), more: None, rows: alike.into_iter().map(|e| ware(l, e)).collect() }], empty: Vec::new() }]);
    }
    out
}

fn shot(now: &PluginsNow, s: &ft_plugin_store::page::Shot) -> Shot {
    Shot { title: s.title.clone(), picture: now.pictures.get(&s.image.sha256).cloned() }
}

/// The screenshot made large.
fn large(l: &Live) -> Option<Sheet> {
    let page = shown_entry(l)?.shown_page()?;
    let shots = &page.shots;
    let at = l.large?;
    Some(Sheet::Look { shot: shot(&l.now, shots.get(at)?), at, of: shots.len() })
}

/// What stands before an install and an update: what it is, where it comes from, what a plug-in can do, and whether it
/// runs all the time.
fn asks(l: &Live) -> Option<Sheet> {
    let (id, version) = l.ask.as_ref()?;
    let e = l.entries.iter().find(|e| &e.id == id && &e.version == version)?;
    let label = word_of(l, e)?;
    let back = goes_back(&l.now, e);
    let version = match standing(&l.now, e) {
        Standing::Updatable { installed } => text::from_to(&installed, &e.version),
        Standing::Installed(installed) if back => text::from_to(&installed, &e.version),
        _ => e.version.to_string(),
    };
    let mut texts = Vec::new();
    if starts_to_stay(&l.now, e) {
        texts.push(kit::warn(&text::starts_to_stay(e.shown_name(), &e.version)));
    } else if e.background {
        texts.push(kit::text(text::BACKGROUND.s()));
    }
    if asks_for_more(&l.now, e) {
        texts.push(kit::warn(&text::asks_for_more(e.shown_name(), &e.version)));
    }
    texts.extend([kit::text(text::TRUST.s()), kit::note(text::SOURCE.s())]);
    Some(Sheet::Ask {
        icon: None,
        picture: icon(&l.now, &l.entries, id),
        title: if back { text::ask_back(e.shown_name()) } else { text::ask(label, e.shown_name()) },
        note: format!("{version} · {} · {}", text::size(e.size), e.author),
        texts,
        buttons: vec![kit::button(ids::CLOSE, text::CANCEL.s()), kit::strong_if(ids::INSTALL, label, can_get(&l.now, id))],
    })
}

/// What is asked about files of the person's own, or said of them; or which there are, where the way there is the button's.
fn handed(l: &Live) -> Option<Sheet> {
    let now = &l.now;
    let sheet = |title: String, texts: Vec<Item>, buttons: Vec<Button>| Sheet::Ask { icon: None, picture: None, title, note: String::new(), texts, buttons };
    let o = match &now.handed {
        Some(HandedNow::Refused { title, why }) => return Some(sheet(title.clone(), vec![kit::warn(why)], vec![kit::button(ids::CLOSE, text::CLOSE.s())])),
        Some(HandedNow::Offer(offer)) => offer,
        None => {
            let buttons = vec![kit::button(ids::CLOSE, text::CANCEL.s()), kit::button(ids::PICK_FOLDER, text::PICK_FOLDER.s()), kit::button(ids::PICK_ZIP, text::PICK_ZIP.s())];
            return l.from_file.then(|| sheet(text::FROM_FILE_TITLE.into(), vec![kit::text(text::FROM_FILE_NOTE.s())], buttons));
        }
    };
    let here = installed_of(now, &o.id);
    let verb = if is_here(now, &o.id) { text::REPLACE.s() } else { text::INSTALL.s() };
    let mut texts = vec![kit::warn(text::OWN_FILE.s())];
    if let Some(p) = here {
        texts.push(kit::text(&text::replaces(&p.version, !p.hand_made)));
    }
    if o.background {
        let starts = here.is_some_and(|p| !p.background && !p.stays());
        texts.push(if starts { kit::warn(&text::starts_to_stay(&o.name, &o.version)) } else { kit::text(text::BACKGROUND.s()) });
    }
    if here.is_some_and(|p| o.app.as_ref().is_some_and(|app| app.asks_more_than(p.app.as_ref()))) {
        texts.push(kit::warn(&text::asks_for_more(&o.name, &o.version)));
    }
    texts.push(kit::text(text::TRUST.s()));
    if !o.left.is_empty() {
        texts.push(kit::note(&text::left_out(&o.left)));
    }
    texts.push(kit::note(&text::from_file(&o.path)));
    let version = here.map_or_else(|| o.version.to_string(), |p| text::from_to(&p.version, &o.version));
    Some(Sheet::Ask {
        icon: None,
        picture: o.picture.clone(),
        title: text::ask(verb, &o.name),
        note: format!("{version} · {} · {}", text::size(o.size), o.author),
        texts,
        buttons: vec![kit::button(ids::CLOSE, text::CANCEL.s()), kit::strong_if(ids::TAKE, verb, true)],
    })
}

/// Only a long list of visible rows pays for indexing the folders and the store. Keep the first
/// occurrence just like the individual lookups, and take the order (including repeats) from `ids`.
fn leaves(now: &PluginsNow, entries: &[Entry], ids: &[String]) -> Vec<Leaf> {
    if ids.len() < 256 {
        return ids.iter().map(|id| leaf(id, icon(now, entries, id), installed_of(now, id), || broken_of(now, id))).collect();
    }

    let installed = first_by_id(&now.installed, |p| &p.id);
    let broken = first_by_id(&now.broken, |b| &b.id);
    let store = first_by_id(entries, |e| &e.id);
    ids.iter().map(|id| {
        let id = id.as_str();
        let picture = picture(now, store.get(id).copied(), id);
        leaf(id, picture, installed.get(id).copied(), || broken.get(id).copied())
    }).collect()
}

/// A plug-in as the column lists it: under its name what there is to know of it before its page is opened, if anything.
fn leaf<'a>(id: &str, picture: Option<Picture>, installed: Option<&InstalledNow>, broken: impl FnOnce() -> Option<&'a BrokenNow>) -> Leaf {
    if let Some(p) = installed {
        let mark = if !p.may_run {
            text::HAND_MADE_MARK.to_string()
        } else if p.enabled.is_none() {
            text::STATE_UNKNOWN_MARK.to_string()
        } else if p.enabled == Some(false) {
            text::DISABLED_MARK.to_string()
        } else if let Some(e) = &p.update {
            text::from_to(&p.version, &e.version)
        } else {
            String::new()
        };
        return Leaf { picture, name: p.name.clone(), note: mark };
    }
    let b = broken();
    Leaf { picture, name: b.map_or(id, broken_name).to_string(), note: b.map(broken_mark).unwrap_or_default().to_string() }
}

/// 全部更新, over those an update waits for.
fn update_all(l: &Live) -> Option<Button> {
    (l.now.together > 0).then(|| kit::button_if(ids::UPDATE_ALL, text::UPDATE_ALL.s(), can_connect(&l.now)))
}

fn installed_drawn(l: &Live, recording: bool, said_of_keys: Option<&str>) -> Drawn {
    let now = &l.now;
    let mut items: Vec<Item> = now.alerts.iter().map(|a| kit::warn(a)).collect();
    let doing = now.getting.iter().filter(|g| !g.waits).map(|g| &g.line).filter(|line| now.busy.as_ref() != Some(line));
    let said: Vec<Item> = now.busy.iter().chain(doing).map(|b| kit::note(b)).chain(now.said().map(|o| line(&(o.text.clone(), !o.ok)))).collect();
    if now.installed.is_empty() && now.broken.is_empty() {
        items.extend(said);
        items.push(Item::Shelf { id: ids::INSTALLED_LIST, rows: Vec::new(), empty: vec![kit::text(text::EMPTY_INSTALLED.s()), kit::buttons([kit::strong_if(ids::TO_STORE, text::GO_TO_STORE.s(), true), kit::button(ids::FROM_FILE, text::FROM_FILE.s())])] });
        return Drawn { items, ..Drawn::default() };
    }
    // A page of the plug-in's own below the first has the whole place.
    if let Some((p, bar)) = loaded(l).and_then(|p| Some((p, l.own.bar(&p.name)?))) {
        let own = l.own.items(now, p, recording, said_of_keys);
        return Drawn { items: own, sheet: l.own.sheet(icon(now, &l.entries, &p.id)), bar: Some(bar), comes: l.own.comes(), ..Drawn::default() };
    }
    // Each time the page opens the list is fetched, and nothing on the page moves for it: the button says so.
    let fetching = now.index == IndexNow::Fetching;
    let check = kit::button_if(ids::CHECK_UPDATES, if fetching { text::LOADING.s() } else { text::CHECK_UPDATES.s() }, !fetching && can_connect(now));
    items.extend(store_status(now).filter(|(_, warns)| *warns).map(|status| line(&status)));
    let mut foot = Vec::new();
    let mut bar = None;
    if let Some(p) = loaded(l) {
        installed_items(l, p, l.own.items(now, p, recording, said_of_keys), &mut items, &mut foot);
        bar = Some(Bar { back: None, title: p.name.clone(), picture: icon(now, &l.entries, &p.id) });
    } else if let Some(b) = l.chosen.as_deref().and_then(|id| broken_of(now, id)) {
        broken_items(l, b, &mut items, &mut foot);
    }
    items.extend(said);
    let sheet = l.own.sheet(l.chosen.as_deref().and_then(|id| icon(now, &l.entries, id))).or_else(|| removes(l));
    Drawn { items, foot, tabs: None, lead: update_all(l).into_iter().chain([check, kit::button(ids::FROM_FILE, text::FROM_FILE.s())]).collect(), sheet, bar, comes: l.own.comes() }
}

/// What 移除… asks first, unless the plug-in does.
fn removes(l: &Live) -> Option<Sheet> {
    let id = l.confirm_remove.as_deref()?;
    let name = installed_of(&l.now, id).map(|p| p.name.as_str()).or_else(|| broken_of(&l.now, id).map(broken_name))?;
    let buttons = vec![kit::button(ids::CANCEL_REMOVE, text::CANCEL.s()), kit::strong_if(ids::CONFIRM_REMOVE, text::CONFIRM_REMOVE.s(), true)];
    Some(Sheet::Ask { picture: icon(&l.now, &l.entries, id), icon: None, title: text::remove(name), note: String::new(), texts: vec![kit::warn(&text::confirm_remove(name))], buttons })
}

/// A card of the program's own rows about the plug-in.
fn card(rows: Vec<Setting>) -> Item {
    Item::Group(Group { rows, ..Group::default() })
}

/// 在商店查看 and 移除…, and how the plug-in answers where it is asked before it goes.
fn remove_items(l: &Live, id: &str, name: &str, items: &mut Vec<Item>) {
    let cancel = || kit::button(ids::CANCEL_REMOVE, text::CANCEL.s());
    let listed = l.entries.iter().any(|e| e.id == id);
    let view = listed.then(|| Setting { id: ids::VIEW, title: text::VIEW.to_string(), set: Set::Link(String::new(), Default::default()), ..Setting::default() });
    let remove = Setting { id: ids::REMOVE, title: text::REMOVE.to_string(), off: !is_free(&l.now, id) || l.confirm_remove.as_deref() == Some(id), set: Set::Button { label: String::new(), danger: true, busy: false }, ..Setting::default() };
    items.push(Item::Gap);
    items.push(card(view.into_iter().chain([remove]).collect()));
    match leaving_of(&l.now, id).map(|l| &l.step) {
        Some(Leaving::Unheard(unheard)) => items.extend([kit::warn(unheard), kit::buttons([kit::button(ids::CONFIRM_REMOVE, text::CONFIRM_REMOVE.s()), cancel()])]),
        // 取消 stands where 移除 comes, so that a second press of 不再等待 removes nothing.
        Some(Leaving::Asked) => items.extend([kit::note(&text::asked_there(name)), kit::buttons([cancel(), kit::button(ids::WAIT_NO_LONGER, text::WAIT_NO_LONGER.s())])]),
        Some(Leaving::Goes) => items.push(kit::note(&text::goes_next(name))),
        None => {}
    }
}

/// The head of the one chosen.
fn head(l: &Live, id: &str, name: &str, note: String, tags: Vec<String>) -> Hero {
    Hero { picture: icon(&l.now, &l.entries, id), name: name.into(), note, tags, large: true, ..Hero::default() }
}

/// What stands beside 更新 and 重新安装: whether it runs all the time, what a plug-in can do, where it comes from.
fn before_install(entry: &Entry, foot: &mut Vec<Item>) {
    if entry.background {
        foot.push(kit::text(text::BACKGROUND.s()));
    }
    foot.extend([kit::note(text::TRUST.s()), kit::note(text::SOURCE.s())]);
}

fn installed_items(l: &Live, p: &InstalledNow, own: Vec<Item>, items: &mut Vec<Item>, foot: &mut Vec<Item>) {
    let now = &l.now;
    let free = is_free(now, &p.id);
    let version = p.update.as_ref().map_or_else(|| p.version.to_string(), |e| text::from_to(&p.version, &e.version));
    // The store's line is about the version it lists, and not about a plug-in made here under the same id.
    let about = l.entries.iter().find(|e| e.id == p.id && e.version == p.version && !p.hand_made).map_or_else(|| p.description.clone(), summary);
    let head = head(l, &p.id, &p.name, format!("{version} · {}", p.author), if p.background || p.stays() { vec![text::BACKGROUND_TAG.into()] } else { Vec::new() });
    let opens = p.opens().then(|| kit::strong_if(ids::OPEN, text::OPEN.s(), true)).map(|b| Button { strong: p.update.is_none(), ..b });
    items.push(Item::Hero(Hero { line: about, switch: p.enabled.map(|on| (ids::ENABLE, text::ENABLE.to_string(), on, free)), buttons: opens.into_iter().collect(), ..head }));
    if p.hand_made {
        items.push(kit::note(text::HAND_MADE.s()));
        if l.entries.iter().any(|e| e.id == p.id && goes_back(now, e)) {
            items.push(kit::buttons([kit::button_if(ids::BACK_TO_STORE, text::BACK_TO_STORE.s(), can_get(now, &p.id))]));
        }
    }
    if !p.may_run {
        items.push(kit::warn(text::TRUST.s()));
        items.push(kit::buttons([kit::button_if(ids::ALLOW, text::ALLOW.s(), free)]));
    }
    // The plug-in's own settings, then what the program sets of any.
    for group in own {
        items.extend([Item::Gap, group]);
    }
    let row = |id: Id, title: Text, set: Set| Setting { id, title: title.to_string(), set, ..Setting::default() };
    let mut rows = Vec::new();
    if p.can_stay() {
        rows.push(row(ids::STAYS, text::STAYS, Set::Switch(p.stays)));
    }
    if let Some(on) = p.in_row {
        // With 在后台运行 off there is nothing to show.
        rows.push(Setting { off: !p.stays(), ..row(ids::IN_ROW, text::IN_INPUT_ROW, Set::Switch(on)) });
    }
    if p.running {
        rows.push(Setting { title: text::running(p.memory), ..row(ids::END, text::END, Set::Button { label: text::END.to_string(), danger: false, busy: false }) });
    }
    // One that runs only for the settings the page shows is not one that has ended.
    let ended = !p.running && p.stays() && p.may_run && p.enabled == Some(true);
    let mut buttons = Vec::new();
    if l.keywords.is_changed() {
        buttons.push(kit::strong_if(ids::SAVE_KEYWORDS, text::SAVE_KEYWORDS.s(), free));
    }
    if p.custom_keywords {
        buttons.push(kit::button_if(ids::DEFAULT_KEYWORDS, text::DEFAULT_KEYWORDS.s(), free));
    }
    let field = Box::new(l.keywords.hinting(ids::KEYWORDS, "", MAX_KEYWORDS_TEXT));
    rows.push(row(ids::KEYWORDS_ROW, text::KEYWORDS, Set::Field { field, masked: false, clears: false, short: false, buttons }));
    items.push(Item::Gap);
    items.push(Item::Group(Group { rows, note: if ended { text::NOT_RUNNING.to_string() } else { String::new() }, warns: l.keywords_line.clone(), ..Group::default() }));
    remove_items(l, &p.id, &p.name, items);
    if let Some(e) = &p.update {
        before_install(e, foot);
        foot.push(kit::buttons([kit::strong_if(ids::UPDATE, now.getting(&p.id).map_or(text::UPDATE.s(), underway), can_get(now, &p.id))]));
    }
}

/// The keywords' field is this long at the most, in UTF-16 units: more than there may be of them.
const MAX_KEYWORDS_TEXT: u32 = 1_000;

/// A folder that does not load: why, then what can be done: 重新安装 (更新 when it is only outdated) the
/// index's version when the index lists one this build runs, and 移除 always. No version, no 启用, no keywords.
fn broken_items(l: &Live, b: &BrokenNow, items: &mut Vec<Item>, foot: &mut Vec<Item>) {
    let now = &l.now;
    items.push(Item::Hero(head(l, &b.id, broken_name(b), b.id.clone(), vec![broken_mark(b).into()])));
    items.push(kit::warn(&why(b)));
    match (&b.entry, reinstall_entry(now, &b.id)) {
        (_, Some(e)) => {
            items.push(kit::text(&if b.outdated { text::update_line(&e.version) } else { text::reinstall_line(&e.version) }));
            before_install(e, foot);
            foot.push(kit::buttons([kit::strong_if(ids::REINSTALL, now.getting(&b.id).map_or(if b.outdated { text::UPDATE.s() } else { text::REINSTALL.s() }, underway), can_get(now, &b.id) && l.confirm_remove.is_none())]));
        }
        (Some(e), None) => items.push(kit::warn(cannot(&catalog::standing(e, None, true)))),
        (None, None) if matches!(now.index, IndexNow::Ready { .. }) => items.push(kit::note(text::NOT_IN_STORE.s())),
        (None, None) => items.push(kit::note(text::REINSTALL_NEEDS_LIST.s())),
    }
    remove_items(l, &b.id, broken_name(b), items);
}

/// The switch of the built-in screenshot helper, for 截图与贴图, and the way out of the rest it is put to after it crashed again and again.
pub(super) fn shot_rows() -> Vec<Setting> {
    let Some(now) = current() else { return Vec::new() };
    let mut rows = vec![kit::row(ids::SHOT, SHOT_SWITCH.s(), Set::Switch(now.shot.actions_and_hotkeys()))];
    if now.shot == ft_shot_core::watch::Status::Paused {
        let why = tr!("扩展连续出错，截图等动作暂时不能使用。", "The extension kept crashing, so its actions don’t work for now.");
        rows.push(kit::row(ids::RESUME_SHOT, tr!("已暂停", "Paused"), kit::act(tr!("重新启用", "Turn On Again"))).warns(why));
    }
    rows
}

/// True when what was done was for that switch.
pub(super) fn shot_event(event: &Event) -> bool {
    let Event::Click(id @ (ids::SHOT | ids::RESUME_SHOT)) = event else { return false };
    if let Some(now) = current() {
        if *id == ids::SHOT {
            act(PluginsAct::Shot(!now.shot.actions_and_hotkeys()));
        } else if now.shot == ft_shot_core::watch::Status::Paused {
            act(PluginsAct::Shot(true));
        }
    }
    true
}

/// Test builds only: the pages' own state, `plugins_page\t<page>\t<search>\t<plug-in of the page>\t<installed one chosen>`.
#[cfg(feature = "desktop-tests")]
pub fn test_lines() -> String {
    with_live(|l| format!("plugins_page\t{:?}\t{}\t{}\t{}\n", l.page, l.query, l.of.as_ref().map_or("-".into(), |of| of.plugin().map_or_else(|| format!("{of:?}"), String::from)), l.chosen.as_deref().unwrap_or("-"))).unwrap_or_default()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::sync::Mutex;

    mod news_tests;

    /// The app as a test has it: what it shows, and what was asked of it.
    static ASKED: Mutex<Vec<PluginsAct>> = Mutex::new(Vec::new());
    /// The pages of the store it was told of.
    static LOOKED: Mutex<Vec<Option<String>>> = Mutex::new(Vec::new());
    static FOUND: Mutex<Vec<Vec<String>>> = Mutex::new(Vec::new());
    /// The pictures of what is new it was asked for.
    static NEW: Mutex<Vec<Vec<(Image, Cut)>>> = Mutex::new(Vec::new());
    static NOW: Mutex<Option<PluginsNow>> = Mutex::new(None);
    /// How many times the pages told the app they were left.
    static LEFT: Mutex<usize> = Mutex::new(0);
    /// One test at a time on the shared fake.
    static ONE: Mutex<()> = Mutex::new(());

    pub(crate) fn entry(id: &str, version: &str) -> Entry {
        entry_with(id, version, false)
    }

    fn entry_with(id: &str, version: &str, background: bool) -> Entry {
        listed(id, version, background, serde_json::Value::Null)
    }

    /// One that is an app of Gmail with `tools`.
    pub(crate) fn app_entry(id: &str, version: &str, tools: &[&str]) -> Entry {
        let app = App { service: "gmail".into(), tools: tools.iter().map(|t| t.to_string()).collect() };
        Entry { app: Some(app), ..entry(id, version) }
    }

    /// `echo` 0.2.0 with a page of its own: an icon and two screenshots.
    fn paged() -> Entry {
        let image = |name: &str, digit: &str| serde_json::json!({ "url": format!("{}/download/store-index/{name}.png", ft_plugin_store::RELEASES), "size": 9, "sha256": digit.repeat(64) });
        let shot = |title: &str, digit: &str| {
            let mut s = image(title, digit);
            s["title"] = title.into();
            s
        };
        let page = serde_json::json!({
            "summary": "说一遍", "features": ["听", "说"], "changes": ["更快"], "released": "2026-12-04", "needs": "没有", "network": "不联网",
            "icon": image("icon", "a"), "shots": [shot("one", "b"), shot("two", "c")],
        });
        listed("echo", "0.2.0", false, page)
    }

    fn listed(id: &str, version: &str, background: bool, page: serde_json::Value) -> Entry {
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
            app: None,
            en: None,
            page,
            package: ft_plugin_store::index::PackageFile { url: format!("{}/download/t/{id}.zip", ft_plugin_store::RELEASES), size: 10, sha256: "ab".repeat(32) },
        };
        let text = ft_plugin_store::index::encode(&ft_plugin_store::index::File { v: 1, generated: 0, plugins: vec![f], ..Default::default() });
        ft_plugin_store::index::decode(&text, ft_plugin_store::RELEASES).unwrap().plugins.remove(0)
    }

    pub(crate) fn installed_now(id: &str, version: &str) -> InstalledNow {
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
            may_stay: false,
            stays: true,
            in_row: None,
            settings: false,
            running: false,
            memory: None,
            hand_made: false,
            place: "1".into(),
            may_run: true,
            app: None,
            asks: false,
            update: None,
        }
    }

    fn broken_now(id: &str, entry: Option<Entry>) -> BrokenNow {
        BrokenNow { id: id.into(), why: "plugin.json: no".into(), outdated: false, asks: false, entry }
    }

    pub(crate) fn now() -> PluginsNow {
        PluginsNow { shot: ft_shot_core::watch::Status::Enabled, store_allowed: true, offline: None, index: IndexNow::NotFetched, installed: vec![], broken: vec![], together: 0, wanted: vec![], busy: None, getting: vec![], leaving: None, alerts: vec![], outcomes: vec![], handed: None, own: None, icons: HashMap::new(), pictures: HashMap::new(), program: "0.21.0" }
    }

    fn came(id: &str, ok: bool, text: &str) -> LastStep {
        LastStep { plugin: Some(id.into()), ok, text: text.into() }
    }

    fn on_its_way(id: &str, waits: bool) -> GettingNow {
        let name = format!("{id} tool");
        GettingNow { id: id.into(), line: if waits { text::waiting(&name) } else { text::downloading(&name) }, waits, part: None }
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
        let mut n = current().unwrap();
        match a {
            PluginsAct::Look(of) => {
                LOOKED.lock().unwrap().push(of);
                return n;
            }
            PluginsAct::Found(ids) => {
                FOUND.lock().unwrap().push(ids);
                return n;
            }
            PluginsAct::New(new) => {
                NEW.lock().unwrap().push(new);
                return n;
            }
            _ => {}
        }
        ASKED.lock().unwrap().push(a.clone());
        match a {
            PluginsAct::Shot(on) => {
                use ft_shot_core::watch::Status;
                n.shot = if on { Status::Enabled } else { Status::Disabled };
            }
            PluginsAct::Refresh | PluginsAct::Renew => n.index = IndexNow::Ready { entries: vec![entry("echo", "0.2.0"), entry("unit", "1.0.0")].into(), front: Default::default(), age_secs: 0, refresh_failed: None },
            PluginsAct::Install { id, version } => {
                n.installed.retain(|p| p.id != id);
                n.broken.retain(|b| b.id != id);
                n.installed.push(installed_now(&id, &version.to_string()));
                n.outcomes = vec![came(&id, true, &format!("installed {id}"))];
            }
            PluginsAct::UpdateAll => n.together = 0,
            PluginsAct::Hand(paths) => n.handed = Some(if paths == ["good"] { HandedNow::Offer(Box::new(offer("echo", "0.3.0"))) } else { HandedNow::Refused { title: "no".into(), why: "none".into() } }),
            PluginsAct::TakeHanded(_) => {
                let Some(HandedNow::Offer(o)) = n.handed.take() else { return n };
                n.installed.retain(|p| p.id != o.id);
                n.installed.push(InstalledNow { hand_made: true, ..installed_now(&o.id, &o.version.to_string()) });
            }
            PluginsAct::DropHanded => n.handed = None,
            PluginsAct::Want(id) => n.wanted.push(id),
            PluginsAct::Look(_) | PluginsAct::Found(_) | PluginsAct::New(_) | PluginsAct::Open(..) | PluginsAct::Source(_) => {}
            PluginsAct::AskToLeave(id) => n.leaving = Some(LeavingNow { id, step: Leaving::Asked }),
            PluginsAct::WaitNoLonger(id) => n.leaving = Some(LeavingNow { id, step: Leaving::Unheard("it is silent".into()) }),
            PluginsAct::Remove(id) => {
                n.installed.retain(|p| p.id != id);
                n.broken.retain(|b| b.id != id);
                n.outcomes = vec![came(&id, true, &format!("removed {id}"))];
            }
            PluginsAct::Leave(..) => n.leaving = None,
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
            PluginsAct::InRow(id, on) => {
                if let Some(p) = n.installed.iter_mut().find(|p| p.id == id) {
                    p.in_row = Some(on);
                }
            }
            PluginsAct::Own { id, .. } => n.own = id.map(|id| (id, OwnNow::Coming)),
            PluginsAct::Set { .. } => {}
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
        LOOKED.lock().unwrap().clear();
        FOUND.lock().unwrap().clear();
        NEW.lock().unwrap().clear();
        *LEFT.lock().unwrap() = 0;
        std::thread::spawn(move || {
            install(PluginsHooks { current, act: fake_act, leave: || *LEFT.lock().unwrap() += 1 });
            f();
            forget();
        })
        .join()
        .unwrap();
    }

    fn ready(entries: Vec<Entry>) -> IndexNow {
        IndexNow::Ready { entries: entries.into(), front: Default::default(), age_secs: 1, refresh_failed: None }
    }

    /// Page `id` entered from the column. The installed ones are left with the list that was given: that both lists are
    /// fetched again is `both_lists_are_fetched_again_each_time_they_are_opened`'s.
    fn enter(id: PageId) {
        let given = current();
        assert!(create(id, false));
        if id == PageId::PluginsInstalled && ASKED.lock().unwrap().pop_if(|a| *a == PluginsAct::Renew).is_some() {
            set(given.unwrap());
            refresh();
        }
    }

    /// The page of plug-in `id`, entered from the one that shows.
    fn enter_of(id: &str) {
        turn_to(&id.into());
        assert!(create(PageId::PluginPage, false));
    }

    fn did(e: Event) {
        assert!(event(&e), "{e:?}");
    }

    fn click(id: Id) {
        did(Event::Click(id));
    }

    fn drawn() -> Drawn {
        super::drawn(false, None)
    }

    /// A group's rows as the items they would be by themselves: a row that is pressed is a button.
    fn rows_alone(group: Group) -> Vec<Item> {
        let mut out = vec![kit::note(&group.title)];
        for r in group.rows {
            let pressed = |label: &str, busy: bool| kit::buttons([kit::button_if(r.id, label, !r.off && !busy)]);
            match r.set {
                Set::Switch(on) => out.push(kit::switch_if(r.id, &r.title, on, !r.off)),
                Set::Button { label, busy, .. } if label.is_empty() => out.push(pressed(&r.title, busy)),
                Set::Button { label, busy, .. } => out.extend([kit::text(&r.title), pressed(&label, busy)]),
                Set::Link(..) => out.push(pressed(&r.title, false)),
                Set::Field { field, buttons, .. } => out.extend([kit::text(&r.title), *field, kit::buttons(buttons)]),
                _ => out.push(kit::text(&r.title)),
            }
        }
        out.extend([kit::warn(&group.warns), kit::note(&group.note)]);
        out
    }

    /// Everything the pages show, one after another: the title's buttons, what stands on the page, under it and over it.
    fn all() -> Vec<Item> {
        let d = drawn();
        let mut out = vec![kit::buttons(d.lead.into_iter().chain(d.tabs.and_then(|t| t.button)))];
        for item in d.items.into_iter().chain(d.foot) {
            match item {
                Item::Shelf { rows, empty, .. } if rows.is_empty() => out.extend(empty),
                Item::Goods { shelves, empty, .. } => {
                    for s in &shelves {
                        out.extend([kit::note(&s.title), kit::buttons(s.more.clone())]);
                    }
                    if shelves.iter().all(|s| s.rows.is_empty()) {
                        out.extend(empty);
                    }
                }
                Item::Banner(b) => out.extend([Item::Heading(b.name), kit::note(&b.line), kit::buttons(b.button)]),
                Item::Hero(h) => {
                    out.extend(h.switch.map(|(id, says, on, enabled)| kit::switch_if(id, &says, on, enabled)));
                    out.extend([Item::Heading(h.name), kit::text(&h.line), kit::note(&h.note), kit::buttons(h.buttons)]);
                }
                Item::Group(group) => out.extend(rows_alone(group)),
                item => out.push(item),
            }
        }
        if let Some(Sheet::Ask { title, note, texts, buttons, .. }) = d.sheet {
            out.extend([Item::Heading(title), kit::note(&note)]);
            out.extend(texts);
            out.push(kit::buttons(buttons));
        }
        out
    }

    /// The rows of list `list` under their titles.
    fn shelves_of(list: Id) -> Vec<(String, Vec<Ware>)> {
        drawn().items.into_iter().find_map(|i| if let Item::Goods { id, shelves, .. } = i { (id == list).then_some(shelves) } else { None }).unwrap_or_default().into_iter().map(|s| (s.title, s.rows)).collect()
    }

    fn wares() -> Vec<Ware> {
        shelves_of(ids::STORE_LIST).into_iter().flat_map(|(_, rows)| rows).collect()
    }

    /// The tabs over the store, and the one chosen.
    fn tabs_now() -> (Vec<String>, Option<usize>) {
        drawn().tabs.map(|t| (t.options, t.selected)).unwrap_or_default()
    }

    fn names() -> Vec<String> {
        wares().into_iter().map(|w| w.key).collect()
    }

    fn act_of(label: &str, enabled: bool) -> Option<Act> {
        Some(Act { label: label.into(), strong: false, enabled, sign: None })
    }

    fn other(label: &str) -> Option<Act> {
        Some(Act { label: label.into(), strong: false, enabled: true, sign: None })
    }

    /// The rows under 我的扩展, each a name and a note, and the one chosen.
    fn column() -> (Vec<(String, String)>, Option<usize>) {
        let f = fold(None, "", false).expect("the list");
        (f.rows.into_iter().map(|r| (r.name, r.note)).collect(), f.selected)
    }

    fn rows_of(rows: &[(&str, &str)]) -> Vec<(String, String)> {
        rows.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()
    }

    /// The person chooses this row there.
    fn choose_row(row: usize) {
        choose_installed(&on_row("", row).expect("a row"));
    }

    fn button(id: Id) -> Option<Button> {
        all().iter().find_map(|i| match i {
            Item::Buttons(b) => b.iter().find(|b| b.id == id).cloned(),
            _ => None,
        })
    }

    fn enabled(id: Id) -> bool {
        button(id).is_some_and(|b| b.enabled)
    }

    fn switch(id: Id) -> Option<bool> {
        all().iter().find_map(|i| if let Item::Switch { id: s, on, .. } = i { (*s == id).then_some(*on) } else { None })
    }

    fn field_value(id: Id) -> Option<String> {
        all().iter().find_map(|i| match i {
            Item::Field { id: f, value, .. } if *f == id => Some(value.clone()),
            _ => None,
        })
    }

    fn says(text: &str) -> usize {
        all().iter().filter(|i| matches!(i, Item::Text { text: t, .. } | Item::Heading(t) if t == text)).count()
    }

    /// What asks before an install, by its heading.
    fn asking() -> Option<String> {
        drawn().sheet.and_then(|s| if let Sheet::Ask { title, .. } = s { Some(title) } else { None })
    }

    fn offer(id: &str, version: &str) -> OfferNow {
        OfferNow { number: 1, path: r"D:\mine".into(), id: id.into(), name: format!("{id} tool"), version: Version::parse(version).unwrap(), author: "me".into(), size: 2 << 20, background: false, app: None, picture: None, left: vec!["src".into()] }
    }

    /// The texts of what is asked, and its buttons.
    fn asked_of() -> (Vec<String>, Vec<Id>) {
        let Some(Sheet::Ask { texts, buttons, .. }) = drawn().sheet else { return Default::default() };
        (texts.into_iter().filter_map(|i| if let Item::Text { text, .. } = i { Some(text) } else { None }).collect(), buttons.into_iter().map(|b| b.id).collect())
    }

    #[test]
    fn files_let_go_over_any_of_the_pages_are_asked_about_and_then_managed() {
        let mut n = now();
        n.installed = vec![installed_now("echo", "0.1.0")];
        n.index = ready(vec![entry("echo", "0.2.0"), entry("unit", "1.0.0")]);
        with_fake(n.clone(), move || {
            for page in [PageId::PluginStore, PageId::PluginPage, PageId::PluginsInstalled] {
                forget();
                set(n.clone());
                enter(if page == PageId::PluginPage { PageId::PluginStore } else { page });
                if page == PageId::PluginPage {
                    enter_of("unit");
                }
                asked();
                did(Event::Dropped(vec!["good".into()]));
                assert_eq!(asked(), [PluginsAct::Hand(vec!["good".into()])]);
                assert_eq!(asking(), Some(text::ask(text::REPLACE.s(), "echo tool")));
                let (texts, buttons) = asked_of();
                let replaces = text::replaces(&Version::parse("0.1.0").unwrap(), true);
                assert!([text::OWN_FILE.s(), &replaces, text::TRUST.s(), &text::left_out(&["src".into()])].iter().all(|t| texts.iter().any(|s| s == t)), "{texts:?}");
                assert_eq!(buttons, [ids::CLOSE, ids::TAKE]);
                click(ids::CLOSE);
                assert_eq!((asked(), asking(), onward()), (vec![PluginsAct::DropHanded], None, None));
                did(Event::Dropped(vec!["good".into()]));
                did(Event::Escape(SHEET));
                assert_eq!(asking(), None);
                did(Event::Dropped(vec!["good".into()]));
                asked();
                click(ids::TAKE);
                assert_eq!(asked(), [PluginsAct::TakeHanded(1)]);
                assert_eq!((onward(), onward()), (Some(Way::Manage("echo".into())), None));
                // What cannot be installed is said in the same place, with nothing to press but the way out.
                did(Event::Dropped(vec!["bad".into()]));
                assert_eq!((asking().as_deref(), asked_of()), (Some("no"), (vec!["none".to_string()], vec![ids::CLOSE])));
                click(ids::CLOSE);
                assert_eq!(asking(), None);
            }
        });
    }

    #[test]
    fn a_version_of_ones_own_leads_back_to_the_stores() {
        let mut n = now();
        n.installed = vec![InstalledNow { hand_made: true, ..installed_now("echo", "0.3.0") }, installed_now("unit", "1.0.0")];
        n.index = ready(vec![entry("echo", "0.2.0"), entry("unit", "1.0.0")]);
        with_fake(n, || {
            enter(PageId::PluginsInstalled);
            choose_installed("unit");
            assert!(button(ids::BACK_TO_STORE).is_none());
            choose_installed("echo");
            click(ids::BACK_TO_STORE);
            assert_eq!(asking(), Some(text::ask_back("echo tool")));
            asked();
            click(ids::INSTALL);
            assert_eq!(asked(), [install_of("echo", "0.2.0")]);
            assert!(button(ids::BACK_TO_STORE).is_none());
        });
    }

    #[test]
    fn the_way_without_the_pointer_says_what_can_be_chosen() {
        with_fake(now(), || {
            enter(PageId::PluginsInstalled);
            assert!(enabled(ids::FROM_FILE), "with none installed too");
            click(ids::FROM_FILE);
            assert_eq!(asked_of(), (vec![text::FROM_FILE_NOTE.to_string()], vec![ids::CLOSE, ids::PICK_FOLDER, ids::PICK_ZIP]));
            did(Event::Escape(SHEET));
            assert_eq!(asking(), None);
        });
    }

    fn install_of(id: &str, version: &str) -> PluginsAct {
        PluginsAct::Install { id: id.into(), version: Version::parse(version).unwrap() }
    }

    /// The store lists one row a plug-in, all alike; a search narrows them, and nothing is fetched before the button of what
    /// asks first.
    #[test]
    fn opening_the_store_fetches_and_lists_search_and_install() {
        with_fake(now(), || {
            enter(PageId::PluginStore);
            assert_eq!(asked(), [PluginsAct::Renew], "the page opened: the index is fetched");
            assert_eq!(*LOOKED.lock().unwrap(), [None], "and the icons are asked for");
            let rows = wares();
            assert_eq!(rows.iter().map(|r| (r.name.as_str(), r.line.as_str(), r.end.clone())).collect::<Vec<_>>(), [("echo tool", "A test plug-in.", act_of(text::INSTALL.s(), true)), ("unit tool", "A test plug-in.", act_of(text::INSTALL.s(), true))]);
            assert_eq!(says(&text::listed(2, 0)), 1);
            // Opened again with the index just fetched: no second fetch.
            forget();
            enter(PageId::PluginStore);
            assert_eq!(asked(), []);
            did(Event::Search("UNIT".into()));
            assert_eq!((names(), says(&text::found(1)), says(&text::listed(2, 0))), (vec!["unit".to_string()], 1, 1));
            did(Event::Search("zzz".into()));
            assert!(names().is_empty() && says(&text::not_found("zzz")) == 1);
            click(ids::SHOW_ALL);
            assert_eq!((names().len(), query().as_str(), tabs_now().1), (2, "", Some(1)));
            // 安装 asks first: what it is, what a plug-in can do, and the button that does it.
            did(Event::Press(ids::STORE_LIST, 0));
            assert_eq!((asked(), asking()), (vec![], Some("安装「echo tool」？".into())));
            let Some(Sheet::Ask { note, texts, .. }) = drawn().sheet else { panic!("nothing asks") };
            assert_eq!((note.as_str(), texts), ("0.2.0 · 1 KB · FinalTools", vec![kit::text(text::TRUST.s()), kit::note(text::SOURCE.s())]));
            for no in [Event::Click(ids::CLOSE), Event::Escape(SHEET)] {
                did(no);
                assert_eq!((asked(), asking()), (vec![], None));
                did(Event::Press(ids::STORE_LIST, 0));
            }
            click(ids::INSTALL);
            assert_eq!((asked(), asking()), (vec![install_of("echo", "0.2.0")], None));
            // Its row says what came of it and how to open it, until another is asked for.
            let row = wares().remove(0);
            assert_eq!((row.line.as_str(), row.end), ("installed echo在输入窗输入「echo」就能用。", other(text::OPEN.s())));
            click(ids::INSTALL);
            assert_eq!(asked(), [], "there is nothing to install");
            did(Event::Press(ids::STORE_LIST, 1));
            click(ids::CLOSE);
            assert_eq!(wares()[0].line, "A test plug-in.");
            click(ids::REFRESH);
            assert_eq!(asked(), [PluginsAct::Refresh]);
        });
    }

    /// Where each press leads: a row to the plug-in's page, its button to the plug-in itself or, when it does not come
    /// up, to where it is managed; Enter in the box to the first found.
    #[test]
    fn a_row_leads_to_the_page_and_an_installed_one_opens() {
        let mut n = now();
        n.installed = vec![installed_now("echo", "0.2.0"), InstalledNow { enabled: Some(false), ..installed_now("off", "1.0.0") }];
        n.broken = vec![broken_now("lost", None)];
        n.index = ready(vec![entry("echo", "0.2.0"), entry("off", "1.0.0"), entry("new", "1.0.0")]);
        with_fake(n, || {
            enter(PageId::PluginStore);
            let press = |r| leads(&Event::Press(ids::STORE_LIST, r));
            assert_eq!((press(0), press(1), press(2), press(9)), (Some(Way::Open("echo".into())), Some(Way::Manage("off".into())), None, None));
            assert_eq!(leads(&Event::Select(ids::STORE_LIST, 2)), Some(Way::Page("new".into())));
            assert_eq!(leads(&Event::Enter(SEARCH)), None, "nothing looked for");
            did(Event::Search("off".into()));
            assert_eq!(leads(&Event::Enter(SEARCH)), Some(Way::Page("off".into())));
            enter_of("echo");
            assert_eq!((leads(&Event::Click(ids::OPEN)), leads(&Event::Click(ids::MANAGE))), (Some(Way::Open("echo".into())), Some(Way::Manage("echo".into()))));
            enter_of("off");
            assert_eq!((leads(&Event::Click(ids::OPEN)), button(ids::OPEN)), (None, None));
            enter_of("new");
            assert_eq!((leads(&Event::Click(ids::MANAGE)), button(ids::MANAGE)), (None, None));
            // Back on the store it is as it was left; from the column it begins anew.
            assert!(create(PageId::PluginStore, true));
            assert_eq!((query().as_str(), names()), ("off", vec!["off".to_string()]));
            enter(PageId::PluginStore);
            assert_eq!((query().as_str(), names().len()), ("", 3));
            // 我的扩展.
            enter(PageId::PluginsInstalled);
            assert_eq!(leads(&Event::Click(ids::VIEW)), Some(Way::Page("echo".into())));
            assert_eq!(leads(&Event::Click(ids::OPEN)), Some(Way::Open("echo".into())));
            assert_eq!(leads(&Event::Click(ids::TO_STORE)), Some(Way::Store(String::new())));
            choose_installed("lost");
            assert_eq!((leads(&Event::Click(ids::VIEW)), button(ids::VIEW)), (None, None), "the store does not list it");
        });
    }

    /// The page of a plug-in: its pictures as they come, what the listed version changed, and the facts there are.
    #[test]
    fn the_page_of_a_plug_in_shows_what_its_entry_says() {
        let n = PluginsNow { index: ready(vec![paged(), entry("unit", "1.0.0")]), ..now() };
        with_fake(n.clone(), move || {
            enter(PageId::PluginStore);
            assert_eq!(wares()[0].line, "说一遍", "the page's own line");
            enter_of("echo");
            assert_eq!(*LOOKED.lock().unwrap(), [None, Some("echo".into())]);
            let hero = || drawn().items.into_iter().find_map(|i| if let Item::Hero(h) = i { Some(h) } else { None }).unwrap();
            let shots = || drawn().items.into_iter().find_map(|i| if let Item::Shots { shots, .. } = i { Some(shots) } else { None });
            let about = || drawn().items.into_iter().find_map(|i| if let Item::About { title, blocks } = i { title.is_empty().then_some(blocks) } else { None }).unwrap();
            let privacy = || drawn().items.into_iter().find_map(|i| if let Item::About { title, blocks } = i { (title == text::PRIVACY).then_some(blocks) } else { None }).unwrap_or_default();
            let facts = || drawn().items.into_iter().find_map(|i| if let Item::Facts { facts, .. } = i { Some(facts) } else { None }).unwrap();
            let cells = || drawn().items.into_iter().find_map(|i| if let Item::Cells(cells) = i { Some(cells) } else { None }).unwrap().into_iter().map(|c| (c.text, c.note)).collect::<Vec<_>>();
            let cell = |text: &str, note: &str| (text.to_string(), note.to_string());
            assert_eq!((hero().line.as_str(), hero().note.as_str(), hero().picture, hero().large), ("说一遍", text::try_it("echo").as_str(), None, true));
            assert_eq!(cells(), [cell("echo", text::TYPE_IT.s()), cell(text::ENDS.s(), ""), cell("1 KB", &text::version_of("0.2.0"))], "whether it goes online is not said by this entry");
            assert_eq!(shots().unwrap().iter().map(|s| (s.title.as_str(), s.picture.is_some())).collect::<Vec<_>>(), [("one", false), ("two", false)]);
            let picture = Picture::from_premultiplied_bgra(1, 1, &[0, 0, 0, 255]).unwrap();
            set(PluginsNow { pictures: ["a", "c"].map(|d| (d.repeat(64), picture.clone())).into(), ..n.clone() });
            refresh();
            assert_eq!((hero().picture, shots().unwrap()[1].picture.clone()), (Some(picture.clone()), Some(picture.clone())));
            assert_eq!(about().iter().map(|b| (b.title.as_str(), b.note.as_str(), b.lines.len())).collect::<Vec<_>>(), [(text::DOES.s(), "", 2), (text::NEWS.s(), "0.2.0 · 2026 年 12 月 4 日", 1)]);
            assert_eq!(privacy().iter().map(|b| (b.title.clone(), b.lines.clone())).collect::<Vec<_>>(), [(text::NETWORK.to_string(), vec!["不联网".to_string()])]);
            assert_eq!(facts().iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["开发者", "需要", "源代码"], "no fact without a word");
            click(ids::SOURCE);
            assert_eq!(asked(), [PluginsAct::Source("echo".into())]);
            // One made large, and the next.
            let at = || if let Some(Sheet::Look { at, of, .. }) = drawn().sheet { Some((at, of)) } else { None };
            did(Event::Choose(ids::SHOTS, 0));
            did(Event::Choose(SHEET, 1));
            assert_eq!(at(), Some((1, 2)));
            did(Event::Choose(SHEET, 2));
            assert_eq!(at(), None, "there is no third");
            did(Event::Choose(ids::SHOTS, 0));
            did(Event::Escape(SHEET));
            assert_eq!(at(), None);
            // An installed one an update waits for: what this update changes, from which version to which, and the
            // person's own keywords.
            set(PluginsNow { installed: vec![InstalledNow { keywords: vec!["回声".into(), "again".into()], update: Some(paged()), ..installed_now("echo", "0.1.0") }], ..n.clone() });
            refresh();
            let more = facts().into_iter().find(|f| f.name == text::ALSO.s()).unwrap().keys;
            assert_eq!((about()[1].title.as_str(), more), (text::THIS_UPDATE.s(), vec!["again".to_string()]));
            assert_eq!((hero().note, &cells()[0], &cells()[2]), (text::try_it("回声"), &cell("回声", text::TYPE_IT.s()), &cell("1 KB", &text::version_of("0.1.0 → 0.2.0"))));
            assert_eq!(hero().buttons.iter().map(|b| (b.id, b.label.as_str())).collect::<Vec<_>>(), [(ids::GET, text::UPDATE.s()), (ids::MANAGE, text::MANAGE.s())]);
            click(ids::GET);
            assert_eq!((asked(), asking()), (vec![], Some("更新「echo tool」？".into())));
            click(ids::INSTALL);
            assert_eq!(asked(), [install_of("echo", "0.2.0")]);
            // One whose entry has no page shows its manifest's words, and no screenshots.
            enter_of("unit");
            assert_eq!((shots(), about()[0].lines.as_slice()), (None, ["A test plug-in.".to_string()].as_slice()));
        });
    }

    #[test]
    fn the_pages_share_the_ready_list_until_it_is_replaced_or_cleared() {
        let entries = Arc::new(vec![paged()]);
        let index = IndexNow::Ready { entries: entries.clone(), front: Default::default(), age_secs: 1, refresh_failed: None };
        with_fake(PluginsNow { index, ..now() }, move || {
            enter(PageId::PluginStore);
            let held = || with_live(|l| l.entries.clone()).unwrap();
            assert!(Arc::ptr_eq(&entries, &held()));
            set(PluginsNow { index: IndexNow::Fetching, ..now() });
            refresh();
            assert!(Arc::ptr_eq(&entries, &held()));

            let picture = Picture::from_premultiplied_bgra(1, 1, &[255; 4]).unwrap();
            let index = IndexNow::Ready { entries: entries.clone(), front: Default::default(), age_secs: 12, refresh_failed: Some(text::UNREACHABLE.into()) };
            set(PluginsNow { index, pictures: [("a".repeat(64), picture.clone())].into(), ..now() });
            refresh();
            assert!(Arc::ptr_eq(&entries, &held()));
            assert_eq!(wares()[0].picture, Some(picture));

            set(PluginsNow { index: ready(vec![entry("echo", "0.2.0")]), ..now() });
            refresh();
            assert!(held()[0].page.is_none() && entries[0].page.is_some());
            assert_eq!(wares()[0].picture, None);
            for index in [IndexNow::NotFetched, IndexNow::Failed(text::UNREACHABLE.into())] {
                set(PluginsNow { index, ..now() });
                refresh();
                assert!(held().is_empty());
                set(PluginsNow { index: ready(vec![paged()]), ..now() });
                refresh();
                assert!(!held().is_empty());
            }
        });
    }

    /// While the list is fetched again the pages keep the one they had; a plug-in no longer listed has no page.
    #[test]
    fn the_pages_keep_their_list_while_another_is_fetched() {
        let n = PluginsNow { index: ready(vec![entry("echo", "0.2.0")]), ..now() };
        with_fake(n.clone(), move || {
            enter(PageId::PluginStore);
            enter_of("echo");
            set(PluginsNow { index: IndexNow::Fetching, busy: Some(text::LOADING.into()), ..n.clone() });
            refresh();
            assert!(says("echo tool") == 1 && !enabled(ids::GET));
            assert!(create(PageId::PluginStore, true));
            assert!(names() == ["echo"] && says(text::LOADING.s()) == 1 && !enabled(ids::REFRESH));
            enter_of("echo");
            set(PluginsNow { index: ready(vec![entry("unit", "1.0.0")]), ..n.clone() });
            refresh();
            assert!(says(text::NOT_LISTED.s()) == 1 && button(ids::GET).is_none());
            click(ids::GET);
            assert_eq!((asked(), asking()), (vec![], None));
            set(PluginsNow { index: IndexNow::Failed(text::UNREACHABLE.into()), ..n });
            refresh();
            assert_eq!(says(text::UNREACHABLE.s()), 1);
            click(ids::RETRY);
            assert_eq!(asked(), [PluginsAct::Refresh]);
        });
    }

    /// What a step does and what it came to stand on the row of the plug-in it is for; over the rows when that row is not
    /// among them, or the step was for none. What is wrong whatever the plug-in stands at the top.
    #[test]
    fn a_step_is_told_on_its_own_row_once() {
        let n = PluginsNow { index: ready(vec![entry("echo", "0.2.0"), entry("unit", "1.0.0")]), ..now() };
        with_fake(n.clone(), move || {
            enter(PageId::PluginStore);
            did(Event::Press(ids::STORE_LIST, 0));
            let busy = PluginsNow { getting: vec![on_its_way("echo", false)], alerts: vec![text::STATE_UNKNOWN.into()], ..n.clone() };
            set(busy);
            refresh();
            assert_eq!(asking(), None, "no confirm for one on its way");
            let rows = wares();
            assert_eq!((&rows[0].end, &rows[1].end), (&Some(Act { label: text::FETCHING.into(), sign: Some(Sign::Busy), ..Act::default() }), &act_of(text::INSTALL.s(), true)), "the other can be had meanwhile");
            assert_eq!((rows[0].line.as_str(), says(&text::downloading("echo tool"))), (text::downloading("echo tool").as_str(), 0));
            assert_eq!(drawn().items[0], kit::warn(text::STATE_UNKNOWN.s()));
            did(Event::Press(ids::STORE_LIST, 0));
            assert_eq!((asked(), asking()), (vec![], None));
            did(Event::Search("unit".into()));
            assert_eq!(says(&text::downloading("echo tool")), 1, "its row not shown: over the rows");
            set(PluginsNow { outcomes: vec![came("echo", false, text::DOWNLOAD_FAILED.s())], ..n.clone() });
            refresh();
            assert_eq!(says(text::DOWNLOAD_FAILED.s()), 1);
            did(Event::Search(String::new()));
            let row = wares().remove(0);
            assert_eq!((says(text::DOWNLOAD_FAILED.s()), row.line.as_str(), row.tone, row.end), (0, text::DOWNLOAD_FAILED.s(), Tone::Warning, act_of(text::INSTALL.s(), true)), "to be tried again");
            enter_of("echo");
            assert_eq!(says(text::DOWNLOAD_FAILED.s()), 1, "and on its page");
            // Opened again it is still said if it failed, and no more if it was done.
            for (ok, line) in [(false, "came"), (true, "A test plug-in.")] {
                set(PluginsNow { outcomes: vec![came("echo", ok, "came")], ..n.clone() });
                forget();
                enter(PageId::PluginStore);
                assert_eq!(wares()[0].line, line);
            }
            set(PluginsNow { outcomes: vec![LastStep { plugin: None, ok: false, text: text::NOT_SAVED.into() }], ..n });
            refresh();
            assert_eq!(says(text::NOT_SAVED.s()), 1);
        });
    }

    /// One after another is asked for while the first are still on their way: each row tells of its own, the plug-ins that
    /// are here can be changed, and what came of one stays while the others come.
    #[test]
    fn several_are_asked_for_while_others_are_on_their_way() {
        let entries = ["echo", "unit", "wait", "free"].map(|id| entry(id, "1.0.0"));
        let getting = vec![on_its_way("echo", false), on_its_way("wait", true)];
        let n = PluginsNow { index: ready(entries.to_vec()), installed: vec![installed_now("free", "1.0.0")], getting, outcomes: vec![came("unit", false, "failed")], ..now() };
        with_fake(n, || {
            enter(PageId::PluginStore);
            let rows = wares();
            assert_eq!(rows.iter().map(|r| r.line.clone()).collect::<Vec<_>>(), [text::downloading("echo tool"), "failed".into(), text::waiting("wait tool"), "A test plug-in.".into()]);
            assert_eq!(rows[2].end, Some(Act { label: text::WAITING.into(), ..Act::default() }));
            did(Event::Press(ids::STORE_LIST, 2));
            assert_eq!(asking(), None, "it has been asked for");
            did(Event::Press(ids::STORE_LIST, 1));
            click(ids::INSTALL);
            assert_eq!(asked(), [install_of("unit", "1.0.0")]);
            enter_of("wait");
            assert!(button(ids::GET).unwrap().label == text::WAITING && !enabled(ids::GET));
            enter(PageId::PluginsInstalled);
            choose_installed("free");
            assert_eq!((says(&text::downloading("echo tool")), says(&text::waiting("wait tool"))), (1, 0));
            assert!(enabled(ids::REMOVE) && button(ids::SAVE_KEYWORDS).is_none(), "nothing typed: nothing to save");
            did(Event::Typed(ids::KEYWORDS, "other".into()));
            assert!(enabled(ids::SAVE_KEYWORDS));
            click(ids::REMOVE);
            set(PluginsNow { getting: vec![on_its_way("free", false)], ..current().unwrap() });
            refresh();
            assert!(button(ids::CONFIRM_REMOVE).is_none() && !enabled(ids::REMOVE), "not this one, which is on its way");
        });
    }

    #[test]
    fn the_store_page_says_why_it_does_not_connect_and_offers_nothing_then() {
        with_fake(PluginsNow { store_allowed: false, ..now() }, || {
            enter(PageId::PluginStore);
            assert!(asked().is_empty() && LOOKED.lock().unwrap().is_empty(), "the switch is off: no fetch");
            assert!(says(text::STORE_OFF.s()) == 1 && button(ids::RETRY).is_none());
            click(ids::REFRESH);
            assert_eq!(asked(), []);
        });
        // Turned off with a list in hand: the list stays, and offers nothing.
        with_fake(PluginsNow { store_allowed: false, index: ready(vec![entry("echo", "0.2.0")]), ..now() }, || {
            enter(PageId::PluginStore);
            assert!(says(text::STORE_OFF.s()) == 1 && !enabled(ids::REFRESH));
            assert_eq!(wares()[0].end, act_of(text::INSTALL.s(), false));
            did(Event::Press(ids::STORE_LIST, 0));
            assert_eq!((asked(), asking()), (vec![], None));
            enter_of("echo");
            assert!(says(text::STORE_OFF.s()) == 1 && !enabled(ids::GET));
            click(ids::GET);
            assert!(asked().is_empty() && asking().is_none() && LOOKED.lock().unwrap().is_empty());
        });
        with_fake(PluginsNow { offline: Some(text::DEV_BUILD.into()), ..now() }, || {
            enter(PageId::PluginStore);
            assert_eq!((asked(), says(text::DEV_BUILD.s())), (vec![], 1));
        });
        with_fake(PluginsNow { index: IndexNow::Fetching, busy: Some(text::LOADING.into()), ..now() }, || {
            enter(PageId::PluginStore);
            assert_eq!((asked(), says(text::LOADING.s())), (vec![], 1), "a fetch under way: not a second one");
        });
        with_fake(now(), || {
            enter(PageId::PluginStore);
            asked();
            set(PluginsNow { index: IndexNow::Failed(text::UNREACHABLE.into()), ..now() });
            refresh();
            assert_eq!((asked(), says(text::UNREACHABLE.s())), (vec![], 1), "a failed fetch is not retried on its own");
            assert_eq!(button(ids::RETRY).unwrap().label, text::RETRY);
            click(ids::RETRY);
            assert_eq!(asked(), [PluginsAct::Refresh], "but on the button");
        });
    }

    #[test]
    fn a_later_or_an_earlier_host_is_said_on_the_row_and_there_is_nothing_to_install() {
        let of = |id: &str, api| Entry { api, ..entry(id, "1.0.0") };
        let n = PluginsNow { index: ready(vec![of("future", ft_plugin_core::API + 1), of("past", ft_plugin_core::API - 1)]), ..now() };
        with_fake(n, || {
            enter(PageId::PluginStore);
            assert_eq!(wares().into_iter().map(|w| (w.line, w.end)).collect::<Vec<_>>(), [(text::NEEDS_NEWER.to_string(), None), (text::NOT_UPDATED.to_string(), None)]);
            for (row, id, why) in [(0, "future", text::NEEDS_NEWER), (1, "past", text::NOT_UPDATED)] {
                did(Event::Press(ids::STORE_LIST, row));
                enter_of(id);
                assert!(says(why.s()) == 1 && button(ids::GET).is_none());
                click(ids::GET);
                assert!(create(PageId::PluginStore, true));
            }
            assert_eq!((asked(), asking()), (vec![], None));
            // One whose folder is here says what is the matter with it, whatever this build makes of the entry.
            set(PluginsNow { broken: vec![broken_now("future", None)], ..current().unwrap() });
            refresh();
            assert_eq!((wares()[0].line.as_str(), wares()[0].end.clone()), (text::NEEDS_NEWER.s(), None));
        });
    }

    #[test]
    fn paused_builtin_stays_checked_and_can_resume_or_disable() {
        use ft_shot_core::watch::Status;
        with_fake(PluginsNow { shot: Status::Paused, ..now() }, || {
            let shown = || shot_rows().into_iter().map(|r| (r.id, r.set)).collect::<Vec<_>>();
            let on = |on| (ids::SHOT, Set::Switch(on));
            assert_eq!(shown(), [on(true), (ids::RESUME_SHOT, kit::act("重新启用"))]);
            assert!(shot_event(&Event::Click(ids::RESUME_SHOT)));
            assert_eq!(shown(), [on(true)]);
            assert!(shot_event(&Event::Click(ids::RESUME_SHOT)) && shot_event(&Event::Click(ids::SHOT)));
            assert_eq!(shown(), [on(false)]);
            assert_eq!(asked(), [PluginsAct::Shot(true), PluginsAct::Shot(false)]);
            assert!(!shot_event(&Event::Click(ids::ENABLE)));
        });
    }

    /// 我的扩展: those an update waits for stand first, one is always chosen, and each thing done to it is asked of the app.
    #[test]
    fn the_installed_page_enables_disables_updates_and_removes_after_a_confirm() {
        let mut n = now();
        n.installed = vec![installed_now("echo", "0.1.0"), InstalledNow { update: Some(entry("unit", "1.1.0")), ..installed_now("unit", "1.0.0") }];
        with_fake(n, || {
            enter(PageId::PluginsInstalled);
            assert_eq!(asked(), [], "the installed page opened: no fetch");
            assert_eq!(column(), (rows_of(&[("unit tool", "1.0.0 → 1.1.0"), ("echo tool", "")]), Some(0)));
            assert_eq!(current().unwrap().updates(), 1);
            choose_row(1);
            assert_eq!((column().1, switch(ids::ENABLE), button(ids::UPDATE)), (Some(1), Some(true), None));
            assert_eq!(button(ids::OPEN).map(|b| b.strong), Some(true));
            click(ids::UPDATE);
            assert_eq!(asked(), [], "no update for this one");
            click(ids::ENABLE);
            assert_eq!(asked(), [PluginsAct::Enable("echo".into(), false)]);
            assert_eq!((switch(ids::ENABLE), button(ids::OPEN)), (Some(false), None));
            assert_eq!(column().0[1..], rows_of(&[("echo tool", text::DISABLED_MARK.s())]));
            // A plug-in whose state is unknown (the list of plug-ins turned off not read): 状态未知, never shown on,
            // and 启用 not offered.
            with_live(|l| l.now.installed[0].enabled = None);
            assert_eq!((column().0[1].1.as_str(), switch(ids::ENABLE)), (text::STATE_UNKNOWN_MARK.s(), None));
            click(ids::ENABLE);
            assert_eq!(asked(), [], "nothing to turn on or off");
            choose_row(0);
            assert!(says(text::SOURCE.s()) == 1 && says(text::TRUST.s()) == 1 && enabled(ids::UPDATE));
            click(ids::UPDATE);
            assert_eq!(asked(), [install_of("unit", "1.1.0")], "what it does stood beside it: no second question");
            // 移除… asks first; 取消 takes it back; 移除 does it, and the first of the others is chosen.
            assert_eq!(column().1, Some(1));
            click(ids::REMOVE);
            assert_eq!(asked(), []);
            assert!(says(&text::confirm_remove("unit tool")) == 1 && enabled(ids::CANCEL_REMOVE) && !enabled(ids::REMOVE));
            click(ids::CANCEL_REMOVE);
            assert_eq!(button(ids::CONFIRM_REMOVE), None);
            click(ids::REMOVE);
            choose_row(0);
            assert_eq!(button(ids::CONFIRM_REMOVE), None, "a confirm is for the one it was asked of");
            choose_row(1);
            click(ids::REMOVE);
            click(ids::CONFIRM_REMOVE);
            assert_eq!(asked(), [PluginsAct::Remove("unit".into())]);
            assert_eq!((column().0.len(), column().1, says("removed unit")), (1, Some(0), 1));
            click(ids::CHECK_UPDATES);
            assert_eq!(asked(), [PluginsAct::Refresh]);
            // The last one gone: the way to the store.
            click(ids::REMOVE);
            click(ids::CONFIRM_REMOVE);
            assert!(fold(None, "", false).is_none() && drawn().lead.is_empty() && says(text::EMPTY_INSTALLED.s()) == 1 && enabled(ids::TO_STORE));
        });
    }

    /// One that asks itself is not asked about here as well: the page says where, and has a way back. When it could not be
    /// asked, the page does, with what there is to know.
    #[test]
    fn one_that_asks_before_its_removal_is_asked_about_once() {
        let mut n = now();
        n.installed = vec![InstalledNow { asks: true, ..installed_now("echo", "0.1.0") }, installed_now("unit", "1.0.0")];
        with_fake(n, || {
            enter(PageId::PluginsInstalled);
            choose_row(0);
            click(ids::REMOVE);
            assert_eq!(asked(), [PluginsAct::AskToLeave("echo".into())]);
            assert!(says(&text::asked_there("echo tool")) == 1 && says(&text::confirm_remove("echo tool")) == 0);
            assert!(enabled(ids::CANCEL_REMOVE) && button(ids::CONFIRM_REMOVE).is_none() && !enabled(ids::REMOVE) && !enabled(ids::SAVE_KEYWORDS));
            click(ids::REMOVE);
            click(ids::CONFIRM_REMOVE);
            assert_eq!(asked(), [], "what is not on the page is not done");
            // The person need not wait for one that has no window, and it does not go for that.
            click(ids::WAIT_NO_LONGER);
            assert_eq!(asked(), [PluginsAct::WaitNoLonger("echo".into())]);
            assert!(says("it is silent") == 1 && button(ids::WAIT_NO_LONGER).is_none());
            // It is to go, and waits: nothing more to press.
            set(PluginsNow { leaving: Some(LeavingNow { id: "echo".into(), step: Leaving::Goes }), ..current().unwrap() });
            refresh();
            assert!(says(&text::goes_next("echo tool")) == 1 && button(ids::CANCEL_REMOVE).is_none() && button(ids::CONFIRM_REMOVE).is_none());
            for (press, go) in [(ids::CANCEL_REMOVE, false), (ids::CONFIRM_REMOVE, true)] {
                set(PluginsNow { leaving: Some(LeavingNow { id: "echo".into(), step: Leaving::Unheard("it is silent".into()) }), ..current().unwrap() });
                refresh();
                assert!(says("it is silent") == 1 && enabled(ids::CONFIRM_REMOVE) && enabled(ids::CANCEL_REMOVE));
                // The other one is asked about here, and what is said of the first stays with it.
                choose_row(1);
                assert!(says("it is silent") == 0 && enabled(ids::REMOVE));
                choose_row(0);
                click(press);
                assert_eq!(asked(), [PluginsAct::Leave("echo".into(), go)]);
            }
        });
    }

    #[test]
    fn a_long_fold_matches_looking_up_each_row_separately() {
        let mut n = now();
        n.installed = (0..260).map(|i| installed_now(&format!("local{i}"), "1.0.0")).collect();
        n.installed[0].enabled = None;
        n.installed[1].enabled = Some(false);
        n.installed[2].may_run = false;
        n.installed[2].hand_made = true;
        n.installed[2].keywords = vec!["needle".into()];
        n.installed.push(InstalledNow { update: Some(paged()), ..installed_now("echo", "0.1.0") });
        n.installed.push(InstalledNow { name: "second".into(), ..installed_now("echo", "0.2.0") });
        n.broken = vec![
            broken_now("echo", None),
            BrokenNow { outdated: true, ..broken_now("old", Some(entry("old", "1.0.0"))) },
            broken_now("old", None),
            broken_now("lost", None),
        ];
        let local = Picture::from_premultiplied_bgra(1, 1, &[0, 0, 0, 255]).unwrap();
        n.icons.insert("echo".into(), local.clone());
        n.icons.insert("local2".into(), local);
        n.pictures.insert("a".repeat(64), Picture::from_premultiplied_bgra(1, 1, &[255; 4]).unwrap());
        let entries = vec![paged(), entry("echo", "0.1.0")];
        let expected: Vec<_> = super::listed(&n).iter().flat_map(|id| leaves(&n, &entries, std::slice::from_ref(id))).collect();
        n.index = ready(entries);
        with_fake(n, move || {
            enter(PageId::PluginsInstalled);
            let all = fold(None, "", false).unwrap();
            assert_eq!(all.selected, Some(0));
            assert_eq!(all.rows, expected);
            let filtered = fold(None, "needle", false).unwrap();
            assert_eq!(filtered.selected, None);
            assert_eq!(filtered.rows.len(), 1);
            assert_eq!(filtered.rows[0].name, "local2 tool");
            assert!(fold(None, "", true).unwrap().rows.is_empty());
        });
    }

    #[test]
    fn a_long_search_keeps_the_first_name_and_keywords_in_list_order() {
        let mut n = now();
        n.installed = (0..260).map(|i| installed_now(&format!("local{i}"), "1.0.0")).collect();
        n.installed.push(InstalledNow { keywords: vec!["needle".into()], ..installed_now("echo", "0.1.0") });
        n.installed.push(InstalledNow { update: Some(paged()), name: "second".into(), ..installed_now("echo", "0.2.0") });
        n.installed.push(InstalledNow { name: "needle".into(), ..installed_now("unit", "1.0.0") });
        let named = |id, name: &str| broken_now(id, Some(Entry { name: name.into(), ..entry(id, "1.0.0") }));
        n.broken = vec![named("old", "needle"), named("old", "second"), named("echo", "second"), broken_now("lost", None)];

        assert_eq!(matching(&n, "needle"), ["echo", "echo", "unit", "old", "old", "echo"]);
        assert!(matching(&n, "second").is_empty());
        assert_eq!(matching(&n, "lost"), ["lost"]);
    }

    /// The box over the column finds the installed ones by name and keyword; one that finds none leaves them all, and the one
    /// chosen stays through it.
    #[test]
    fn a_search_over_the_installed_ones_lists_those_found() {
        let mut n = now();
        n.installed = vec![installed_now("echo", "0.1.0"), InstalledNow { keywords: vec!["音量".into()], ..installed_now("unit", "1.0.0") }];
        n.broken = vec![broken_now("lost", None)];
        with_fake(n, || {
            enter(PageId::PluginsInstalled);
            let listed = |text: &str| {
                let f = fold(None, text, false).expect("the list");
                (f.open, f.rows.into_iter().map(|r| r.name).collect::<Vec<_>>().join(", "), f.selected)
            };
            assert_eq!(listed("yl"), (true, "unit tool".into(), None), "by a keyword's initials");
            assert_eq!(first_found("tool").as_deref(), Some("echo"));
            assert_eq!(first_found("yl").as_deref(), Some("unit"));
            assert_eq!(on_row("yl", 0).as_deref(), Some("unit"));
            assert_eq!(listed("lost"), (true, "lost".into(), None), "one that does not load, too");
            assert_eq!(listed("zzz"), (true, "echo tool, unit tool, lost".into(), Some(0)));
            assert_eq!((first_found("zzz"), first_found(" "), on_row("", 3)), (None, None, None));
            assert_eq!(says("echo tool"), 1);
            // On another page the list is closed until the box finds some of them.
            forget();
            let app = current();
            let open = |text| fold(app.as_ref(), text, false).map(|f| (f.open, f.rows.len(), f.selected));
            assert_eq!((open(""), open("zzz"), open("tool")), (Some((false, 0, None)), Some((false, 0, None)), Some((true, 2, None))));
            let filtered = fold(app.as_ref(), "yl", false).unwrap();
            assert_eq!(filtered.rows.len(), 1);
            assert_eq!(filtered.rows[0].name, "unit tool");
            let closed = fold(app.as_ref(), "yl", true).unwrap();
            assert!(!closed.open && closed.rows.is_empty());
        });
    }

    /// The line about an installed one is the store's only while that is about what is installed.
    #[test]
    fn an_installed_one_is_described_as_the_version_that_is_here() {
        for (version, hand_made, line) in [("0.2.0", false, "说一遍"), ("0.1.0", false, "its own"), ("0.2.0", true, "its own")] {
            let p = InstalledNow { description: "its own".into(), hand_made, ..installed_now("echo", version) };
            with_fake(PluginsNow { index: ready(vec![paged()]), installed: vec![p], ..now() }, move || {
                enter(PageId::PluginsInstalled);
                assert_eq!(says(line), 1, "{version} {hand_made}");
            });
        }
    }

    #[test]
    fn keywords_are_saved_on_enter_checked_first_and_put_back_by_default() {
        let mut n = now();
        n.installed = vec![installed_now("echo", "0.1.0")];
        with_fake(n, || {
            enter(PageId::PluginsInstalled);
            assert_eq!(field_value(ids::KEYWORDS).as_deref(), Some("echo"));
            assert!(!enabled(ids::DEFAULT_KEYWORDS), "the manifest's keywords: nothing to put back");
            did(Event::Typed(ids::KEYWORDS, "e 回声, e".into()));
            did(Event::Enter(ids::KEYWORDS));
            assert_eq!((asked(), says(text::KEYWORDS_REFUSED.s())), (vec![], 1), "a repeat is refused before the app hears of it");
            did(Event::Typed(ids::KEYWORDS, "e 回声".into()));
            click(ids::SAVE_KEYWORDS);
            assert_eq!(asked(), [PluginsAct::Keywords("echo".into(), Some(vec!["e".into(), "回声".into()]))]);
            assert_eq!((says(text::KEYWORDS_REFUSED.s()), field_value(ids::KEYWORDS).as_deref()), (0, Some("e 回声")));
            assert!(enabled(ids::DEFAULT_KEYWORDS));
            click(ids::DEFAULT_KEYWORDS);
            assert_eq!(asked(), [PluginsAct::Keywords("echo".into(), None)]);
            assert_eq!(field_value(ids::KEYWORDS).as_deref(), Some("echo"));
            // Esc puts the saved text back without saving.
            did(Event::Typed(ids::KEYWORDS, "typed".into()));
            did(Event::Escape(ids::KEYWORDS));
            assert_eq!((asked(), field_value(ids::KEYWORDS).as_deref()), (vec![], Some("echo")));
        });
    }

    #[test]
    fn a_step_under_way_disables_the_buttons_and_a_refresh_keeps_the_selection() {
        let mut n = now();
        n.installed = vec![installed_now("unit", "1.0.0"), installed_now("echo", "0.1.0")];
        with_fake(n, || {
            enter(PageId::PluginsInstalled);
            choose_installed("echo");
            did(Event::Typed(ids::KEYWORDS, "typed".into()));
            click(ids::REMOVE);
            assert_eq!(asking(), Some(text::remove("echo tool")));
            set(PluginsNow { busy: Some(text::downloading("echo tool")), ..current().unwrap() });
            refresh();
            assert_eq!(button(ids::CONFIRM_REMOVE), None, "no confirm while a step runs");
            for id in [ids::REMOVE, ids::SAVE_KEYWORDS, ids::CHECK_UPDATES] {
                assert!(!enabled(id), "{id}");
                click(id);
            }
            assert!(all().contains(&kit::switch_if(ids::ENABLE, text::ENABLE.s(), true, false)));
            click(ids::ENABLE);
            assert_eq!((asked(), button(ids::CONFIRM_REMOVE)), (vec![], None));
            assert_eq!((says(&text::downloading("echo tool")), column().1), (1, Some(1)));
            set(PluginsNow { busy: None, installed: vec![installed_now("unit", "1.0.0")], outcomes: vec![came("echo", true, "x")], ..current().unwrap() });
            refresh();
            assert_eq!((column().1, field_value(ids::KEYWORDS).as_deref()), (Some(0), Some("unit")), "it is gone: the first of the others");
        });
    }

    #[test]
    fn an_update_that_starts_to_run_all_the_time_says_so_and_asks_first_on_either_page() {
        let newer = entry_with("echo", "0.2.0", true);
        let said = text::starts_to_stay("echo tool", &newer.version);
        let mut n = now();
        n.index = ready(vec![newer.clone()]);
        let with_update = PluginsNow { installed: vec![InstalledNow { update: Some(newer.clone()), ..installed_now("echo", "0.1.0") }], ..n.clone() };
        // One made for an earlier FinalTools never ran all the time.
        let outdated = PluginsNow { broken: vec![BrokenNow { outdated: true, ..broken_now("echo", Some(newer.clone())) }], ..n };
        for (n, get) in [(with_update, ids::UPDATE), (outdated, ids::REINSTALL)] {
            let (said, first) = (said.clone(), n.clone());
            with_fake(n, move || {
                enter(PageId::PluginsInstalled);
                assert!(says(text::BACKGROUND.s()) == 1 && says(text::TRUST.s()) == 1);
                click(get);
                assert_eq!((asked(), asking(), says(&said)), (vec![], Some("更新「echo tool」？".into()), 1));
                click(ids::CLOSE);
                click(ids::INSTALL);
                assert_eq!((asked(), asking()), (vec![], None));
                click(get);
                refresh();
                click(ids::INSTALL);
                assert_eq!(asked(), [install_of("echo", "0.2.0")]);
                // The store says it in the same place.
                set(first.clone());
                forget();
                enter(PageId::PluginStore);
                did(Event::Press(ids::STORE_LIST, 0));
                assert_eq!((asked(), says(&said), says(text::BACKGROUND.s())), (vec![], 1, 0), "once");
                // The list changed under it (a newer version listed): it goes, and installs nothing.
                set(PluginsNow { index: ready(vec![entry_with("echo", "0.3.0", true)]), ..first });
                refresh();
                click(ids::INSTALL);
                assert_eq!((asked(), asking()), (vec![], None));
            });
        }
    }

    /// An app's update asks first only when it does more with the service than the version here.
    #[test]
    fn an_update_that_does_more_with_a_service_says_so_and_asks_first() {
        let had = App { service: "gmail".into(), tools: vec!["A".into()] };
        for (tools, asks) in [(&["A", "B"][..], true), (&["A"], false)] {
            let newer = app_entry("mail", "0.2.0", tools);
            let said = text::asks_for_more("mail tool", &newer.version);
            let n = PluginsNow { index: ready(vec![newer.clone()]), installed: vec![InstalledNow { app: Some(had.clone()), update: Some(newer), ..installed_now("mail", "0.1.0") }], ..now() };
            with_fake(n, move || {
                enter(PageId::PluginsInstalled);
                click(ids::UPDATE);
                assert_eq!((says(&said), asked().len()), (usize::from(asks), usize::from(!asks)));
                if asks {
                    click(ids::INSTALL);
                    assert_eq!(asked(), [install_of("mail", "0.2.0")]);
                }
            });
        }
    }

    /// One that runs all the time already and still will says it does; one that no longer will says nothing of it.
    #[test]
    fn an_update_of_one_that_runs_all_the_time_says_whether_it_still_will() {
        for (still, times) in [(true, 1), (false, 0)] {
            let newer = entry_with("echo", "0.2.0", still);
            let n = PluginsNow { index: ready(vec![newer.clone()]), installed: vec![InstalledNow { background: true, update: Some(newer), ..installed_now("echo", "0.1.0") }], ..now() };
            with_fake(n, move || {
                enter(PageId::PluginsInstalled);
                assert_eq!(says(text::BACKGROUND.s()), times);
                click(ids::UPDATE);
                assert_eq!((asked(), asking()), (vec![install_of("echo", "0.2.0")], None), "nothing new to agree to");
            });
        }
    }

    #[test]
    fn a_failed_refresh_keeps_the_list_and_says_it_failed() {
        let mut n = now();
        n.installed = vec![installed_now("echo", "0.2.0")];
        n.index = IndexNow::Ready { entries: vec![entry("echo", "0.2.0")].into(), front: Default::default(), age_secs: 60, refresh_failed: Some(text::UNREACHABLE.into()) };
        with_fake(n.clone(), move || {
            enter(PageId::PluginStore);
            assert_eq!(asked(), [PluginsAct::Renew], "a list a minute old is fetched again");
            set(n);
            refresh();
            let failed = text::refresh_failed(text::UNREACHABLE.s());
            assert!(says(&failed) == 1 && names() == ["echo"] && enabled(ids::REFRESH));
            enter(PageId::PluginsInstalled);
            assert_eq!(says(&failed), 1, "检查扩展更新 failing says so too");
        });
    }

    #[test]
    fn leaving_the_pages_tells_the_app_once_and_only_when_a_page_was_shown() {
        with_fake(now(), || {
            leave();
            assert_eq!(*LEFT.lock().unwrap(), 0, "no 扩展 page shown: nothing to stop");
            enter(PageId::PluginStore);
            assert_eq!(asked(), [PluginsAct::Renew]);
            leave();
            assert_eq!(*LEFT.lock().unwrap(), 1);
            assert!(drawn().items.is_empty(), "the pages' state is gone");
            leave();
            assert_eq!(*LEFT.lock().unwrap(), 1);
            assert!(!create(PageId::PluginPage, false), "no plug-in to show");
        });
    }

    #[test]
    fn a_plug_in_that_does_not_load_stands_apart_and_offers_reinstall_or_remove() {
        // The index lists it at a version that runs all the time: no update from 0.0.0.
        let listed = entry_with("echo", "0.2.0", true);
        let mut n = now();
        n.installed = vec![installed_now("unit", "1.0.0")];
        n.broken = vec![broken_now("echo", Some(listed.clone()))];
        n.index = ready(vec![listed.clone(), entry("unit", "1.0.0")]);
        let first = n.clone();
        with_fake(n, move || {
            enter(PageId::PluginsInstalled);
            assert_eq!(column().0, rows_of(&[("unit tool", ""), ("echo tool", text::BROKEN_MARK.s())]), "after the ones that load");
            choose_installed("echo");
            for line in [text::broken_line("plugin.json: no").as_str(), &text::reinstall_line(&listed.version), text::BACKGROUND.s(), text::SOURCE.s(), text::TRUST.s()] {
                assert_eq!(says(line), 1, "{line}");
            }
            assert_eq!((switch(ids::ENABLE), button(ids::UPDATE), field_value(ids::KEYWORDS)), (None, None, None), "nothing to enable, update or name");
            for id in [ids::ENABLE, ids::STAYS, ids::UPDATE, ids::SAVE_KEYWORDS, ids::DEFAULT_KEYWORDS] {
                click(id);
            }
            assert_eq!(asked(), [], "what is not there does nothing");
            assert_eq!(button(ids::REINSTALL).map(|b| (b.label, b.enabled)), Some((text::REINSTALL.into(), true)));
            click(ids::REINSTALL);
            assert_eq!(asked(), [install_of("echo", "0.2.0")]);
            assert_eq!((column().1, says("echo tool")), (Some(1), 1), "it loads now, and stays chosen");
            // 移除 asks first, then removes.
            set(first.clone());
            refresh();
            click(ids::REMOVE);
            assert!(says(&text::confirm_remove("echo tool")) == 1 && !enabled(ids::REINSTALL), "not under the confirm");
            click(ids::CONFIRM_REMOVE);
            assert_eq!(asked(), [PluginsAct::Remove("echo".into())]);
            assert_eq!(column(), (rows_of(&[("unit tool", "")]), Some(0)));
            // The store: a reinstall, never an update.
            set(first.clone());
            forget();
            enter(PageId::PluginStore);
            let row = wares().remove(0);
            assert_eq!((row.line, row.tone, row.end), (text::broken_line("plugin.json: no"), Tone::Warning, act_of(text::REINSTALL.s(), true)));
            did(Event::Press(ids::STORE_LIST, 0));
            assert_eq!((asking(), says(text::BACKGROUND.s())), (Some("重新安装「echo tool」？".into()), 1));
            click(ids::INSTALL);
            assert_eq!(asked(), [install_of("echo", "0.2.0")]);
        });
        // Nothing to reinstall: the line says why, and 移除 is the one button. No list yet; a list without it; a
        // list whose version this build does not run.
        let later = Entry { api: ft_plugin_core::API + 1, ..entry("echo", "1.0.0") };
        let cases = [
            (IndexNow::NotFetched, None, text::REINSTALL_NEEDS_LIST),
            (ready(vec![entry("unit", "1.0.0")]), None, text::NOT_IN_STORE),
            (ready(vec![later.clone()]), Some(later), text::NEEDS_NEWER),
        ];
        for (index, listed, line) in cases {
            with_fake(PluginsNow { index, broken: vec![broken_now("echo", listed)], ..now() }, move || {
                enter(PageId::PluginsInstalled);
                assert_eq!((says(line.s()), button(ids::REINSTALL), enabled(ids::REMOVE)), (1, None, true), "{line}");
                click(ids::REINSTALL);
                assert_eq!(asked(), []);
            });
        }
    }

    #[test]
    fn a_plug_in_for_an_earlier_finaltools_waits_for_its_update() {
        let mut n = now();
        n.broken = vec![BrokenNow { outdated: true, ..broken_now("echo", Some(entry("echo", "0.2.0"))) }];
        n.index = ready(vec![entry("echo", "0.2.0")]);
        with_fake(n, || {
            assert_eq!(current().unwrap().updates(), 1);
            enter(PageId::PluginStore);
            assert_eq!((wares()[0].line.as_str(), wares()[0].end.clone()), (text::OUTDATED.s(), act_of(text::UPDATE.s(), true)));
            enter(PageId::PluginsInstalled);
            assert_eq!(column().0, rows_of(&[("echo tool", text::OUTDATED_MARK.s())]));
            assert!(says(text::OUTDATED.s()) == 1 && says(&text::update_line(&Version::parse("0.2.0").unwrap())) == 1);
            assert_eq!(button(ids::REINSTALL).unwrap().label, text::UPDATE);
            click(ids::REINSTALL);
            assert_eq!(asked(), [install_of("echo", "0.2.0")]);
        });
    }

    /// An entry in category `of`, with a screenshot of its own.
    fn of_kind(id: &str, of: &str) -> Entry {
        let image = serde_json::json!({ "title": id, "url": format!("{}/download/store-index/{id}.png", ft_plugin_store::RELEASES), "size": 9, "sha256": id[id.len() - 1..].repeat(64) });
        listed(id, "1.0.0", false, serde_json::json!({ "summary": id, "features": ["f"], "category": of, "shots": [image] }))
    }

    /// Five about files, one for the media and one of no category.
    fn kinds() -> Vec<Entry> {
        let files = (1..6).map(|n| of_kind(&format!("f{n}"), "files"));
        files.chain([of_kind("m6", "media"), entry("echo", "1.0.0")]).collect()
    }

    /// 发现 shows the first of each category and leads to all of it; a category has a tab once something is in it.
    #[test]
    fn the_store_shows_its_categories_and_each_by_itself() {
        with_fake(PluginsNow { index: ready(kinds()), ..now() }, || {
            enter(PageId::PluginStore);
            let files = text::category(Category::Files).to_string();
            let media = text::category(Category::Media).to_string();
            assert_eq!(tabs_now(), (vec![text::FRONT.to_string(), files.clone(), media.clone(), text::ALL.to_string()], Some(0)));
            let shown = || shelves_of(ids::STORE_LIST).into_iter().map(|(title, rows)| (title, rows.into_iter().map(|w| w.key).collect::<Vec<_>>().join(" "))).collect::<Vec<_>>();
            assert_eq!(shown(), [(files, "f1 f2 f3 f4".to_string()), (media, "m6".into()), (text::OTHERS.to_string(), "echo".into())]);
            assert_eq!(leads(&Event::Select(ids::STORE_LIST, 4)), Some(Way::Page("m6".into())), "counted through the parts");
            click(ids::SEE_ALL);
            assert_eq!((tabs_now().1, shown()), (Some(1), vec![(String::new(), "f1 f2 f3 f4 f5".to_string())]));
            did(Event::Choose(ids::TABS, 2));
            assert_eq!(shown(), [(String::new(), "m6".to_string())]);
            did(Event::Choose(ids::TABS, 9));
            assert_eq!(tabs_now().1, Some(2), "there is no such tab");
            // While something is looked for no tab says what is shown, and a tab ends the search.
            did(Event::Search("f2".into()));
            assert_eq!((tabs_now().1, names()), (None, vec!["f2".to_string()]));
            did(Event::Choose(ids::TABS, 3));
            assert_eq!((query().as_str(), tabs_now().1, names().len()), ("", Some(3), 7));
            // Each is a place of its own.
            let places: Vec<u32> = (0..4).map(|t| { did(Event::Choose(ids::TABS, t)); place() }).chain([{ did(Event::Search("f".into())); place() }]).collect();
            assert_eq!(places.iter().collect::<std::collections::HashSet<_>>().len(), 5, "{places:?}");
        });
        // The one category there was is gone from the list: 发现 shows, and the tabs say so.
        with_fake(PluginsNow { index: ready(kinds()), ..now() }, || {
            enter(PageId::PluginStore);
            did(Event::Choose(ids::TABS, 2));
            set(PluginsNow { index: ready(vec![entry("echo", "1.0.0")]), ..now() });
            refresh();
            assert_eq!((tabs_now(), names()), ((vec![text::FRONT.to_string(), text::ALL.to_string()], Some(0)), vec!["echo".to_string()]));
            assert_eq!(shelves_of(ids::STORE_LIST)[0].0, "", "one part alone has no title");
            set(PluginsNow { index: ready(kinds()), ..now() });
            refresh();
            did(Event::Choose(ids::TABS, 2));
            set(PluginsNow { index: ready(Vec::new()), ..now() });
            refresh();
            assert_eq!((tabs_now().1, says(text::EMPTY_STORE.s())), (Some(0), 1), "nor has an empty one");
        });
    }

    /// What is found shows a screenshot each, asked for once what is looked for has stood for a moment.
    #[test]
    fn what_is_found_shows_its_first_screenshot() {
        with_fake(PluginsNow { index: ready(kinds()), ..now() }, || {
            enter(PageId::PluginStore);
            assert!(wares().iter().all(|w| w.shot.is_none()) && found_wanted().is_none());
            did(Event::Search("f1".into()));
            assert_eq!(wares()[0].shot, Some(Shot { title: "f1".into(), picture: None }), "its place is kept");
            assert_eq!(found_wanted(), Some(vec!["f1".to_string()]));
            found_due();
            found_due();
            assert_eq!((std::mem::take(&mut *FOUND.lock().unwrap()), found_wanted()), (vec![vec!["f1".to_string()]], None), "once");
            let picture = Picture::from_premultiplied_bgra(1, 1, &[0, 0, 0, 255]).unwrap();
            set(PluginsNow { pictures: [(small(&"1".repeat(64)), picture.clone())].into(), ..current().unwrap() });
            refresh();
            assert_eq!(wares()[0].shot.as_ref().unwrap().picture, Some(picture));
            did(Event::Search("echo".into()));
            assert_eq!(wares()[0].shot, None, "it has none");
            did(Event::Search("zzz".into()));
            assert_eq!(found_wanted(), Some(vec![]), "those asked for are no longer shown");
            found_due();
            assert_eq!((std::mem::take(&mut *FOUND.lock().unwrap()), found_wanted()), (vec![vec![]], None));
            // The page of one is looked at: its own pictures alone. Back at the results the rest are asked for again.
            did(Event::Search("f1".into()));
            found_due();
            enter_of("f1");
            assert_eq!(found_wanted(), None);
            assert!(create(PageId::PluginStore, true));
            assert_eq!(found_wanted(), Some(vec!["f1".to_string()]));
            found_due();
            did(Event::Choose(ids::TABS, 0));
            assert_eq!(found_wanted(), Some(vec![]));
        });
        with_fake(PluginsNow { store_allowed: false, index: ready(kinds()), ..now() }, || {
            enter(PageId::PluginStore);
            did(Event::Search("f1".into()));
            assert_eq!(found_wanted(), None, "the store may not connect");
        });
    }

    /// The page of a plug-in leads to others like it, and back one after another.
    #[test]
    fn a_page_leads_to_others_like_it_and_back_one_by_one() {
        with_fake(PluginsNow { index: ready(kinds()), ..now() }, || {
            let alike = || shelves_of(ids::ALIKE).into_iter().flat_map(|(_, rows)| rows).map(|w| w.key).collect::<Vec<_>>().join(" ");
            enter(PageId::PluginStore);
            did(Event::Choose(ids::TABS, 1));
            enter_of("f1");
            LOOKED.lock().unwrap().clear();
            assert_eq!((alike().as_str(), leads_back(true)), ("f2 f3 f4 f5", Some(text::category(Category::Files).to_string())));
            assert_eq!(leads_back(false), None, "it was opened from elsewhere");
            let first = place();
            assert_eq!(leads(&Event::Select(ids::ALIKE, 1)), Some(Way::Page("f3".into())));
            assert!(go_on(&"f3".into()));
            assert_eq!((alike().as_str(), leads_back(true)), ("f1 f2 f4 f5", Some("f1 tool".into())));
            let second = place();
            assert!(go_on(&"f1".into()), "round to the first: another page");
            let third = place();
            assert!(first != second && second != third && first != third);
            assert!(step_back());
            assert_eq!((place(), leads_back(true)), (second, Some("f1 tool".into())));
            assert!(step_back());
            assert_eq!(place(), first);
            assert!(!step_back(), "the store is next");
            assert!(go_on(&"f4".into()));
            assert!(![first, second, third].contains(&place()), "it does not begin where one left before was");
            assert!(step_back() && place() == first);
            assert_eq!(LOOKED.lock().unwrap().iter().flatten().map(String::as_str).collect::<Vec<_>>(), ["f3", "f1", "f3", "f1", "f4", "f1"]);
            // One of them is had without leaving the page.
            did(Event::Press(ids::ALIKE, 0));
            assert_eq!(asking(), Some("安装「f2 tool」？".into()));
            click(ids::INSTALL);
            assert_eq!(asked(), [install_of("f2", "1.0.0")]);
            enter_of("echo");
            assert_eq!(alike(), "", "of no category");
        });
    }

    /// How much of a plug-in has come is seen where its button was; and updates of which each needs an answer are looked at.
    #[test]
    fn a_ring_fills_and_updates_that_ask_are_looked_at() {
        let mut n = now();
        n.index = ready(vec![entry_with("echo", "0.2.0", true), entry("unit", "1.0.0"), entry("wait", "1.0.0")]);
        n.installed = vec![InstalledNow { update: Some(entry_with("echo", "0.2.0", true)), ..installed_now("echo", "0.1.0") }];
        n.getting = vec![GettingNow { part: Some(40), ..on_its_way("unit", false) }, on_its_way("wait", true)];
        with_fake(n, || {
            enter(PageId::PluginStore);
            assert_eq!(wares().iter().map(|w| w.end.as_ref().unwrap().sign).collect::<Vec<_>>(), [None, Some(Sign::Part(40)), None]);
            assert_eq!((says(&text::updates(1)), button(ids::UPDATE_ALL)), (1, None), "it starts to run all the time");
            assert_eq!(leads(&Event::Click(ids::TO_UPDATES)), Some(Way::Manage("echo".into())));
            enter_of("unit");
            assert_eq!(button(ids::GET).unwrap().sign, Some(Sign::Part(40)));
        });
    }

    /// 全部更新 stands over the updates that need no answer of their own, and not over what a search of the store has found.
    #[test]
    fn every_update_is_asked_for_at_once_while_there_are_some_to_bring_in() {
        let with_update = |id: &str| InstalledNow { update: Some(entry(id, "1.1.0")), ..installed_now(id, "1.0.0") };
        let n = PluginsNow { installed: vec![with_update("echo"), with_update("unit")], together: 2, ..now() };
        with_fake(n, || {
            enter(PageId::PluginsInstalled);
            assert_eq!(button(ids::UPDATE_ALL).map(|b| (b.label, b.enabled)), Some((text::UPDATE_ALL.into(), true)));
            set(PluginsNow { busy: Some(text::downloading_of("echo tool", 1, 2)), ..current().unwrap() });
            refresh();
            assert!(button(ids::UPDATE_ALL).is_some() && !enabled(ids::UPDATE_ALL));
            click(ids::UPDATE_ALL);
            assert_eq!(asked(), []);
            set(PluginsNow { busy: None, ..current().unwrap() });
            refresh();
            click(ids::UPDATE_ALL);
            assert_eq!((asked(), button(ids::UPDATE_ALL)), (vec![PluginsAct::UpdateAll], None), "those left are confirmed one by one");
        });
    }

    #[test]
    fn both_lists_are_fetched_again_each_time_they_are_opened() {
        let aged = |age_secs| IndexNow::Ready { entries: vec![entry("echo", "0.2.0")].into(), front: Default::default(), age_secs, refresh_failed: None };
        let failed = || IndexNow::Failed(text::UNREACHABLE.into());
        let of = |index, busy: Option<&str>| PluginsNow { index, busy: busy.map(str::to_string), ..now() };
        for page in [PageId::PluginStore, PageId::PluginsInstalled] {
            let wants = |index, busy, back| wants_index(page, back, &of(index, busy));
            assert!(wants(IndexNow::NotFetched, None, false) && wants(aged(FRESH), None, false) && wants(failed(), None, false));
            assert!(!wants(aged(FRESH - 1), None, false) && !wants(aged(600), Some("busy"), false) && !wants(IndexNow::Fetching, None, false));
            assert!(!wants(aged(600), None, true) && !wants(failed(), None, true), "back from a plug-in's page, as it was left");
        }
        assert!(!wants_index(PageId::PluginPage, false, &of(aged(600), None)) && wants_index(PageId::PluginPage, false, &of(IndexNow::NotFetched, None)));
        for page in [PageId::PluginStore, PageId::PluginsInstalled] {
            with_fake(now(), move || {
                assert!(create(page, false));
                assert_eq!(asked(), [PluginsAct::Renew]);
            });
        }
        // The rows there were stand while the next list is on its way, on the other page too.
        let n = PluginsNow { index: aged(1), installed: vec![installed_now("echo", "0.1.0")], ..now() };
        with_fake(n.clone(), move || {
            enter(PageId::PluginStore);
            set(PluginsNow { index: IndexNow::Fetching, busy: Some(text::LOADING.into()), ..n });
            enter(PageId::PluginsInstalled);
            enter(PageId::PluginStore);
            assert_eq!((names(), asked()), (vec!["echo".to_string()], vec![]));
        });
    }

    #[test]
    fn the_store_brings_all_updates_in_too() {
        let mut n = now();
        n.installed = vec![InstalledNow { update: Some(entry("echo", "0.2.0")), ..installed_now("echo", "0.1.0") }];
        (n.index, n.together) = (ready(vec![entry("echo", "0.2.0")]), 1);
        with_fake(n, || {
            enter(PageId::PluginStore);
            did(Event::Search("echo".into()));
            assert_eq!(button(ids::UPDATE_ALL), None, "a search shows a few of them");
            assert!(!event(&Event::Click(ids::UPDATE_ALL)));
            did(Event::Search(String::new()));
            did(Event::Choose(ids::TABS, 1));
            assert_eq!(button(ids::UPDATE_ALL), None, "it stands on 发现");
            did(Event::Choose(ids::TABS, 0));
            assert!(says(&text::updates(1)) == 1 && says("echo tool") == 1, "and names them");
            assert!(enabled(ids::UPDATE_ALL));
            click(ids::UPDATE_ALL);
            assert_eq!(asked(), [PluginsAct::UpdateAll]);
        });
    }

    #[test]
    fn what_runs_shows_its_memory_and_can_be_ended() {
        let mut n = now();
        n.installed = vec![InstalledNow { background: true, running: true, memory: Some(3 << 19), ..installed_now("echo", "0.1.0") }, installed_now("unit", "0.1.0")];
        with_fake(n, || {
            enter(PageId::PluginsInstalled);
            assert_eq!((says("正在运行，占用内存 1.5 MB。"), switch(ids::STAYS)), (1, Some(true)));
            assert_eq!(says(text::BACKGROUND.s()), 0, "of the one installed the switch says it");
            click(ids::END);
            assert_eq!(asked(), [PluginsAct::End("echo".into())]);
            assert!(says(text::NOT_RUNNING.s()) == 1 && button(ids::END).is_none());
            click(ids::END);
            assert_eq!(asked(), [], "there is nothing to end");
            click(ids::STAYS);
            assert_eq!((asked(), says(text::NOT_RUNNING.s())), (vec![PluginsAct::Background("echo".into(), false)], 0));
            // One that has a panel alone has neither.
            choose_row(1);
            click(ids::STAYS);
            click(ids::END);
            assert_eq!((asked(), switch(ids::STAYS)), (vec![], None));
        });
    }

    /// One that may run in the background shows as that only once the person had it do so.
    #[test]
    fn one_that_may_stay_has_the_switch_and_is_marked_only_when_it_is_on() {
        let mut n = now();
        n.installed = vec![InstalledNow { may_stay: true, stays: false, ..installed_now("echo", "0.1.0") }];
        with_fake(n, || {
            enter(PageId::PluginsInstalled);
            let marked = || drawn().items.iter().any(|i| matches!(i, Item::Hero(h) if h.tags.iter().any(|t| t == text::BACKGROUND_TAG.s())));
            assert_eq!((switch(ids::STAYS), says(text::NOT_RUNNING.s()), marked()), (Some(false), 0, false));
            click(ids::STAYS);
            assert_eq!((asked(), switch(ids::STAYS)), (vec![PluginsAct::Background("echo".into(), true)], Some(true)));
            assert!(marked() && says(text::NOT_RUNNING.s()) == 1);
        });
    }

    #[test]
    fn one_made_to_show_in_the_input_row_has_a_switch_for_it() {
        let mut n = now();
        n.installed = vec![InstalledNow { background: true, in_row: Some(true), ..installed_now("echo", "0.1.0") }, installed_now("unit", "0.1.0")];
        with_fake(n, || {
            enter(PageId::PluginsInstalled);
            assert_eq!(switch(ids::IN_ROW), Some(true));
            click(ids::IN_ROW);
            assert_eq!((asked(), switch(ids::IN_ROW)), (vec![PluginsAct::InRow("echo".into(), false)], Some(false)));
            choose_row(1);
            click(ids::IN_ROW);
            assert_eq!((asked(), switch(ids::IN_ROW)), (vec![], None));
        });
    }

    #[test]
    fn the_page_is_drawn_again_only_when_what_it_shows_changed() {
        let mut n = now();
        n.installed = vec![InstalledNow { running: true, memory: Some(1), ..installed_now("echo", "0.1.0") }];
        with_fake(n, || {
            enter(PageId::PluginsInstalled);
            assert!(!look());
            let mut n = current().unwrap();
            n.installed[0].memory = Some(2);
            set(n);
            assert!(look() && !look());
        });
    }

    /// A plug-in's own settings stand over what the program sets of it, and a page of theirs has the window to itself.
    #[test]
    fn a_plug_ins_own_settings_open_and_are_told_what_is_set() {
        use ft_plugin_core::settings::{Group as Part, Kind};
        let page = Page::new()
            .group(Part::new().toggle("rings", "圆环", false).row("more", "更多", Kind::Link { page: "more".into(), value: String::new(), level: Default::default() }).panel("edit", "编辑", "draw"))
            .page("more", "更多", vec![Part::new().text("name", "名称", "a", "")]);
        let here = OwnNow::Here(Arc::new(OwnPage::new(Arc::new(page), vec![])));
        let mut n = now();
        n.installed = vec![InstalledNow { settings: true, ..installed_now("echo", "0.1.0") }, installed_now("unit", "1.0.0")];
        with_fake(n, move || {
            enter(PageId::PluginsInstalled);
            choose_installed("echo");
            assert_eq!((asked(), says(own::text::LOADING.s())), (vec![], 1), "not before the person stays with it");
            own_due();
            own_due();
            assert_eq!(asked(), [PluginsAct::Own { id: Some("echo".into()), again: false }]);
            set(PluginsNow { own: Some(("echo".into(), here)), ..current().unwrap() });
            refresh();
            let row = |title: &str| {
                let rows = drawn().items.into_iter().filter_map(|i| if let Item::Group(g) = i { Some(g.rows) } else { None }).flatten();
                rows.into_iter().find(|r| r.title == title).map(|r| r.id)
            };
            let set_to = |row: &str, value| PluginsAct::Set { id: "echo".into(), row: row.into(), value };
            click(row("圆环").unwrap());
            assert_eq!(asked(), [set_to("rings", ft_plugin_core::settings::Value::On(true))]);
            assert_eq!(leads(&Event::Click(row("编辑").unwrap())), Some(Way::OpenWith("echo".into(), "draw".into())));
            assert!(enabled(ids::REMOVE) && field_value(ids::KEYWORDS).is_some());
            let first = place();
            click(row("更多").unwrap());
            assert!(button(ids::REMOVE).is_none() && field_value(ids::KEYWORDS).is_none() && drawn().bar.is_some_and(|b| b.back.is_some()));
            let below = place();
            did(Event::Typed(row("名称").unwrap(), "b".into()));
            assert!(step_back() && !step_back());
            assert_eq!(asked(), [set_to("name", ft_plugin_core::settings::Value::Text("b".into()))]);
            choose_installed("unit");
            let other = place();
            assert!(first != below && first != other && below != other, "each keeps how far it was scrolled");
            choose_installed("echo");
            click(row("更多").unwrap());
            did(Event::Typed(row("名称").unwrap(), "c".into()));
            enter(PageId::PluginStore);
            assert_eq!(asked()[0], set_to("name", ft_plugin_core::settings::Value::Text("c".into())), "another page is opened");
            enter(PageId::PluginsInstalled);
            asked();
            choose_installed("unit");
            assert_eq!(own_wanted(), None);
            assert_eq!(asked(), [PluginsAct::Own { id: None, again: false }], "nobody looks at them");
            let mut n = current().unwrap();
            n.installed[0].running = true;
            set(n);
            refresh();
            choose_installed("echo");
            assert_eq!(asked(), [PluginsAct::Own { id: Some("echo".into()), again: false }], "at once, where nothing has to be started");
        });
    }

    #[test]
    fn a_folder_made_by_hand_says_what_a_plug_in_can_do_until_it_is_allowed() {
        let mut n = now();
        n.installed = vec![InstalledNow { hand_made: true, may_run: false, ..installed_now("echo", "0.1.0") }];
        with_fake(n, || {
            enter(PageId::PluginsInstalled);
            assert_eq!(column().0, rows_of(&[("echo tool", text::HAND_MADE_MARK.s())]));
            assert!(says(text::HAND_MADE.s()) == 1 && says(text::TRUST.s()) == 1 && button(ids::OPEN).is_none());
            click(ids::ALLOW);
            assert_eq!(asked(), [PluginsAct::Allow { id: "echo".into(), place: "1".into() }]);
            assert_eq!((button(ids::ALLOW), says(text::HAND_MADE.s()), enabled(ids::OPEN)), (None, 1, true), "it still says where it came from");
            click(ids::ALLOW);
            assert_eq!(asked(), []);
        });
    }

    /// Every enabled button of the pages comes to something: an act asked of the app, another page, or a confirm
    /// opened, whose own button acts.
    #[test]
    fn every_enabled_button_comes_to_something() {
        let newer = entry_with("echo", "0.2.0", true);
        let mut n = now();
        n.installed = vec![InstalledNow { update: Some(newer.clone()), ..installed_now("echo", "0.1.0") }, InstalledNow { custom_keywords: true, enabled: None, hand_made: true, may_run: false, ..installed_now("unit", "1.0.0") }];
        n.broken = vec![BrokenNow { outdated: true, ..broken_now("gone", Some(entry("gone", "1.0.0"))) }, broken_now("lost", None)];
        n.index = ready(vec![newer, entry("unit", "1.0.0"), entry("gone", "1.0.0"), entry("new", "1.0.0")]);
        n.together = 1;
        with_fake(n.clone(), move || {
            let buttons = || all().into_iter().filter_map(|i| if let Item::Buttons(b) = i { Some(b) } else { None }).flatten().filter(|b| b.enabled).map(|b| b.id).collect::<Vec<_>>();
            let mut pressed = 0;
            for (page, id) in [(PageId::PluginStore, ""), (PageId::PluginPage, "echo"), (PageId::PluginPage, "unit"), (PageId::PluginPage, "gone"), (PageId::PluginPage, "new"), (PageId::PluginsInstalled, "echo"), (PageId::PluginsInstalled, "unit"), (PageId::PluginsInstalled, "gone"), (PageId::PluginsInstalled, "lost")] {
                let begin = || {
                    forget();
                    set(n.clone());
                    enter(if page == PageId::PluginPage { PageId::PluginStore } else { page });
                    if page == PageId::PluginPage {
                        enter_of(id);
                    }
                    choose_installed(id);
                    asked();
                };
                begin();
                for b in buttons() {
                    begin();
                    let goes = leads(&Event::Click(b)).is_some();
                    if !goes {
                        click(b);
                    }
                    if b == ids::FROM_FILE {
                        assert_eq!(asking().as_deref(), Some(text::FROM_FILE_TITLE.s()));
                        continue;
                    }
                    if asking().is_some() {
                        click(if button(ids::CONFIRM_REMOVE).is_some() { ids::CONFIRM_REMOVE } else { ids::INSTALL });
                    }
                    assert!(goes || !asked().is_empty(), "{page:?} of {id}: button {b} came to nothing");
                    pressed += 1;
                }
            }
            assert!(pressed >= 20, "{pressed} buttons pressed");
        });
    }

    #[test]
    fn the_keywords_field_follows_an_update_unless_typed_in() {
        let mut n = now();
        n.installed = vec![installed_now("echo", "0.1.0")];
        with_fake(n, || {
            enter(PageId::PluginsInstalled);
            assert_eq!(field_value(ids::KEYWORDS).as_deref(), Some("echo"));
            // An update brought new default keywords.
            set(PluginsNow { installed: vec![InstalledNow { keywords: vec!["echo".into(), "回声".into()], ..installed_now("echo", "0.2.0") }], ..current().unwrap() });
            refresh();
            assert_eq!(field_value(ids::KEYWORDS).as_deref(), Some("echo 回声"));
            // What the person is typing is not replaced.
            did(Event::Typed(ids::KEYWORDS, "mine".into()));
            set(PluginsNow { installed: vec![InstalledNow { keywords: vec!["e3".into()], ..installed_now("echo", "0.3.0") }], ..current().unwrap() });
            refresh();
            assert_eq!(with_live(|l| l.keywords.text().to_string()).as_deref(), Some("mine"));
            assert_eq!(field_value(ids::KEYWORDS).as_deref(), Some("echo 回声"), "the field is not shown anew");
        });
    }
}
