//! 插件 › 应用: the plug-ins that work with a service of the person's ([`ft_plugin_core::manifest::App`]), and Composio,
//! through which they reach it (`docs/08-plugins/apps.md`). One press of 接入 does all that is missing: the plug-in
//! installed, Composio signed in to, the service agreed to. Showing the page asks Composio nothing.
//!
//! What waits for the browser or the network does so on a thread of its own ([`aside`]) and goes on while the window is
//! closed; what it finds comes to [`arrived`].

use std::cell::RefCell;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use ft_actions_win::Outcome;
use ft_plugin_core::manifest::App;
use ft_plugin_core::protocol::AppState;
use ft_plugin_store::index::Entry;
use ft_plugin_store::text as store;
use ft_ui::centre::{Act, RowIcon, Sheet, Ware, SHEET};
use ft_ui::picture::Picture;

use super::kit::{self, Event, Item, Tone};
use super::plugins::{self, IndexNow, InstalledNow, PluginsAct, PluginsNow, Way};
use super::{open_address, Waker};
use crate::account::Cancel;
use crate::composio::{Apps, Page, SignedOut, Why};
use crate::util::log;

pub mod ids {
    use super::super::kit::Id;
    pub const LIST: Id = 1701;
    /// 取消 or 关闭 on what lies over the page.
    pub const CLOSE: Id = 1702;
    pub const JOIN: Id = 1703;
    pub const PART: Id = 1704;
    pub const OPEN: Id = 1705;
    pub const SIGN_IN: Id = 1706;
    /// 登出…, which asks first.
    pub const SIGN_OUT: Id = 1707;
    pub const CONFIRM_SIGN_OUT: Id = 1708;
    /// Out on this computer only, when Composio could not be told.
    pub const FORGET: Id = 1709;
    pub const PAGE_AGAIN: Id = 1710;
    pub const CANCEL: Id = 1711;
    pub const REFRESH: Id = 1712;
}

pub mod text {
    pub const TITLE: &str = "应用";
    pub const ABOUT: &str = "接入你在用的服务，然后从输入窗使用它。";
    pub const COMPOSIO: &str = "Composio";
    pub const COMPOSIO_LINE: &str = "FinalTools 通过它连接各个应用，只需要登录一次";
    pub const JOIN: &str = "接入";
    pub const JOINED: &str = "已接入";
    pub const DOING: &str = "进行中…";
    pub const SIGN_IN: &str = "登录";
    pub const SIGNED_IN: &str = "已登录";
    pub const SIGN_OUT: &str = "登出…";
    pub const CONFIRM_SIGN_OUT: &str = "登出";
    pub const PART: &str = "断开";
    pub const CLOSE: &str = "关闭";
    pub const CANCEL: &str = "取消";
    pub const PAGE_AGAIN: &str = "重新打开网页";
    pub const FORGET: &str = "只在这台电脑登出";
    pub const NONE_YET: &str = "商店里还没有可以接入的应用。";

    pub const INSTALLING: &str = "正在安装插件…";
    pub const SIGNING_IN: &str = "正在登录 Composio…";
    pub const JOINING: &str = "正在接入…";
    pub const PARTING: &str = "正在断开…";
    pub const SIGNING_OUT: &str = "正在断开应用并登出…";

    pub const IN_BROWSER: &str = "请在浏览器里继续";
    pub const COMES_BACK: &str = "完成后会自动回到这里。";
    pub const NO_BROWSER: &str = "无法打开浏览器。";

    pub const SIGN_IN_ABOUT: &str = "会打开浏览器，用你的 Composio 账号登录；没有账号可以在那个网页上注册。FinalTools 看不到你的密码。";
    /// Before anything is connected.
    pub const SCOPE: &str = "授权由 Composio 申请，权限可能比这个插件用到的更大。例如 Gmail 会是整个邮箱。";
    pub const KEPT_THERE: &str = "经过 Composio 的内容，Composio 可能会保留最多一年。";
    pub const PART_ABOUT: &str = "断开后，Composio 不能再访问这个服务。你其他电脑上的 FinalTools 也会一起断开。";
    pub const NOT_KEPT: &str = "没有保存成功，下次启动 FinalTools 后可能要重新登录、重新接入。";
    pub const NOT_FORGOTTEN: &str = "已登出，但这台电脑上的登录信息没有删除成功。";
    pub const SIGNED_OUT: &str = "已登出。";
    pub const PARTED: &str = "已断开。";
    /// A service whose plug-in is gone, here and from the store.
    pub const NO_PLUGIN: &str = "目前没有插件在用这个服务。";
    pub const NOT_INSTALLED: &str = "插件没有安装成功。";

