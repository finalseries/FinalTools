//! The pages of the centre: which exist, which of its two sides each is on, in what groups and order the column lists
//! them, and what of each the search at the top finds.
//!
//! The two sides, by one question about each thing on a page: does it change *what there is to use* (the commands, their
//! hotkeys, the search engines, the plug-ins)? Then it is managed, in 管理中心. Or *how the program behaves*? Then it is
//! a setting, in 设置.

use ft_common::lang::{self, Lang, Text};
use ft_common::tr;
use ft_common::matcher::Matcher;
use ft_common::name::IndexedName;
use ft_common::text::Query;
use ft_launcher_core::settings::Settings;

use super::{appearance, apps, files, guide, hotkeys, more, quiet, running, shots};

/// A side of the centre. The column shows one at a time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Manage,
    Settings,
}

impl Side {
    pub const ALL: [Side; 2] = [Side::Manage, Side::Settings];

    /// What the chip in the top row says is open.
    pub fn title(self) -> &'static str {
        match self {
            Side::Manage => tr!("管理中心", "Management Center"),
            Side::Settings => tr!("设置", "Settings"),
        }
    }

    /// What the empty box says.
    pub fn search(self) -> &'static str {
        match self {
            Side::Manage => tr!("搜索管理中心", "Search Management Center"),
            Side::Settings => tr!("搜索设置", "Search settings"),
        }
    }

    /// The name of its pages in a search made on the other side.
    pub fn elsewhere(self) -> &'static str {
        match self {
            Side::Manage => tr!("在管理中心中", "In the Management Center"),
            Side::Settings => tr!("在设置中", "In Settings"),
        }
    }

    pub fn other(self) -> Side {
        match self {
            Side::Manage => Side::Settings,
            Side::Settings => Side::Manage,
        }
    }

    pub fn sections(self) -> impl Iterator<Item = Section> {
        Section::ALL.into_iter().filter(move |s| s.side() == self)
    }
}

/// One group of the column.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    /// 扩展: what is added to the program. The code, the files and the docs for authors call one a plug-in.
    Plugins,
    Commands,
    /// The program in the system.
    System,
    /// How each of its functions behaves.
    Functions,
    Upkeep,
}

impl Section {
    /// The column's order, top to bottom.
    pub const ALL: [Section; 5] = [Section::Plugins, Section::Commands, Section::System, Section::Functions, Section::Upkeep];

    pub fn side(self) -> Side {
        match self {
            Section::Commands | Section::Plugins => Side::Manage,
            Section::System | Section::Functions | Section::Upkeep => Side::Settings,
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Section::Commands => tr!("搜索", "Search"),
            Section::Plugins => tr!("扩展", "Extensions"),
            Section::System => tr!("系统", "System"),
            Section::Functions => tr!("功能", "Features"),
            Section::Upkeep => tr!("维护", "Maintenance"),
        }
    }

