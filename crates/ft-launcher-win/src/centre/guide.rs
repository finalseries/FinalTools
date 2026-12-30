//! 快速设置: the few things to set once, each with how it stands and what to press, all on one page. The installer's last
//! step has the same ones (`installer/FinalTools.iss`); here they can be looked at again at any time. Nothing on it has
//! to be set, and nothing is set by it alone: every button leads to the page, the Windows setting or the store that
//! does it.
//!
//! While the page shows, the app is asked to look again every [`EVERY_MS`]: a combination another program let go of and
//! a default chosen in Windows appear without a click.

use ft_common::lang::Text;
use ft_common::{tr, trf};
use ft_plugin_core::protocol::Level;
use ft_prefs_core::table::{Status, Why};

use super::hotkeys::{self, HotkeysNow, ID_TAKE_BACK};
use super::kit::{self, Event, Group, Id, Item, Says, Set, Setting};
use super::plugins::{self, PluginsAct, PluginsNow};
use super::screenshot::{self, View};
use super::PageId;
use crate::snip;

pub const EVERY_MS: u32 = 2000;

const ID_SUMMON: Id = 8500;
const ID_CAPTURE: Id = 8501;
const ID_DEFAULT: Id = 8502;
const ID_STORE: Id = 8503;
const ID_LEFT: Id = 8504;
const ID_PLUGIN: Id = 8510;

/// The plug-ins offered here and in the installer, which names them the same: the store's id, the name, what it does.
pub const PLUGINS: [(&str, Text, Text); 5] = [
    ("volume", Text::new("音量", "Volume"), Text::new("分别调整播放设备和每个应用的音量", "Adjust the volume of playback devices and individual apps")),
    ("display", Text::new("显示器亮度", "Display Brightness"), Text::new("调整显示器的亮度、刷新率和 HDR", "Adjust the brightness, refresh rate, and HDR of your displays")),
    ("localsend", Text::new("LocalSend 互传", "LocalSend Transfer"), Text::new("和同一个局域网里的手机、平板、电脑互传文件", "Send files to and receive files from phones, tablets, and computers on the same local network")),
    ("tinyimg", Text::same("TinyImg"), Text::new("在本机压缩图片，不上传", "Compress images on this PC, without uploading them")),
    (
        "imagegen",
        Text::new("AI 生图", "AI Images"),
        Text::new("用文字生成图片，需要 ChatGPT 账号或 OpenAI API 密钥，提示词会发送给 OpenAI", "Create images from text. Requires a ChatGPT account or an OpenAI API key; prompts are sent to OpenAI"),
    ),
];

/// How many of them, from the first on, are chosen at a first install.
pub const CHOSEN: usize = 4;
/// How many of them, from the first on, a first install pins. One that is not there has its place kept
/// ([`crate::app::plugins::Plugins::pins`]).
pub const PINNED: usize = 3;

pub mod text {
    use ft_common::lang::Text;
    use ft_common::trf;

    pub const TITLE: Text = Text::new("快速设置", "Quick Setup");
    pub const NOTE: Text = Text::new("每一项都可以不设；状态会自动更新。", "You can leave any of them for later. Their status updates automatically.");
    pub const LAUNCHER: Text = Text::new("输入窗", "Launcher");
    pub const SCREENSHOT: Text = Text::new("截图", "Screenshots");
    pub const DEFAULT: Text = Text::new("Windows 默认截图程序", "Default screenshot app");
    pub const PLUGINS: Text = Text::new("推荐扩展", "Recommended extensions");
    pub const CHOOSE: Text = Text::new("在 Windows 设置中选择…", "Choose in Windows Settings…");
    pub const STORE: Text = Text::new("打开扩展商店", "Open Extension Store");
    pub const DEFAULT_NO: Text = Text::new("现在由其他程序截图。设好后，系统的截图按键和按钮会打开 FinalTools。", "Another app is the default. If you choose FinalTools, the Windows screenshot keys and buttons open it.");
    pub const NOT_REGISTERED: Text = Text::new("这份 FinalTools 不是用安装程序安装的，Windows 的列表里没有它。", "This copy of FinalTools wasn’t installed with the installer, so it isn’t in the Windows list.");
    pub const SHOT_OFF: Text = Text::new("截图与贴图已停用，启用后才有截图快捷键。", "Screenshots & Pins is turned off. Turn it on to use the screenshot shortcut.");
    pub const OFF: Text = Text::new("已停用", "Off");
    pub const NOT_SET: Text = Text::new("未设置", "Not set");
    pub const BROKEN: Text = Text::new("不可用", "Not working");
    pub const ALL_SET: Text = Text::new("全部设好了", "Everything is set up");
    pub fn open(n: usize) -> String {
        trf!(zh: ("还有 {n} 项可以设置"), en: ("{} left to set up", ft_common::lang::count(n, "item", "items")))
    }
}

