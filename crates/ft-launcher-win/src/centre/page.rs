//! The pages of the management centre: which exist, in what groups and order the column lists them, and what of each the
//! search at the top finds.

use ft_common::matcher::Matcher;
use ft_common::name::IndexedName;
use ft_common::text::Query;
use ft_launcher_core::settings::Settings;

use super::{appearance, command_hotkeys, guide, hotkeys, more, plugins, quiet};

/// One group of the column.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    /// The program itself.
    Settings,
    /// What it does: the commands, 03's actions, the clipboard history, screenshots.
    Functions,
    Plugins,
}

impl Section {
    /// The column's order, top to bottom.
    pub const ALL: [Section; 3] = [Section::Settings, Section::Functions, Section::Plugins];

    pub fn title(self) -> &'static str {
        match self {
            Section::Settings => "设置",
            Section::Functions => "功能",
            Section::Plugins => "插件",
        }
    }

    /// The group's pages, in order.
    pub fn pages(self) -> &'static [PageId] {
        match self {
            // The owner's order of 04's pages (decisions.md, K-431 and the page order), less the three that are
            // functions: 数据 second to last, 关于 last. 快速设置, the owner's later request, after the first.
            Section::Settings => &[PageId::General, PageId::Guide, PageId::Launcher, PageId::Appearance, PageId::Hotkeys, PageId::Quiet, PageId::Data, PageId::About],
            Section::Functions => &[PageId::Commands, PageId::Actions, PageId::Clipboard, PageId::Screenshot],
            Section::Plugins => &[PageId::PluginStore, PageId::PluginsInstalled],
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
    /// 04's 快捷键 page (REQ-414 to REQ-416).
    Hotkeys,
    /// 04's 免打扰 page (REQ-420 to REQ-422).
    Quiet,
    /// 02's settings (REQ-428, REQ-429), on [`super::more`].
    Clipboard,
    /// 03's settings (REQ-430), on [`super::more`].
    Actions,
    /// 04's 指令 page (REQ-424 to REQ-427).
    Commands,
    /// 数据 (REQ-431, REQ-432, REQ-437), on [`super::more`].
    Data,
    /// 关于 (REQ-436), on [`super::more`].
    About,
    /// 插件 › 商店: the plug-in store (plug-ins PR 3).
    PluginStore,
    /// 插件 › 已安装: the installed plug-ins.
    PluginsInstalled,
    Screenshot,
    /// 快速设置: what the installer's last step sets, to look at again.
    Guide,
}

