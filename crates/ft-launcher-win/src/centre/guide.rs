//! 快速设置: the few things to set once, each with how it stands and what to press, all on one page. The installer's last
//! step has the same ones (`installer/FinalTools.iss`); here they can be looked at again at any time. Nothing on it has
//! to be set, and nothing is set by it alone: every button leads to the page, the Windows setting or the store that
//! does it.
//!
//! While the page shows, the app is asked to look again every [`EVERY_MS`]: a combination another program let go of and
//! a default chosen in Windows appear without a click.

use ft_common::lang::Text;
use ft_common::{tr, trf};
use ft_prefs_core::table::{Status, Why};

use super::hotkeys::{self, HotkeysNow, ID_TAKE_BACK};
use super::kit::{self, Event, Id, Item};
use super::plugins::{self, PluginsAct, PluginsNow};
use super::screenshot::{self, View};
use super::PageId;
use crate::snip;

pub const EVERY_MS: u32 = 2000;

const ID_SUMMON: Id = 8500;
const ID_CAPTURE: Id = 8501;
const ID_DEFAULT: Id = 8502;
const ID_STORE: Id = 8503;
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
    pub const NOTE: Text = Text::new("常用的几项是否设好，都在这里。每一项都可以不设；状态会自动更新。", "Check that the essentials are set up. You can leave any of them for later, and their status updates automatically.");
    pub const DEFAULT: Text = Text::new("Windows 默认截图程序", "Default screenshot app in Windows");
    pub const PLUGINS: Text = Text::new("推荐扩展", "Recommended extensions");
    pub const CHANGE: Text = Text::new("更改快捷键…", "Change Shortcut…");
    pub const CHOOSE: Text = Text::new("在 Windows 设置中选择…", "Choose in Windows Settings…");
    pub const STORE: Text = Text::new("打开扩展商店", "Open Extension Store");
    pub const DEFAULT_YES: Text = Text::new("已设好：FinalTools。", "FinalTools is the default.");
    pub const DEFAULT_NO: Text = Text::new("未设置：现在由其他程序截图。设好后，系统的截图按键和按钮会打开 FinalTools。", "Another app is the default. If you choose FinalTools, the Windows screenshot keys and buttons open it.");
    pub const NOT_REGISTERED: Text = Text::new("这份 FinalTools 不是用安装程序安装的，Windows 的列表里没有它。", "This copy of FinalTools wasn’t installed with the installer, so it isn’t in the Windows list.");
    pub const SHOT_OFF: Text = Text::new("截图与贴图已停用，启用后才有截图快捷键。", "Screenshots & Pins is turned off. Turn it on to use the screenshot shortcut.");
    pub const NO_CAPTURE: Text = Text::new("未设置：现在没有截图快捷键。", "No screenshot shortcut is set.");
    pub const ALL_SET: Text = Text::new("全部设好了。", "Everything is set up.");
    pub fn set(hotkey: &str) -> String {
        trf!("已设好：{hotkey}。", "Set up: {hotkey}.")
    }
    pub fn open(n: usize) -> String {
        trf!(zh: ("还有 {n} 项可以设置。"), en: ("{} left to set up.", ft_common::lang::count(n, "item", "items")))
    }
}

/// How one thing stands, and the line that says it.
#[derive(Clone, Debug, PartialEq, Eq)]
enum State {
    Set(String),
    /// Not set, which is as good a choice.
    Open(String),
    /// Set, and it does not work.
    Broken(String),
}

impl State {
    fn item(&self) -> Item {
        match self {
            State::Set(t) => kit::text(t),
            State::Open(t) => kit::note(t),
            State::Broken(t) => kit::warn(t),
        }
    }
}

fn summon(now: &HotkeysNow) -> State {
    let name = crate::hotkeys::text(now.summon.stored);
    match now.summon.status {
        Status::Registered(_) | Status::Yielded => State::Set(text::set(&name)),
        Status::Unavailable(_) if now.taking => State::Set(hotkeys::text::taken_back(&name)),
        Status::Unavailable(why) => State::Broken(hotkeys::text::unavailable(&name, why)),
    }
}

fn capture(view: &View) -> State {
    if !view.enabled {
        return State::Open(text::SHOT_OFF.into());
    }
    if let Some(why) = &view.suspended {
        return State::Broken(why.clone());
    }
    match view.rows[0] {
        None => State::Open(text::NO_CAPTURE.into()),
        Some(row) => match row.status {
            Status::Registered(_) | Status::Yielded => State::Set(text::set(&view.names[0])),
            Status::Unavailable(Why::Taken) if snip::frees(row.stored, view.standing) => State::Broken(screenshot::held_by_system(&view.names[0])),
            Status::Unavailable(why) => State::Broken(hotkeys::text::unavailable(&view.names[0], why)),
        },
    }
}