/// How one thing stands: what is at its row's end, and what is said of it.
#[derive(Clone, Debug, PartialEq, Eq)]
enum State {
    Set(String, String),
    /// Not set, which is as good a choice.
    Open(&'static str, &'static str),
    /// Set, and it does not work.
    Broken(String),
}

impl State {
    /// A row that leads to where it is set.
    fn row(&self, id: Id, title: &str) -> Setting {
        match self {
            State::Set(value, detail) => kit::row(id, title, kit::link(value)).detail(detail),
            State::Open(value, detail) => kit::row(id, title, kit::link(value)).detail(detail),
            State::Broken(why) => kit::row(id, title, Set::Link(text::BROKEN.to_string(), Level::Error)).warns(why),
        }
    }
}

fn summon(now: &HotkeysNow) -> State {
    let name = crate::hotkeys::text(now.summon.stored);
    match now.summon.status {
        Status::Registered(_) | Status::Yielded => State::Set(name, String::new()),
        Status::Unavailable(_) if now.taking => {
            let said = hotkeys::text::taken_back(&name);
            State::Set(name, said)
        }
        Status::Unavailable(why) => State::Broken(hotkeys::text::unavailable(&name, why)),
    }
}

fn capture(view: &View) -> State {
    if !view.enabled {
        return State::Open(text::OFF.s(), text::SHOT_OFF.s());
    }
    if let Some(why) = &view.suspended {
        return State::Broken(why.clone());
    }
    match view.rows[0] {
        None => State::Open(text::NOT_SET.s(), ""),
        Some(row) => match row.status {
            Status::Registered(_) | Status::Yielded => State::Set(view.names[0].clone(), String::new()),
            Status::Unavailable(Why::Taken) if snip::frees(row.stored, view.standing) => State::Broken(screenshot::held_by_system(&view.names[0])),
            Status::Unavailable(why) => State::Broken(hotkeys::text::unavailable(&view.names[0], why)),
        },
    }
}

fn default(view: &View) -> State {
    match (view.standing.chosen, view.standing.registered) {
        (true, _) => State::Set("FinalTools".to_string(), String::new()),
        (false, true) => State::Open(text::NOT_SET.s(), text::DEFAULT_NO.s()),
        (false, false) => State::Open(text::NOT_SET.s(), text::NOT_REGISTERED.s()),
    }
}

/// Set, it leads to the Windows page as the others lead to theirs; until then a button says that it is there.
fn default_row(state: &State) -> Setting {
    let row = match state {
        State::Open(_, why) => kit::row(ID_DEFAULT, text::DEFAULT.s(), kit::act(text::CHOOSE.s())).detail(why),
        _ => state.row(ID_DEFAULT, text::DEFAULT.s()),
    };
    row.warns(if screenshot::default_failed() { screenshot::default_text::FAILED.s() } else { "" })
}

pub fn plugin_name(id: &str) -> &str {
    PLUGINS.iter().find(|(p, ..)| *p == id).map_or(id, |(_, name, _)| name.s())
}

fn has(now: &PluginsNow, id: &str) -> bool {
    now.installed.iter().any(|p| p.id == id)
}

/// What a click on the page asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GuideSaid {
    Nothing,
    Page(PageId),
    TakeBack,
    /// Done here; the page shows it.
    Done,
}

pub fn said(event: &Event) -> GuideSaid {
    let Event::Click(id) = *event else { return GuideSaid::Nothing };
    match id {
        ID_SUMMON => GuideSaid::Page(PageId::Hotkeys),
        ID_CAPTURE => GuideSaid::Page(PageId::Screenshot),
        ID_STORE => GuideSaid::Page(PageId::PluginStore),
        ID_TAKE_BACK => GuideSaid::TakeBack,
        ID_DEFAULT => {
            screenshot::choose_default();
            GuideSaid::Done
        }
        _ => match id.checked_sub(ID_PLUGIN).and_then(|i| PLUGINS.get(i as usize)) {
            Some((plugin, ..)) => {
                plugins::act(PluginsAct::Want((*plugin).into()));
                GuideSaid::Done
            }
            None => GuideSaid::Nothing,
        },
    }
}