impl PageId {
    /// 04's ten pages, in the order the owner gave them.
    pub const ALL: &'static [PageId] = &[
        PageId::General,
        PageId::Launcher,
        PageId::Appearance,
        PageId::Hotkeys,
        PageId::Quiet,
        PageId::Clipboard,
        PageId::Actions,
        PageId::Commands,
        PageId::Data,
        PageId::About,
    ];

    pub fn title(self) -> &'static str {
        match self {
            PageId::General => "常规",
            PageId::Launcher => "输入窗",
            PageId::Appearance => "外观",
            PageId::Hotkeys => "快捷键",
            PageId::Commands => ft_prefs_core::commands::text::TITLE,
            PageId::Quiet => quiet::text::TITLE,
            PageId::Clipboard => "剪贴板历史",
            PageId::Actions => "动作",
            PageId::Data => "数据",
            PageId::About => "关于",
            PageId::Screenshot => "截图与贴图",
            PageId::Guide => guide::text::TITLE,
            PageId::PluginStore => ft_plugin_store::text::STORE,
            PageId::PluginsInstalled => ft_plugin_store::text::INSTALLED,
        }
    }

    /// The page's icon: a glyph of Segoe MDL2 Assets.
    pub fn glyph(self) -> char {
        match self {
            // Setting, Search, Color, KeyboardClassic, QuietHours.
            PageId::General => '\u{E713}',
            PageId::Launcher => '\u{E721}',
            // CheckList.
            PageId::Guide => '\u{E9D5}',
            PageId::Appearance => '\u{E790}',
            PageId::Hotkeys => '\u{E765}',
            PageId::Quiet => '\u{E708}',
            // Save, Info.
            PageId::Data => '\u{E74E}',
            PageId::About => '\u{E946}',
            // AllApps, LightningBolt, Paste, Crop.
            PageId::Commands => '\u{E71D}',
            PageId::Actions => '\u{E945}',
            PageId::Clipboard => '\u{E77F}',
            PageId::Screenshot => '\u{E7A8}',
            // Shop, Puzzle.
            PageId::PluginStore => '\u{E719}',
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
            PageId::General => vec!["开机启动", "托盘图标", ft_update_core::text::AUTO_CHECK, ft_update_core::text::INSTALL_ON_EXIT, ft_plugin_store::text::SWITCH],
            PageId::Launcher => super::launcher::LABELS.to_vec(),
            PageId::Appearance => vec![appearance::text::THEME, appearance::text::ACCENT, appearance::text::CUSTOM, "深色", "浅色"],
            PageId::Hotkeys => vec![hotkeys::text::SUMMON, hotkeys::text::HISTORY, hotkeys::text::TAKE_BACK, command_hotkeys::text::TITLE],
            PageId::Quiet => vec![quiet::text::FULLSCREEN, quiet::text::LIST],
            PageId::Data => vec![more::text::DIR, more::text::EXPORT, more::text::IMPORT, more::text::RESTORE, more::text::CLEAR_USAGE, more::text::CLEAR_CLIPBOARD, more::text::CLEAR_LOG, more::text::VERBOSE],
            PageId::About => vec!["版本", "检查更新", "许可证", more::text::NOTICES, more::text::COPY_DIAGNOSTICS, more::text::OPEN_LOG],
            PageId::Commands => vec!["别名", "停用指令", "固定指令"],
            PageId::Actions => vec![more::text::BRING_IN, "内置动作", more::text::ENGINES, more::text::TERMINAL],
            PageId::Clipboard => vec![more::text::RECORD, "最大条数", "保留时间", more::text::TAKE],
            PageId::Screenshot => std::iter::once("默认截图程序").chain(ft_shot_core::settings::Key::ALL.iter().map(|k| k.label())).collect(),
            PageId::PluginStore => vec!["安装插件"],
            PageId::Guide => vec![hotkeys::text::SUMMON, guide::text::DEFAULT, guide::text::PLUGINS, "引导"],
            PageId::PluginsInstalled => vec![plugins::SHOT_SWITCH, ft_plugin_store::text::CHECK_UPDATES, ft_plugin_store::text::KEYWORDS],
        }
    }

    /// Whether `q` finds the page, and what of it: empty for its title, else the first of its settings that matches.
    pub(super) fn found(self, q: &Query, m: &mut Matcher) -> Option<&'static str> {
        let mut hit = |name: &str| m.match_name(q, &IndexedName::new(name)).is_some();
        if hit(self.title()) {
            return Some("");
        }
        self.words().into_iter().find(|w| hit(w))
    }

    /// The group the page is found under.
    pub fn section(self) -> Section {
        match self {
            PageId::Commands | PageId::Actions | PageId::Clipboard | PageId::Screenshot => Section::Functions,
            PageId::PluginStore | PageId::PluginsInstalled => Section::Plugins,
            PageId::General | PageId::Guide | PageId::Launcher | PageId::Appearance | PageId::Hotkeys | PageId::Quiet | PageId::Data | PageId::About => Section::Settings,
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

    /// Every one of 04's ten pages is found under exactly one group, and under the group it names.
    #[test]
    fn every_page_is_found_under_one_group() {
        for page in PageId::ALL.iter().chain([&PageId::PluginStore, &PageId::PluginsInstalled, &PageId::Screenshot, &PageId::Guide]) {
            let holders: Vec<Section> = Section::ALL.into_iter().filter(|s| s.pages().contains(page)).collect();
            assert_eq!(holders, [page.section()], "{page:?}");
        }
        assert_eq!(Section::ALL.map(Section::title), ["设置", "功能", "插件"]);
        assert_eq!(Section::Settings.pages().iter().map(|p| p.title()).collect::<Vec<_>>(), ["常规", "快速设置", "输入窗", "外观", "快捷键", "免打扰", "数据", "关于"]);
        assert_eq!(Section::Functions.pages().iter().map(|p| p.title()).collect::<Vec<_>>(), ["指令", "动作", "剪贴板历史", "截图与贴图"]);
        assert_eq!(Section::Plugins.pages().iter().map(|p| p.title()).collect::<Vec<_>>(), ["商店", "已安装"]);
    }

    /// The search finds a page by its title and by what is set on it, by the characters or their readings as the input
    /// window does, and says which setting it was.
    #[test]
    fn the_search_finds_a_page_by_its_title_or_a_setting_on_it() {
        let mut m = Matcher::new();
        let mut find = |text: &str| -> Vec<(PageId, &str)> {
            let q = Query::parse(text).expect("a text");
            Section::ALL.into_iter().flat_map(|s| s.pages().iter().copied()).filter_map(|p| p.found(&q, &mut m).map(|w| (p, w))).collect()
        };
        assert_eq!(find("外观"), [(PageId::Appearance, "")]);
        assert!(find("kjj").contains(&(PageId::Hotkeys, "")), "the readings' initials");
        assert!(find("开机").contains(&(PageId::General, "开机启动")));
        assert!(find("抢回").contains(&(PageId::Hotkeys, hotkeys::text::TAKE_BACK)));
        assert!(find("放大镜").contains(&(PageId::Screenshot, "放大镜")));
        assert_eq!(find("没有这样的设置"), []);
        for page in PageId::ALL.iter().chain([&PageId::PluginStore, &PageId::PluginsInstalled, &PageId::Screenshot, &PageId::Guide]) {
            assert!(find(page.title()).contains(&(*page, "")), "{page:?}");
        }
    }
}