    /// Composio's page may ask for a project and does not say what for; the person is told which to take, not what to
    /// weigh.
    pub fn sign_in_there(project: Option<&str>) -> String {
        let which = project.map_or_else(|| "选第一个就好".to_string(), |name| format!("选「{name}」，上次用的是它"));
        format!("在打开的网页上登录 Composio。如果网页要你选项目（Project），{which}。")
    }

    pub fn code(code: &str) -> String {
        format!("网页上显示的代码应该是 {code}。")
    }

    pub fn allow_there(name: &str) -> String {
        format!("在打开的网页上选择要接入「{name}」的账号，并同意授权。")
    }

    pub fn ask(name: &str) -> String {
        format!("接入「{name}」？")
    }

    pub fn steps(steps: &[&str]) -> String {
        format!("接下来会{}。", steps.join("，然后"))
    }

    pub fn signed_in(project: Option<&str>) -> String {
        project.map_or_else(|| SIGNED_IN.to_string(), |name| format!("{SIGNED_IN} · 项目「{name}」"))
    }

    pub fn joined(keyword: Option<&str>) -> String {
        keyword.map_or_else(|| JOINED.to_string(), |k| format!("{JOINED} · 在输入窗输入「{k}」打开"))
    }

    pub fn sign_out_about(names: &[String]) -> String {
        if names.is_empty() {
            return "登出后，应用要重新登录才能使用。".into();
        }
        format!("会先断开已接入的应用：{}。之后要重新登录、重新授权才能使用。", names.join("、"))
    }

    pub fn unsure(names: &[String]) -> String {
        format!("Composio 的登录已经失效，没能确认断开 {}。请到 Composio 的网站上检查并断开。", names.join("、"))
    }

    pub fn forget_about(names: &[String]) -> String {
        format!("可以只在这台电脑登出。{}在 Composio 那边仍然保持授权，要到 Composio 的网站上断开。", names.join("、"))
    }
}

/// What names Composio among the rows. No plug-in's id has a space.
const COMPOSIO: &str = " composio";

/// Relationship: one that leads to several.
const COMPOSIO_ICON: RowIcon = RowIcon::Tile('\u{F003}');

/// A step under way, and the one a failure is said of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Install,
    SignIn,
    Join,
    Part,
    SignOut,
}

impl Step {
    fn line(self) -> &'static str {
        match self {
            Step::Install => text::INSTALLING,
            Step::SignIn => text::SIGNING_IN,
            Step::Join => text::JOINING,
            Step::Part => text::PARTING,
            Step::SignOut => text::SIGNING_OUT,
        }
    }

    /// What the person is told when it came to nothing; nothing after their own 取消.
    fn failed(self, why: Why) -> Option<String> {
        let step = match self {
            Step::Install => "没有装好插件",
            Step::SignIn => "没有完成登录",
            Step::Join => "没有完成接入",
            Step::Part => "没有断开",
            Step::SignOut => "没有登出",
        };
        let why = match why {
            Why::Offline => "连接不到 Composio，请检查网络后再试。",
            Why::Site => "Composio 暂时无法完成这一步，请稍后再试。",
            Why::Busy => "Composio 请求太多或本月用量已满，请稍后再试。",
            Why::Out => "Composio 的登录已失效，请重新登录。",
            Why::Denied => "网页上没有同意授权。",
            Why::Expired => "网页上的步骤没有在时间内完成，请再试一次。",
            Why::Cancelled => return None,
        };
        Some(format!("{step}：{why}"))
    }
}

struct Doing {
    /// The row it is for.
    of: String,
    step: Step,
    /// The store was asked for the plug-in: until then what it says is of before.
    asked: bool,
    cancel: Arc<Cancel>,
    /// The person goes on there.
    page: Option<Page>,
    no_browser: bool,
}

/// What lies over the page.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Over {
    /// A row's: what stands before 接入 or 登录, or what is connected.
    Row(String),
    SignOut,
    /// Composio could not be told; with the reason.
    Forget(String),
}

/// How it must stand for what was said of it to be true still.
enum Holds {
    SignedIn(bool),
    Connected(String, bool),
}

/// What the last step came to.
struct Said {
    /// The row it was for.
    of: String,
    text: String,
    /// It did what was asked.
    ok: bool,
    /// What the person has to know besides, whole under the rows: a row's line is cut where the row ends.
    more: Option<String>,
    /// None for what does not go out of date.
    holds: Option<Holds>,
}

struct Live {
    apps: Apps,
    doing: Option<Doing>,
    /// Counts what was begun: news of an earlier one is dropped.
    turn: u32,
    said: Option<Said>,
    over: Option<Over>,
}