pub fn items(now: Option<&HotkeysNow>, view: Option<&View>, plugins: Option<&PluginsNow>, out: &mut Vec<Item>) {
    let mut open = 0;
    let mut state = |s: State| {
        open += usize::from(!matches!(s, State::Set(..)));
        s
    };
    let mut groups = Vec::new();
    if let Some(now) = now {
        let mut rows = vec![state(summon(now)).row(ID_SUMMON, hotkeys::text::SUMMON.s())];
        if now.take_back || matches!(now.summon.status, Status::Unavailable(Why::Taken | Why::Lost)) {
            let failed = if now.take_back && now.failed { hotkeys::text::TAKE_BACK_FAILED.s() } else { "" };
            let why = hotkeys::refused(ID_TAKE_BACK).unwrap_or_else(|| failed.to_string());
            rows.push(kit::row(ID_TAKE_BACK, hotkeys::text::TAKE_BACK.s(), Set::Switch(now.take_back)).detail(hotkeys::text::TAKE_BACK_NOTE.s()).warns(&why));
        }
        groups.push(kit::group(text::LAUNCHER.s(), rows));
    }
    if let Some(view) = view {
        let rows = [state(capture(view)).row(ID_CAPTURE, screenshot::label(0)), default_row(&state(default(view)))];
        let how = if view.standing.registered && !view.standing.chosen { screenshot::default_text::HOW.s() } else { "" };
        groups.push(kit::noted(kit::group(text::SCREENSHOT.s(), rows), how));
    }
    if let Some(now) = plugins {
        groups.push(offered(now));
    }
    let left = if open == 0 { text::ALL_SET.to_string() } else { text::open(open) };
    groups.insert(0, kit::group("", [kit::row(ID_LEFT, &left, kit::info("")).detail(text::NOTE.s())]));
    out.extend(groups.into_iter().map(Item::Group));
}