    /// The group's pages, in order.
    pub fn pages(self) -> &'static [PageId] {
        match self {
            Section::Commands => &[PageId::Commands, PageId::Engines],
            Section::Plugins => &[PageId::PluginStore, PageId::PluginsInstalled, PageId::Apps],
            Section::System => &[PageId::General, PageId::Guide, PageId::Appearance, PageId::Hotkeys, PageId::Quiet],
            Section::Functions => &[PageId::Launcher, PageId::Files, PageId::Shots, PageId::ActionSettings, PageId::Clipboard, PageId::Screenshot],
            Section::Upkeep => &[PageId::Running, PageId::Data, PageId::About],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageId {
    /// 04's own general page (REQ-403): 开机启动 and 托盘图标.
    General,
    Launcher,
    /// 04's 外观 page (REQ-412, REQ-413).
    Appearance,
    /// 04's 快捷键 page (REQ-414 to REQ-416): the two hotkeys that bring a window up.
    Hotkeys,
    /// 04's 免打扰 page (REQ-420 to REQ-422).
    Quiet,
    /// 02's settings (REQ-428, REQ-429), on [`super::more`].
    Clipboard,
    /// 03's search engines (REQ-430), on [`super::more`]. The built-in actions are turned off on [`PageId::Commands`].
    Engines,
    /// How 03 behaves (REQ-430): 带入时限 and 终端, on [`super::more`].
    ActionSettings,
    /// 04's 应用与动作 page (REQ-417 to REQ-419, REQ-424 to REQ-427).
    Commands,
    /// 数据 (REQ-431, REQ-432, REQ-437), on [`super::more`].
    Data,
    /// 关于 (REQ-436), on [`super::more`].
    About,
    /// 扩展 › 服务: the plug-ins that work with a service of the person's, and what they reach it through.
    Apps,
    /// 扩展 › 商店, the page 管理中心 opens on.
    PluginStore,
    /// The store's page of one plug-in, reached from the store or from 我的扩展; no column lists it.
    PluginPage,
    /// 扩展 › 我的扩展: the installed plug-ins.
    PluginsInstalled,
    Screenshot,
    /// 快速设置: what the installer's last step sets, to look at again.
    Guide,
    /// 搜索文件 (14's REQ-1429).
    Files,
    /// 搜索截图与录屏 (REQ-454).
    Shots,
    /// 运行状态 (REQ-461).
    Running,
    /// Who uses the program: reached by the picture at the column's foot, on neither side.
    Account,
}

impl PageId {
    pub fn title(self) -> &'static str {
        match self {
            PageId::General => tr!("常规", "General"),
            PageId::Launcher => tr!("输入窗", "Launcher"),
            PageId::Appearance => tr!("外观", "Appearance"),
            PageId::Hotkeys => tr!("快捷键", "Shortcuts"),
            PageId::Commands => ft_prefs_core::commands::text::TITLE.s(),
            PageId::Quiet => quiet::text::TITLE.s(),
            PageId::Clipboard => tr!("剪贴板历史", "Clipboard History"),
            PageId::Engines => tr!("搜索引擎", "Search Engines"),
            PageId::ActionSettings => tr!("动作", "Actions"),
            PageId::Account => tr!("账号", "Account"),
            PageId::Data => tr!("数据", "Data"),
            PageId::About => tr!("关于", "About"),
            PageId::Screenshot => tr!("截图与贴图", "Screenshots & Pins"),
            PageId::Guide => guide::text::TITLE.s(),
            PageId::Files => files::text::TITLE.s(),
            PageId::Shots => shots::text::TITLE.s(),
            PageId::Running => running::title(),
            PageId::Apps => apps::text::TITLE.s(),
            PageId::PluginStore => ft_plugin_store::text::STORE.s(),
            PageId::PluginPage => ft_plugin_store::text::STORE_TITLE.s(),
            PageId::PluginsInstalled => ft_plugin_store::text::INSTALLED.s(),
        }
    }

    /// The page's icon: a glyph of Segoe MDL2 Assets.
    pub fn glyph(self) -> char {
        match self {
            // Devices, Search, Color, KeyboardClassic, QuietHours.
            PageId::General => '\u{E772}',
            PageId::Launcher => '\u{E721}',
            // CheckList.
            PageId::Guide => '\u{E9D5}',
            // FolderHorizontal.
            PageId::Files => '\u{F12B}',
            // Pictures.
            PageId::Shots => '\u{E8B9}',
            PageId::Appearance => '\u{E790}',
            // Heart.
            PageId::Running => '\u{EB51}',
            PageId::Hotkeys => '\u{E765}',
            PageId::Quiet => '\u{E708}',
            // Save, Info.
            PageId::Data => '\u{E74E}',
            PageId::About => '\u{E946}',
            // AllApps, Globe, LightningBolt, Paste, Crop.
            PageId::Commands => '\u{E71D}',
            PageId::Engines => '\u{E774}',
            PageId::ActionSettings => '\u{E945}',
            // Contact.
            PageId::Account => '\u{E77B}',
            PageId::Clipboard => '\u{E77F}',
            PageId::Screenshot => '\u{E7A8}',
            // Link, Shop, Puzzle.
            PageId::Apps => '\u{E71B}',
            PageId::PluginStore | PageId::PluginPage => '\u{E719}',
            PageId::PluginsInstalled => '\u{EA86}',
        }
    }

    /// What names the page to the window.
    pub fn key(self) -> u32 {
        self as u32
    }

    /// What is set on the page, in the words the page uses: what the search finds it by, besides its title.
    fn words(self) -> Vec<&'static str> {
        match self {
            PageId::General => vec![tr!("开机启动", "Start with Windows"), tr!("托盘图标", "Tray icon"), ft_update_core::text::AUTO_CHECK.s(), ft_update_core::text::INSTALL_ON_EXIT.s(), ft_plugin_store::text::SWITCH.s()],
            PageId::Launcher => super::launcher::LABELS.map(Text::s).to_vec(),
            PageId::Appearance => vec![appearance::text::THEME.s(), appearance::text::ACCENT.s(), appearance::text::CUSTOM.s(), appearance::text::LOOK.s(), appearance::text::PINS.s(), appearance::text::WIDTH.s(), appearance::text::FRAMES.s(), appearance::text::COST.s(), tr!("深色", "Dark"), tr!("浅色", "Light")],
            PageId::Hotkeys => vec![hotkeys::text::SUMMON.s(), hotkeys::text::CLIPBOARD.s(), hotkeys::text::HISTORY_ROW.s(), hotkeys::text::TAKE_BACK.s(), hotkeys::text::WIN_TAP.s(), hotkeys::text::FULLSCREEN_WIN_TAP.s()],
            PageId::Quiet => vec![quiet::text::FULLSCREEN.s(), quiet::text::LIST.s()],
            PageId::Data => {
                use more::text as t;
                // The last four are what a row's button does: they find the page, not a row.
                [t::DIR, t::USAGE, t::CLIPBOARD, t::NOTES, t::SETTINGS_DATA, t::VERBOSE, t::LOG, t::HOLDS, t::EXPORT, t::IMPORT, t::RESTORE, t::BACKUP, t::CLEAR_USAGE, t::CLEAR_CLIPBOARD, t::CLEAR_LOG, t::EXPORT_NOTES].map(Text::s).to_vec()
            }
            PageId::About => vec![more::text::VERSION.s(), ft_update_core::text::CHECK.s(), more::text::LICENCE.s(), more::text::NOTICES.s(), more::text::COPY_DIAGNOSTICS.s(), more::text::OPEN_LOG.s(), more::text::FEEDBACK.s(), more::text::CRASHES.s(), more::text::CRASH_NOTICE.s()],
            PageId::Commands => vec![tr!("绑定快捷键", "Assign a Shortcut"), tr!("别名", "Alias"), tr!("启用或停用", "Turn On or Off"), tr!("固定", "Pin")],
            PageId::Engines => vec![more::text::DEFAULTS.s()],
            PageId::ActionSettings => vec![more::text::BRING_IN.s(), more::text::TERMINAL.s(), more::text::PINNED_BORDER.s()],
            PageId::Account | PageId::PluginPage => vec![],
            PageId::Clipboard => [more::text::RECORD.s(), more::text::TAKE.s()].into_iter().chain(ft_prefs_core::clipfields::ClipField::ALL.iter().map(|f| f.label())).collect(),
            PageId::Screenshot => super::screenshot::words(),
            PageId::Apps => vec![apps::text::JOIN.s(), apps::text::COMPOSIO, apps::text::PART.s()],
            PageId::PluginStore => vec![tr!("安装扩展", "Install Extensions"), ft_plugin_store::text::STORE_TITLE.s()],
            PageId::Guide => vec![hotkeys::text::SUMMON.s(), super::screenshot::label(0), guide::text::DEFAULT.s(), guide::text::PLUGINS.s(), tr!("引导", "Guide")],
            PageId::Files => files::words(),
            PageId::Shots => shots::words(),
            PageId::Running => running::words(),
            PageId::PluginsInstalled => vec![ft_plugin_store::text::CHECK_UPDATES.s(), ft_plugin_store::text::KEYWORDS.s()],
        }
    }