impl Live {
    /// What is still true of what was said last.
    fn said(&self) -> Option<&Said> {
        self.said.as_ref().filter(|s| match &s.holds {
            Some(Holds::SignedIn(is)) => self.apps.signed_in() == *is,
            Some(Holds::Connected(service, is)) => (self.apps.state(service) == AppState::Ready) == *is,
            None => true,
        })
    }
}

enum News {
    Step(Step),
    Page(Page),
    NoBrowser,
    /// False: it is not kept for the next start.
    Joined(bool),
    /// The service.
    Parted(String),
    SignedOut(SignedOut),
    Failed(Step, Why),
    /// A service was lost or found by a plug-in's call.
    Changed,
}

thread_local! {
    static LIVE: RefCell<Option<Live>> = const { RefCell::new(None) };
}

/// How often, and how far apart, a thread tries to tell the window of its news while the window's queue is full.
const TELLS: u32 = 50;
const TELL_AGAIN: Duration = Duration::from_millis(200);

/// What the threads found, for [`arrived`]; `None` for what is of no turn.
static NEWS: Mutex<Vec<(Option<u32>, News)>> = Mutex::new(Vec::new());

pub fn install(apps: Apps) {
    LIVE.with(|l| *l.borrow_mut() = Some(Live { apps, doing: None, turn: 0, said: None, over: None }));
}

pub fn installed() -> bool {
    LIVE.with(|l| l.borrow().is_some())
}

fn with<R>(f: impl FnOnce(&mut Live) -> R) -> Option<R> {
    LIVE.with(|l| l.borrow_mut().as_mut().map(f))
}

/// The window is there: a service lost while the page shows is seen on it.
pub fn start() {
    let waker = super::waker();
    if let Some(apps) = with(|l| l.apps.clone()) {
        apps.on_change(move || tell(&waker, None, News::Changed));
    }
}

fn tell(waker: &Waker, turn: Option<u32>, news: News) {
    NEWS.lock().unwrap_or_else(PoisonError::into_inner).push((turn, news));
    // Called on the window's own thread too, which cannot wait for itself: then the page is drawn again anyway.
    let tells = if turn.is_some() { TELLS } else { 1 };
    let heard = waker.0 == 0
        || (0..tells).any(|n| {
            if n > 0 {
                std::thread::sleep(TELL_AGAIN);
            }
            waker.apps()
        });
    if !heard {
        log("apps: the window was not told of news; it is taken when the page is next entered");
    }
}

/// Runs `work` on a thread of its own; what it tells comes to [`arrived`]. False when there is no thread for it.
fn aside(turn: u32, work: impl FnOnce(&dyn Fn(News)) + Send + 'static) -> bool {
    let waker = super::waker();
    let started = std::thread::Builder::new().name("apps".into()).spawn(move || work(&|news| tell(&waker, Some(turn), news)));
    if let Err(e) = &started {
        log(&format!("apps: its thread did not start ({e})"));
    }
    started.is_ok()
}

/// One of the rows after Composio's: what the store lists, what is installed, or both.
struct Thing {
    id: String,
    name: String,
    line: String,
    picture: Option<Picture>,
    /// As it is once what is missing is installed.
    app: App,
    installed: Option<InstalledNow>,
    /// The version to install first: there is none, or it is of before it was an app.
    missing: Option<Entry>,
}

impl Thing {
    fn keyword(&self) -> Option<&str> {
        self.installed.as_ref().filter(|p| p.opens()).and_then(|p| p.keywords.first()).map(String::as_str)
    }
}

fn things(l: &Live, now: &PluginsNow) -> Vec<Thing> {
    let entries = match &now.index {
        IndexNow::Ready { entries, .. } => entries.as_slice(),
        _ => &[],
    };
    let here = |p: &InstalledNow| {
        Some(Thing { id: p.id.clone(), name: p.name.clone(), line: p.description.clone(), picture: plugins::picture(now, None, &p.id), app: p.app.clone()?, installed: Some(p.clone()), missing: None })
    };
    let listed = entries.iter().filter_map(|e| {
        let p = now.installed.iter().find(|p| p.id == e.id);
        let own = p.and_then(|p| p.app.clone());
        // The store has a version that is of another service or of none: what is shown is what is here, and used.
        if own.as_ref().is_some_and(|own| e.app.as_ref().is_none_or(|listed| listed.service != own.service)) {
            return here(p?);
        }
        Some(Thing {
            id: e.id.clone(),
            name: e.name.clone(),
            line: plugins::summary(e).to_string(),
            picture: plugins::picture(now, Some(e), &e.id),
            missing: own.is_none().then(|| e.clone()),
            app: own.or_else(|| e.app.clone())?,
            installed: p.cloned(),
        })
    });
    let others = now.installed.iter().filter(|p| !entries.iter().any(|e| e.id == p.id)).filter_map(here);
    let mut things: Vec<Thing> = listed.chain(others).collect();
    // What is connected can be disconnected, whatever became of its plug-in.
    for service in l.apps.connected() {
        if !things.iter().any(|t| t.app.service == service) {
            let app = App { service: service.clone(), tools: Vec::new() };
            // No plug-in's id has a space.
            things.push(Thing { id: format!("service {service}"), name: service, line: text::NO_PLUGIN.into(), picture: None, app, installed: None, missing: None });
        }
    }
    things
}