/// The plug-ins, and once for all of them why none can be installed.
fn offered(now: &PluginsNow) -> Group {
    let why = if now.store_allowed { now.offline.as_deref() } else { Some(ft_plugin_store::text::STORE_OFF.s()) };
    let rows = PLUGINS.iter().enumerate().map(|(i, (id, name, what))| {
        let set = if has(now, id) {
            kit::info(ft_plugin_store::text::INSTALLED_MARK.s())
        } else if now.wanted.iter().any(|w| w == id) || now.getting(id).is_some() {
            Set::Button { label: tr!("正在安装…", "Installing…").to_string(), danger: false, busy: true }
        } else {
            kit::act(ft_plugin_store::text::INSTALL.s())
        };
        let can = why.is_none() || !matches!(set, Set::Button { busy: false, .. });
        kit::row(ID_PLUGIN + i as Id, name.s(), set).detail(&trf!("{what}。", "{what}.")).enabled(can)
    });
    let mut group = kit::group(text::PLUGINS.s(), rows);
    group.rows.push(kit::row(ID_STORE, text::STORE.s(), kit::link("")));
    let failed = !now.alerts.is_empty() || now.outcomes.iter().any(|o| !o.ok);
    let line = why.map_or_else(|| now.line(), str::to_string);
    if why.is_some() || failed { Group { warns: line, ..group } } else { kit::noted(group, &line) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::snip::Standing;
    use ft_common::summon::Hotkey;
    use ft_prefs_core::table::{HotkeyId, Row};
    use ft_shot_core::settings::{Context, Settings};

    fn row(status: Status) -> Row {
        Row { stored: Hotkey::DEFAULT, status }
    }

    fn held() -> Status {
        Status::Registered(HotkeyId::from_message(1).unwrap())
    }

    fn hot(status: Status, taking: bool) -> HotkeysNow {
        HotkeysNow { take_back: taking, taking, ..HotkeysNow::plain(row(status), row(held())) }
    }

    fn view(chosen: bool, status: Option<Status>) -> View {
        View {
            values: Settings::defaults(&Context { pictures: "", videos: "", installed: &|_| true }),
            names: std::array::from_fn(|_| "Ctrl+1".to_string()),
            enabled: true,
            rows: std::array::from_fn(|i| status.filter(|_| i == 0).map(row)),
            standing: Standing { registered: true, chosen },
            suspended: None,
        }
    }

    fn shown(now: &HotkeysNow, view: &View) -> Vec<Item> {
        let mut out = Vec::new();
        items(Some(now), Some(view), None, &mut out);
        out
    }

    fn row_of(out: &[Item], id: Id) -> Option<Setting> {
        out.iter().filter_map(|i| if let Item::Group(g) = i { Some(&g.rows) } else { None }).flatten().find(|r| r.id == id).cloned()
    }

    #[test]
    fn the_page_counts_what_is_not_set_and_says_how_each_stands() {
        let all = shown(&hot(held(), false), &view(true, Some(held())));
        let link = |value: &str| kit::link(value);
        assert_eq!(row_of(&all, ID_LEFT).unwrap().title, text::ALL_SET.s());
        assert_eq!(row_of(&all, ID_SUMMON).unwrap().set, link(&crate::hotkeys::text(Hotkey::DEFAULT)));
        assert_eq!(row_of(&all, ID_CAPTURE).unwrap().set, link("Ctrl+1"));
        assert_eq!(row_of(&all, ID_DEFAULT).unwrap().set, link("FinalTools"));
        assert_eq!(row_of(&all, ID_TAKE_BACK), None, "nothing to take back");

        let none = shown(&hot(Status::Unavailable(Why::Taken), false), &view(false, None));
        assert_eq!(row_of(&none, ID_LEFT).unwrap().title, text::open(3));
        assert_eq!(row_of(&none, ID_TAKE_BACK).unwrap().set, Set::Switch(false));
        let summon_row = row_of(&none, ID_SUMMON).unwrap();
        assert_eq!(summon_row.set, Set::Link(text::BROKEN.to_string(), Level::Error));
        assert!(!summon_row.warns.is_empty(), "never by the colour alone");
        assert_eq!(row_of(&none, ID_CAPTURE).unwrap().set, link(text::NOT_SET.s()));
        let default_row = row_of(&none, ID_DEFAULT).unwrap();
        assert_eq!((default_row.detail.as_str(), default_row.set), (text::DEFAULT_NO.s(), kit::act(text::CHOOSE.s())));

        // Taken back counts as set.
        assert!(matches!(summon(&hot(Status::Unavailable(Why::Taken), true)), State::Set(..)));
        assert!(matches!(capture(&view(true, Some(Status::Unavailable(Why::Taken)))), State::Broken(_)));
        assert!(matches!(capture(&View { enabled: false, ..view(true, None) }), State::Open(..)));
    }

    #[test]
    fn a_refused_switch_says_so_on_its_row_here_too() {
        hotkeys::refuse(Some((ID_TAKE_BACK, "x".into())));
        let out = shown(&hot(Status::Unavailable(Why::Taken), false), &view(true, None));
        hotkeys::refuse(None);
        assert_eq!(row_of(&out, ID_TAKE_BACK).unwrap().warns, "x");
    }

    /// Each is there to install, on its way or there; why none can be is said once, for all of them.
    #[test]
    fn a_plugin_shows_how_far_it_is_and_why_none_comes_is_said_once() {
        use plugins::tests::{installed_now, now};
        let page = |now: &PluginsNow| {
            let mut out = Vec::new();
            items(None, None, Some(now), &mut out);
            let Some(Item::Group(last)) = out.pop() else { panic!("no group") };
            last
        };
        let some = PluginsNow { installed: vec![installed_now("volume", "1.0.0")], wanted: vec!["display".into()], ..now() };
        let group = page(&some);
        assert_eq!(group.rows[0].set, kit::info(ft_plugin_store::text::INSTALLED_MARK.s()));
        assert!(matches!(group.rows[1].set, Set::Button { busy: true, .. }));
        assert!(group.rows[2].set == kit::act(ft_plugin_store::text::INSTALL.s()) && !group.rows[2].off);
        assert!(group.warns.is_empty());

        let group = page(&PluginsNow { store_allowed: false, ..some });
        assert_eq!(group.warns, ft_plugin_store::text::STORE_OFF.s());
        assert_eq!(group.rows.iter().map(|r| r.off).collect::<Vec<_>>(), [false, false, true, true, true, false], "the store itself can be opened");
        assert!(group.rows.iter().all(|r| r.warns.is_empty()));
    }

    #[test]
    fn its_buttons_lead_to_the_pages() {
        assert_eq!(said(&Event::Click(ID_SUMMON)), GuideSaid::Page(PageId::Hotkeys));
        assert_eq!(said(&Event::Click(ID_CAPTURE)), GuideSaid::Page(PageId::Screenshot));
        assert_eq!(said(&Event::Click(ID_STORE)), GuideSaid::Page(PageId::PluginStore));
        assert_eq!(said(&Event::Click(ID_TAKE_BACK)), GuideSaid::TakeBack);
        assert_eq!(said(&Event::Click(ID_PLUGIN + 9)), GuideSaid::Nothing);
    }

    /// The installer names the same plug-ins in the same order, and chooses as many of them.
    #[test]
    fn the_installer_offers_the_same_plugins() {
        let script = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../installer/FinalTools.iss")).expect("the installer script").replace("\r\n", "\n");
        for (id, name, _) in PLUGINS {
            assert!(script.contains(&format!("'{id}'")) && name.both().iter().all(|n| script.contains(&format!("Name={n}\n"))), "{id}");
        }
        let at = |id: &str| script.find(&format!("'{id}'")).unwrap();
        assert!(PLUGINS.windows(2).all(|two| at(two[0].0) < at(two[1].0)));
        assert!(script.contains(&format!("  PLUGINS = {};", PLUGINS.len())) && script.contains(&format!("PLUGINS_CHOSEN = {CHOSEN};")));
    }
}