    /// Whether `q` finds the page, and what of it: empty for its title, else the first of its settings that matches. The
    /// words of both languages find it (04's REQ-442); what is said is in the language in use.
    pub(super) fn found(self, q: &Query, m: &mut Matcher) -> Option<&'static str> {
        let mut hit = |name: &str| m.match_name(q, &IndexedName::new(name)).is_some();
        let other = if lang::current() == Lang::Zh { Lang::En } else { Lang::Zh };
        if hit(self.title()) || hit(lang::with(other, || self.title())) {
            return Some("");
        }
        let there = lang::with(other, || self.words());
        self.words().into_iter().zip(there).find(|(here, there)| hit(here) || hit(there)).map(|(here, _)| here)
    }

    /// The side the page is on; none for the account.
    pub fn side(self) -> Option<Side> {
        if self == PageId::PluginPage {
            return Some(Side::Manage);
        }
        Section::ALL.into_iter().find(|s| s.pages().contains(&self)).map(Section::side)
    }

    /// Whether the box in the top row is the page's own, or there is none.
    pub fn is_store(self) -> bool {
        matches!(self, PageId::PluginStore | PageId::PluginPage)
    }

    /// How deep the page lies: 设置 is opened from 管理中心, the account and a plug-in's page from either. Going deeper remembers the page it was
    /// gone from; coming back up forgets it.
    pub fn depth(self) -> u8 {
        match self.side() {
            _ if self == PageId::PluginPage => 2,
            Some(Side::Manage) => 0,
            Some(Side::Settings) => 1,
            None => 2,
        }
    }
}