fn thing(l: &Live, now: &PluginsNow, id: &str) -> Option<Thing> {
    things(l, now).into_iter().find(|t| t.id == id)
}

/// [`thing`] as the store stands now.
fn thing_now(id: &str) -> Option<(PluginsNow, Thing)> {
    let now = plugins::current()?;
    let t = with(|l| thing(l, &now, id)).flatten()?;
    Some((now, t))
}

/// Everything is there: the plug-in, and the service.
fn joined(l: &Live, t: &Thing) -> bool {
    t.missing.is_none() && l.apps.state(&t.app.service) == AppState::Ready
}

/// Why 接入 cannot be pressed; empty when only something else is under way.
fn hindered(l: &Live, now: &PluginsNow, t: &Thing) -> Option<String> {
    if let Some(e) = &t.missing {
        if !e.runnable() {
            return Some(plugins::cannot(&plugins::standing(now, e)).to_string());
        }
        if !plugins::can_connect(now) {
            return Some(plugins::store_status(now).filter(|(_, warns)| *warns).map(|(text, _)| text).unwrap_or_default());
        }
    }
    (l.doing.is_some() || !l.apps.there()).then(String::new)
}

/// The page is shown: the store's list is fetched if it never was, as on the store's own page.
pub fn enter() {
    arrived();
    with(|l| {
        l.over = None;
        l.said = l.said.take().filter(|s| !s.ok || s.more.is_some());
    });
    let Some(now) = plugins::current().filter(plugins::may_connect) else { return };
    plugins::act(PluginsAct::Look(None));
    if now.index == IndexNow::NotFetched && now.busy.is_none() {
        plugins::act(PluginsAct::Refresh);
    }
}

/// What is asked over the page goes with it.
pub fn leave() {
    with(|l| l.over = None);
}

/// Plug-in `id` asked for the person to be shown where its service is connected.
pub fn show(id: &str) {
    if thing_now(id).is_some() {
        over(Over::Row(id.to_string()));
    }
}

fn over(what: Over) {
    if with(|l| l.over = Some(what)).is_some() {
        super::focus_on(ids::CLOSE);
    }
}

/// The store's state changed: the plug-in that is waited for may be there.
pub fn plugins_changed() {
    if with(|l| l.doing.as_ref().is_some_and(|d| d.step == Step::Install && d.asked)) == Some(true) {
        installed_or_not();
    }
}

/// What the page and its waiting card show.
pub fn drawn(now: Option<&PluginsNow>) -> plugins::Drawn {
    with(|l| {
        let mut items = Vec::new();
        waiting(l, now, &mut items);
        items.push(kit::note(text::ABOUT));
        let things = now.map(|now| things(l, now)).unwrap_or_default();
        let mut rows = vec![composio_row(l)];
        if let Some(now) = now {
            rows.extend(things.iter().map(|t| row(l, now, t)));
        }
        items.push(Item::Shelf { id: ids::LIST, rows, empty: Vec::new() });
        if let Some(said) = l.said() {
            // What it is of is not listed any more.
            if said.of != COMPOSIO && !things.iter().any(|t| t.id == said.of) {
                items.push(if said.ok { kit::note(&said.text) } else { kit::warn(&said.text) });
            }
            items.extend(said.more.as_deref().map(kit::warn));
        }
        if let Some(now) = now {
            under(now, things.is_empty(), &mut items);
        }
        plugins::Drawn { items, sheet: now.and_then(|now| sheet(l, now)), ..plugins::Drawn::default() }
    })
    .unwrap_or_default()
}

/// Why there are no apps, or not all, and what may put that right.
fn under(now: &PluginsNow, none: bool, items: &mut Vec<Item>) {
    if let Some((said, warns)) = plugins::store_status(now) {
        items.push(if warns { kit::warn(&said) } else { kit::note(&said) });
        if warns && plugins::can_connect(now) {
            items.push(kit::buttons([kit::button(ids::REFRESH, store::RETRY)]));
        }
    } else if none {
        items.push(kit::note(text::NONE_YET));
    }
}