fn default(view: &View) -> State {
    match (view.standing.chosen, view.standing.registered) {
        (true, _) => State::Set(text::DEFAULT_YES.into()),
        (false, true) => State::Open(text::DEFAULT_NO.into()),
        (false, false) => State::Open(text::NOT_REGISTERED.into()),
    }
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

/// `said` is why 抢回 could not be switched.
pub fn items(now: Option<&HotkeysNow>, view: Option<&View>, plugins: Option<&PluginsNow>, said: Option<&str>, out: &mut Vec<Item>) {
    out.push(kit::note(text::NOTE.s()));
    let first = out.len();
    let mut open = 0;
    let mut state = |s: State, out: &mut Vec<Item>| {
        open += usize::from(!matches!(s, State::Set(_)));
        out.push(s.item());
    };
    if let Some(now) = now {
        out.push(kit::heading(hotkeys::text::SUMMON.s()));
        state(summon(now), out);
        if now.take_back || matches!(now.summon.status, Status::Unavailable(Why::Taken | Why::Lost)) {
            out.push(kit::switch(ID_TAKE_BACK, hotkeys::text::TAKE_BACK.s(), now.take_back));
            out.push(kit::warn(said.unwrap_or(if now.take_back && now.failed { hotkeys::text::TAKE_BACK_FAILED.s() } else { "" })));
        }
        out.push(kit::buttons([kit::button(ID_SUMMON, text::CHANGE.s())]));
    }
    if let Some(view) = view {
        out.push(kit::heading(screenshot::label(0)));
        state(capture(view), out);
        out.push(kit::buttons([kit::button(ID_CAPTURE, text::CHANGE.s())]));
        out.push(kit::heading(text::DEFAULT.s()));
        state(default(view), out);
        if screenshot::default_failed() {
            out.push(kit::warn(screenshot::default_text::FAILED.s()));
        } else if view.standing.registered && !view.standing.chosen {
            out.push(kit::note(screenshot::default_text::HOW.s()));
        }
        out.push(kit::buttons([kit::button(ID_DEFAULT, text::CHOOSE.s())]));
    }
    if let Some(now) = plugins {
        out.push(kit::heading(text::PLUGINS.s()));
        for (i, (id, name, what)) in PLUGINS.iter().enumerate() {
            out.push(kit::text(&trf!("{name}：{what}。", "{name}: {what}.")));
            let (label, can) = if has(now, id) {
                (ft_plugin_store::text::INSTALLED_MARK.s(), false)
            } else if now.wanted.iter().any(|w| w == id) || now.getting(id).is_some() {
                (tr!("正在安装…", "Installing…"), false)
            } else {
                (ft_plugin_store::text::INSTALL.s(), now.store_allowed && now.offline.is_none())
            };
            out.push(kit::buttons([kit::button_if(ID_PLUGIN + i as Id, label, can)]));
        }
        let line = now.line();
        let why = if !now.store_allowed { ft_plugin_store::text::STORE_OFF.s() } else { now.offline.as_deref().unwrap_or(&line) };
        out.push(kit::note(why));
        out.push(kit::buttons([kit::button(ID_STORE, text::STORE.s())]));
    }
    out.insert(first, kit::text(&if open == 0 { text::ALL_SET.to_string() } else { text::open(open) }));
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
        items(Some(now), Some(view), None, None, &mut out);
        out
    }

    #[test]
    fn the_page_counts_what_is_not_set_and_says_how_each_stands() {
        let all = shown(&hot(held(), false), &view(true, Some(held())));
        assert_eq!(all[1], kit::text(text::ALL_SET.s()));
        assert!(all.contains(&kit::text(text::DEFAULT_YES.s())) && all.contains(&kit::text("已设好：Ctrl+1。")));
        assert!(!all.iter().any(|i| matches!(i, Item::Switch { .. })), "nothing to take back");

        let none = shown(&hot(Status::Unavailable(Why::Taken), false), &view(false, None));
        assert_eq!(none[1], kit::text(&text::open(3)));
        assert!(none.iter().any(|i| matches!(i, Item::Switch { id: ID_TAKE_BACK, on: false, .. })));
        assert!(none.contains(&kit::note(text::DEFAULT_NO.s())) && none.contains(&kit::note(text::NO_CAPTURE.s())));

        // Taken back counts as set.
        assert!(matches!(summon(&hot(Status::Unavailable(Why::Taken), true)), State::Set(_)));
        assert!(matches!(capture(&view(true, Some(Status::Unavailable(Why::Taken)))), State::Broken(_)));
        assert!(matches!(capture(&View { enabled: false, ..view(true, None) }), State::Open(_)));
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