/// What the pages show: the values in effect. Later groups add their own.
#[derive(Clone, Debug, PartialEq)]
pub struct Current {
    pub launcher: Settings,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all() -> impl Iterator<Item = PageId> {
        Section::ALL.into_iter().flat_map(|s| s.pages().iter().copied())
    }

    /// 04's REQ-442: what a page is found by works in both languages, and is said in the one in use.
    #[test]
    fn a_page_is_found_by_its_words_in_either_language() {
        let found = |page: PageId, typed: &str| page.found(&Query::parse(typed).expect("a text"), &mut Matcher::new());
        for (lang, says) in [(Lang::Zh, "开机启动"), (Lang::En, "Start with Windows")] {
            lang::with(lang, || {
                assert_eq!((found(PageId::General, "开机启动"), found(PageId::General, "start with")), (Some(says), Some(says)));
                assert_eq!((found(PageId::Hotkeys, "快捷键"), found(PageId::Hotkeys, "shortcuts")), (Some(""), Some("")));
            });
        }
    }

    /// 管理中心 holds what there is to use, 设置 how the program behaves; no page is in two groups, and only the account
    /// and the page of a plug-in are in none.
    #[test]
    fn every_page_is_on_one_side_under_one_group() {
        let titles = |side: Side| side.sections().map(|s| (s.title(), s.pages().iter().map(|p| p.title()).collect())).collect::<Vec<(_, Vec<_>)>>();
        assert_eq!(titles(Side::Manage), [("扩展", vec!["商店", "我的扩展", "服务"]), ("搜索", vec!["应用与动作", "搜索引擎"])]);
        assert_eq!(
            titles(Side::Settings),
            [("系统", vec!["常规", "快速设置", "外观", "快捷键", "免打扰"]), ("功能", vec!["输入窗", "搜索文件", "搜索截图与录屏", "动作", "剪贴板历史", "截图与贴图"]), ("维护", vec!["运行状态", "数据", "关于"])]
        );
        let mut keys: Vec<u32> = all().chain([PageId::Account, PageId::PluginPage]).map(PageId::key).collect();
        keys.sort_unstable();
        assert_eq!(keys, (0..=PageId::Account.key()).collect::<Vec<_>>(), "each page once");
        assert_eq!(PageId::Account.side(), None);
    }

    /// The search finds a page by its title and by what is set on it, by the characters or their readings as the input
    /// window does, and says which setting it was.
    #[test]
    fn the_search_finds_a_page_by_its_title_or_a_setting_on_it() {
        let mut m = Matcher::new();
        let mut find = |text: &str| -> Vec<(PageId, &str)> {
            let q = Query::parse(text).expect("a text");
            all().filter_map(|p| p.found(&q, &mut m).map(|w| (p, w))).collect()
        };
        assert_eq!(find("外观"), [(PageId::Appearance, "")]);
        assert!(find("kjj").contains(&(PageId::Hotkeys, "")), "the readings' initials");
        assert!(find("开机").contains(&(PageId::General, "开机启动")));
        assert!(find("抢回").contains(&(PageId::Hotkeys, hotkeys::text::TAKE_BACK.s())));
        assert!(find("放大镜").contains(&(PageId::Screenshot, "放大镜")));
        assert!(find("识别").contains(&(PageId::Shots, "识别图里的文字")) && find("录屏").contains(&(PageId::Shots, "")));
        assert_eq!(find("没有这样的设置"), []);
        for page in all() {
            let (zh, en) = (page.title(), lang::with(Lang::En, || page.title()));
            assert!(find(zh).contains(&(page, "")) && find(en).contains(&(page, "")), "{page:?}");
            assert!(lang::with(Lang::En, || find(zh)).contains(&(page, "")), "{page:?}, in the other language");
        }
        let says = ft_plugin_store::text::CHECK_UPDATES;
        assert!(lang::with(Lang::En, || find(says.both()[0])).contains(&(PageId::PluginsInstalled, says.both()[1])));
    }
}