/// While the person goes on in the browser: what to do there.
fn waiting(l: &Live, now: Option<&PluginsNow>, items: &mut Vec<Item>) {
    let Some((d, page)) = l.doing.as_ref().and_then(|d| Some((d, d.page.as_ref()?))) else { return };
    let project = l.apps.project();
    let what = if d.step == Step::SignIn {
        text::sign_in_there(project.as_deref())
    } else {
        text::allow_there(&now.and_then(|n| thing(l, n, &d.of)).map_or_else(|| d.of.clone(), |t| t.name))
    };
    items.extend([kit::heading(text::IN_BROWSER), kit::text(&what)]);
    let code = page.code.as_deref().map(text::code).unwrap_or_default();
    items.push(kit::note(&format!("{code}{}", text::COMES_BACK)));
    if d.no_browser {
        items.push(kit::warn(text::NO_BROWSER));
    }
    items.push(kit::buttons([kit::button(ids::PAGE_AGAIN, text::PAGE_AGAIN), kit::button(ids::CANCEL, text::CANCEL)]));
    items.push(Item::Gap);
}

/// What a row says while something is done with it, or of what came of it.
fn said_of(l: &Live, of: &str) -> Option<(String, Tone)> {
    if let Some(d) = l.doing.as_ref().filter(|d| d.of == of) {
        return Some((d.step.line().to_string(), Tone::Secondary));
    }
    l.said().filter(|s| s.of == of).map(|s| (s.text.clone(), if s.ok { Tone::Text } else { Tone::Warning }))
}

fn composio_row(l: &Live) -> Ware {
    let signed_in = l.apps.signed_in();
    let (line, tone) = said_of(l, COMPOSIO).unwrap_or_else(|| (text::COMPOSIO_LINE.to_string(), Tone::Secondary));
    let end = if l.doing.as_ref().is_some_and(|d| d.of == COMPOSIO) {
        Act { label: text::DOING.into(), ..Act::default() }
    } else if signed_in {
        Act { label: text::SIGNED_IN.into(), strong: false, enabled: true, sign: None }
    } else {
        Act { label: text::SIGN_IN.into(), strong: false, enabled: l.doing.is_none() && l.apps.there(), sign: None }
    };
    Ware { key: COMPOSIO.into(), picture: None, icon: Some(COMPOSIO_ICON), name: text::COMPOSIO.into(), line, tone, end: Some(end) }
}

fn row(l: &Live, now: &PluginsNow, t: &Thing) -> Ware {
    let joined = joined(l, t);
    let hindered = hindered(l, now, t);
    let (line, tone) = said_of(l, &t.id).unwrap_or_else(|| match &hindered {
        _ if joined && t.installed.is_some() => (text::joined(t.keyword()), Tone::Secondary),
        Some(why) if !why.is_empty() => (why.clone(), Tone::Warning),
        _ => (t.line.clone(), Tone::Secondary),
    });
    let end = if l.doing.as_ref().is_some_and(|d| d.of == t.id) {
        Act { label: text::DOING.into(), ..Act::default() }
    } else if joined {
        Act { label: text::JOINED.into(), strong: false, enabled: true, sign: None }
    } else {
        Act { label: text::JOIN.into(), strong: true, enabled: hindered.is_none(), sign: None }
    };
    Ware { key: t.id.clone(), picture: t.picture.clone(), icon: None, name: t.name.clone(), line, tone, end: Some(end) }
}

/// What the person knows `services` as: the plug-in, the one that is here before one only listed, and the service, which is
/// what Composio's own page calls it.
fn names(l: &Live, now: &PluginsNow, services: Vec<String>) -> Vec<String> {
    let things = things(l, now);
    let name = |service: String| {
        let mut of_it = things.iter().filter(|t| t.app.service == service);
        let first = of_it.clone().next();
        match of_it.find(|t| t.installed.is_some()).or(first) {
            Some(t) if !t.name.eq_ignore_ascii_case(&service) => format!("{}（{service}）", t.name),
            _ => service,
        }
    };
    services.into_iter().map(name).collect()
}

