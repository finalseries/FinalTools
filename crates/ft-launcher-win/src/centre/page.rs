//! The functions on the management centre's rail and the pages each holds: which exist, in what order, and under
//! which function a page is found.

use ft_launcher_core::settings::Settings;

use super::quiet;

/// One icon of the rail.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    /// The commands the program knows, and 03's actions on what is typed or attached.
    Commands,
    Clipboard,
    Plugins,
    Settings,
}

impl Section {
    /// The rail's order, top to bottom.
    pub const ALL: [Section; 4] = [Section::Commands, Section::Clipboard, Section::Plugins, Section::Settings];

    pub fn title(self) -> &'static str {
        match self {
            Section::Commands => ft_prefs_core::commands::text::TITLE,
            Section::Clipboard => "剪贴板历史",
            Section::Plugins => "插件",
            Section::Settings => "设置",
        }
    }

    /// The function's icon: a glyph of Segoe MDL2 Assets.
    pub fn glyph(self) -> char {
        match self {
            // AllApps, Paste, Puzzle, Setting.
            Section::Commands => '\u{E71D}',
            Section::Clipboard => '\u{E77F}',
            Section::Plugins => '\u{EA86}',
            Section::Settings => '\u{E713}',
        }
    }

    /// The function's pages, in the order of its page column; the first shows when the function is chosen.
    pub fn pages(self) -> &'static [PageId] {
        match self {
            Section::Commands => &[PageId::Commands, PageId::Actions],
            Section::Clipboard => &[PageId::Clipboard],
            Section::Plugins => &[PageId::PluginStore, PageId::PluginsInstalled, PageId::Screenshot],
            // The owner's order of 04's pages (decisions.md, K-431 and the page order), less the three found under
            // their own function: 数据 second to last, 关于 last.
            Section::Settings => &[PageId::General, PageId::Launcher, PageId::Appearance, PageId::Hotkeys, PageId::Quiet, PageId::Data, PageId::About],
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
            PageId::PluginStore => ft_plugin_store::text::STORE,
            PageId::PluginsInstalled => ft_plugin_store::text::INSTALLED,
        }
    }

    /// The function the page is found under.
    pub fn section(self) -> Section {
        match self {
            PageId::Commands | PageId::Actions => Section::Commands,
            PageId::Clipboard => Section::Clipboard,
            PageId::PluginStore | PageId::PluginsInstalled | PageId::Screenshot => Section::Plugins,
            PageId::General | PageId::Launcher | PageId::Appearance | PageId::Hotkeys | PageId::Quiet | PageId::Data | PageId::About => Section::Settings,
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

    /// Every one of 04's ten pages is found under exactly one function, and under the function it names.
    #[test]
    fn every_page_is_found_under_one_function() {
        for page in PageId::ALL.iter().chain([&PageId::PluginStore, &PageId::PluginsInstalled, &PageId::Screenshot]) {
            let holders: Vec<Section> = Section::ALL.into_iter().filter(|s| s.pages().contains(page)).collect();
            assert_eq!(holders, [page.section()], "{page:?}");
        }
        assert_eq!(Section::ALL.map(Section::title), ["指令", "剪贴板历史", "插件", "设置"]);
        assert_eq!(Section::Settings.pages().iter().map(|p| p.title()).collect::<Vec<_>>(), ["常规", "输入窗", "外观", "快捷键", "免打扰", "数据", "关于"]);
        assert_eq!(Section::Commands.pages().iter().map(|p| p.title()).collect::<Vec<_>>(), ["指令", "动作"]);
        assert_eq!(Section::Plugins.pages().iter().map(|p| p.title()).collect::<Vec<_>>(), ["商店", "已安装", "截图与贴图"]);
    }
}