fn sheet(l: &Live, now: &PluginsNow) -> Option<Sheet> {
    let ask = |picture: Option<Picture>, title: String, note: String, texts: Vec<Item>, buttons: Vec<kit::Button>| Some(Sheet::Ask { picture, icon: None, title, note, texts, buttons });
    let of_composio = |title: String, note: String, texts: Vec<Item>, buttons: Vec<kit::Button>| Some(Sheet::Ask { picture: None, icon: Some(COMPOSIO_ICON), title, note, texts, buttons });
    let free = l.doing.is_none();
    let cancel = kit::button(ids::CLOSE, text::CANCEL);
    let close = kit::button(ids::CLOSE, text::CLOSE);
    match l.over.as_ref()? {
        Over::SignOut => of_composio("登出 Composio？".into(), String::new(), vec![kit::text(&text::sign_out_about(&names(l, now, l.apps.connected())))], vec![cancel, kit::strong_if(ids::CONFIRM_SIGN_OUT, text::CONFIRM_SIGN_OUT, free)]),
        Over::Forget(why) => of_composio("没有完全登出".into(), String::new(), vec![kit::warn(why), kit::text(&text::forget_about(&names(l, now, l.apps.connected())))], vec![cancel, kit::strong_if(ids::FORGET, text::FORGET, free)]),
        Over::Row(id) if id == COMPOSIO => {
            if l.apps.signed_in() {
                let note = text::signed_in(l.apps.project().as_deref());
                return of_composio(text::COMPOSIO.into(), note, vec![kit::text(text::COMPOSIO_LINE)], vec![kit::button_if(ids::SIGN_OUT, text::SIGN_OUT, free), close]);
            }
            of_composio("登录 Composio？".into(), String::new(), vec![kit::text(text::SIGN_IN_ABOUT)], vec![cancel, kit::strong_if(ids::SIGN_IN, text::SIGN_IN, free && l.apps.there())])
        }
        Over::Row(id) => {
            let t = thing(l, now, id)?;
            let connected = l.apps.state(&t.app.service) == AppState::Ready;
            if joined(l, &t) {
                let mut buttons = vec![kit::button_if(ids::PART, text::PART, free), close];
                if t.keyword().is_some() {
                    buttons.push(kit::strong_if(ids::OPEN, store::OPEN, true));
                }
                return ask(t.picture.clone(), t.name.clone(), text::joined(t.keyword()), vec![kit::text(&t.line), kit::note(text::PART_ABOUT)], buttons);
            }
            let steps = [(t.missing.is_some(), "安装插件"), (!l.apps.signed_in(), "打开浏览器登录 Composio"), (!connected, "在网页上同意授权")];
            let steps: Vec<&str> = steps.into_iter().filter(|(due, _)| *due).map(|(_, step)| step).collect();
            let mut texts = vec![kit::text(&t.line), kit::text(&text::steps(&steps))];
            if !connected {
                texts.extend([kit::note(text::SCOPE), kit::note(text::KEPT_THERE)]);
            }
            if let Some(e) = &t.missing {
                texts.extend(e.background.then(|| kit::text(store::BACKGROUND)));
                texts.extend([kit::note(store::TRUST), kit::note(store::SOURCE)]);
            }
            let hindered = hindered(l, now, &t);
            texts.extend(hindered.iter().map(|why| kit::warn(why)));
            let part = connected.then(|| kit::button_if(ids::PART, text::PART, free));
            ask(t.picture.clone(), text::ask(&t.name), String::new(), texts, part.into_iter().chain([cancel, kit::strong_if(ids::JOIN, text::JOIN, hindered.is_none())]).collect())
        }
    }
}

/// What the person did on the page: whether it was the page's, and where it leads when it is off it.
pub fn event(event: &Event) -> (bool, Option<Way>) {
    match event {
        Event::Escape(SHEET) | Event::Click(ids::CLOSE) => {
            with(|l| l.over = None);
        }
        Event::Select(ids::LIST, row) | Event::Press(ids::LIST, row) => {
            let id = match row.checked_sub(1) {
                None => Some(COMPOSIO.to_string()),
                Some(at) => plugins::current().and_then(|now| with(|l| things(l, &now)).into_iter().flatten().nth(at)).map(|t| t.id),
            };
            // The page says already how that one goes.
            if let Some(id) = id.filter(|id| with(|l| l.doing.as_ref().is_some_and(|d| &d.of == id)) == Some(false)) {
                over(Over::Row(id));
            }
        }
        Event::Click(ids::REFRESH) => {
            if plugins::current().is_some_and(|now| plugins::can_connect(&now)) {
                plugins::act(PluginsAct::Refresh);
            }
        }
        Event::Click(ids::PAGE_AGAIN) => {
            let page = with(|l| {
                let d = l.doing.as_mut()?;
                d.no_browser = false;
                Some((l.turn, d.page.clone()?))
            });
            if let Some((turn, page)) = page.flatten() {
                browse(turn, page);
            }
        }
        Event::Click(ids::CANCEL) => {
            with(|l| {
                // It may have come about just before this press was heard.
                if let Some(d) = l.doing.take() {
                    d.cancel.cancel();
                    l.turn += 1;
                }
            });
        }
        Event::Click(ids::SIGN_OUT) => over(Over::SignOut),
        Event::Click(ids::CONFIRM_SIGN_OUT) => sign_out(),
        Event::Click(ids::FORGET) => {
            with(|l| {
                l.over = None;
                let gone = l.apps.forget();
                l.said = Some(signed_out(gone, &[]));
            });
        }
        Event::Click(ids::SIGN_IN | ids::JOIN) => join(),
        Event::Click(ids::PART) => part(),
        Event::Click(ids::OPEN) => {
            let id = with(|l| l.over.take()).flatten();
            return (true, id.and_then(|o| if let Over::Row(id) = o { Some(Way::Open(id)) } else { None }));
        }
        _ => return (false, None),
    }
    (true, None)
}

/// Begins `step` for row `of`; the turn it is, unless something is under way.
fn begin(l: &mut Live, of: &str, step: Step) -> Option<(u32, Arc<Cancel>)> {
    if l.doing.is_some() {
        return None;
    }
    let cancel = Arc::new(Cancel::default());
    l.turn += 1;
    (l.said, l.over) = (None, None);
    l.doing = Some(Doing { of: of.to_string(), step, asked: false, cancel: cancel.clone(), page: None, no_browser: false });
    Some((l.turn, cancel))
}

/// Ends what is under way; `why` it came to nothing, unless the person ended it.
fn fail(l: &mut Live, why: Option<String>) {
    if let Some(d) = l.doing.take() {
        l.said = why.map(|text| Said { of: d.of, text, ok: false, more: None, holds: None });
    }
}

fn done(l: &mut Live, text: String, more: Option<&str>, holds: Holds) {
    if let Some(d) = l.doing.take() {
        l.said = Some(Said { of: d.of, text, ok: true, more: more.map(str::to_string), holds: Some(holds) });
    }
}

fn signed_out(forgotten: bool, unsure: &[String]) -> Said {
    let text = if forgotten { text::SIGNED_OUT } else { text::NOT_FORGOTTEN }.to_string();
    let more = (!unsure.is_empty()).then(|| text::unsure(unsure));
    Said { of: COMPOSIO.into(), text, ok: forgotten, more, holds: Some(Holds::SignedIn(false)) }
}

/// 接入 or 登录 on what lies over the page: what is missing, in turn.
fn join() {
    let Some(Over::Row(id)) = with(|l| l.over.clone()).flatten() else { return };
    if id == COMPOSIO {
        if with(|l| begin(l, &id, Step::SignIn)).flatten().is_some() {
            go_on(None);
        }
        return;
    }
    let Some((now, t)) = thing_now(&id) else { return };
    if with(|l| hindered(l, &now, &t).is_none() && begin(l, &id, Step::Install).is_some()) != Some(true) {
        return;
    }
    if let Some(e) = t.missing {
        plugins::act(PluginsAct::Install { id: e.id, version: e.version });
    }
    with(|l| l.doing.as_mut().map(|d| d.asked = true));
    installed_or_not();
}

/// On with the service once the plug-in is there; or it is said why it is not.
fn installed_or_not() {
    let Some(id) = with(|l| l.doing.as_ref().map(|d| d.of.clone())).flatten() else { return };
    let Some(now) = plugins::current() else { return };
    if now.busy_plugin.as_ref() == Some(&id) {
        return;
    }
    match with(|l| thing(l, &now, &id)).flatten() {
        Some(t) if t.missing.is_none() => {
            // Turned off, it would be connected and not come up.
            if t.installed.as_ref().is_some_and(|p| p.enabled == Some(false)) {
                // The store tells of this change too, which is not what is waited for.
                with(|l| l.doing.as_mut().map(|d| d.asked = false));
                plugins::act(PluginsAct::Enable(id, true));
            }
            go_on(Some(t.app));
        }
        _ => {
            let why = now.outcome.filter(|o| !o.ok).map_or_else(|| text::NOT_INSTALLED.to_string(), |o| o.text);
            with(|l| fail(l, Some(why)));
        }
    }
}

/// Signs in to Composio if need be, and connects `app`'s service.
fn go_on(app: Option<App>) {
    let ready = with(|l| {
        let d = l.doing.as_mut()?;
        d.step = if l.apps.signed_in() { Step::Join } else { Step::SignIn };
        Some((l.turn, d.cancel.clone(), l.apps.clone()))
    });
    let Some((turn, cancel, apps)) = ready.flatten() else { return };
    let started = aside(turn, move |tell| {
        let show = |page: Page| tell(News::Page(page));
        let mut kept = true;
        // A sign-in that Composio has ended meanwhile is found out only now: the person signs in once more.
        for last in [false, true] {
            if !apps.signed_in() {
                tell(News::Step(Step::SignIn));
                match apps.sign_in(&show, &cancel) {
                    Ok(saved) => kept = saved,
                    Err(why) => return tell(News::Failed(Step::SignIn, why)),
                }
            }
            let Some(app) = &app else { break };
            tell(News::Step(Step::Join));
            match apps.connect(app, &show, &cancel) {
                // One file has both.
                Ok(saved) => {
                    kept = saved;
                    break;
                }
                Err(Why::Out) if !last => {}
                Err(why) => return tell(News::Failed(Step::Join, why)),
            }
        }
        tell(News::Joined(kept));
    });
    if !started {
        with(|l| fail(l, Step::Join.failed(Why::Site)));
    }
}

fn part() {
    let Some(Over::Row(id)) = with(|l| l.over.clone()).flatten() else { return };
    let Some((_, t)) = thing_now(&id) else { return };
    let Some((turn, apps)) = with(|l| begin(l, &id, Step::Part).map(|(turn, _)| (turn, l.apps.clone()))).flatten() else { return };
    let started = aside(turn, move |tell| match apps.disconnect(&t.app.service) {
        Ok(()) => tell(News::Parted(t.app.service)),
        Err(why) => tell(News::Failed(Step::Part, why)),
    });
    if !started {
        with(|l| fail(l, Step::Part.failed(Why::Site)));
    }
}

fn sign_out() {
    let Some((turn, apps)) = with(|l| begin(l, COMPOSIO, Step::SignOut).map(|(turn, _)| (turn, l.apps.clone()))).flatten() else { return };
    let started = aside(turn, move |tell| match apps.sign_out() {
        Ok(left) => tell(News::SignedOut(left)),
        Err(why) => tell(News::Failed(Step::SignOut, why)),
    });
    if !started {
        with(|l| fail(l, Step::SignOut.failed(Why::Site)));
    }
}

/// Opens the page in the person's browser.
fn browse(turn: u32, page: Page) {
    let started = aside(turn, move |tell| {
        if !matches!(open_address("apps", &page.url), Outcome::Done) {
            tell(News::NoBrowser);
        }
    });
    if !started {
        with(|l| l.doing.as_mut().map(|d| d.no_browser = true));
    }
}

/// The threads found something. True when the page has something else to show.
pub fn arrived() -> bool {
    let news = std::mem::take(&mut *NEWS.lock().unwrap_or_else(PoisonError::into_inner));
    let any = !news.is_empty();
    let mut pages = Vec::new();
    let mut asks = false;
    let now = plugins::current();
    with(|l| {
        for (turn, news) in news {
            if turn.is_some_and(|turn| turn != l.turn || l.doing.is_none()) {
                continue;
            }
            match news {
                News::Changed => {}
                News::Step(step) => {
                    if let Some(d) = &mut l.doing {
                        (d.step, d.page, d.no_browser) = (step, None, false);
                    }
                }
                News::Page(page) => {
                    pages.push((l.turn, page.clone()));
                    if let Some(d) = &mut l.doing {
                        d.page = Some(page);
                    }
                }
                News::NoBrowser => {
                    if let Some(d) = &mut l.doing {
                        d.no_browser = true;
                    }
                }
                News::Joined(kept) => {
                    let t = l.doing.as_ref().and_then(|d| thing(l, now.as_ref()?, &d.of));
                    let holds = t.as_ref().map_or(Holds::SignedIn(true), |t| Holds::Connected(t.app.service.clone(), true));
                    let line = t.map_or_else(|| format!("{}。", text::SIGNED_IN), |t| format!("{}。", text::joined(t.keyword())));
                    done(l, line, (!kept).then_some(text::NOT_KEPT), holds);
                }
                News::Parted(service) => done(l, text::PARTED.into(), None, Holds::Connected(service, false)),
                News::SignedOut(left) => {
                    let unsure = now.as_ref().map_or_else(|| left.unsure.clone(), |now| names(l, now, left.unsure.clone()));
                    l.doing = None;
                    l.said = Some(signed_out(left.forgotten, &unsure));
                }
                News::Failed(step, why) => {
                    let said = step.failed(why);
                    if step == Step::SignOut {
                        l.over = said.clone().map(Over::Forget);
                        asks = true;
                    }
                    fail(l, said);
                }
            }
        }
    });
    if asks {
        super::focus_on(ids::CLOSE);
    }
    for (turn, page) in pages {
        browse(turn, page);
    }
    any
}

#[cfg(test)]
mod tests;
