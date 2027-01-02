//! Every text the store shows, in the project's interface language and its house style (「」 around names).

use ft_common::lang::{gap, sentences, Text};
use ft_common::{tr, trf};
use ft_plugin_core::version::Version;

use crate::front::{Ago, ago};
use crate::package::Refusal;
use crate::page::Category;
use crate::zip;

/// The two pages under 插件.
pub const STORE: Text = Text::new("商店", "Store");
pub const INSTALLED: Text = Text::new("我的扩展", "My Extensions");

/// The store switch on 常规 and the line under it.
pub const SWITCH: Text = Text::new("允许连接扩展商店", "Allow connections to the Extension Store");
pub const SWITCH_NOTE: Text = Text::new("打开管理中心（首页是商店）、打开服务或扩展的页面、点击「刷新」、检查扩展更新、安装扩展、自动更新扩展，或启动时补装安装程序里选的扩展，会连接 GitHub 获取扩展列表、图标、截图与扩展包，不上报任何使用情况。关闭后不会连接扩展商店。", "FinalTools connects to GitHub to get the extension list, icons, screenshots, and packages when you open the Management Center, which starts on the store, open the page of a service or extension, click Refresh, check for extension updates, or install an extension; when extensions update automatically; and when extensions you chose in the installer are installed at startup. No usage data is sent. When this is off, FinalTools never connects to the Extension Store.");
/// The switch under it, and its line.
pub const AUTO_UPDATE: Text = Text::new("自动更新扩展", "Automatically update extensions");
pub const AUTO_UPDATE_NOTE: Text = Text::new("启动后和之后每小时检查一次，在你离开键盘鼠标、扩展没在使用时更新从商店安装的扩展。新版本要改为在后台持续运行，或要在你接入的服务里做更多事时，仍由你在「我的扩展」确认。", "FinalTools checks for updates after it starts and every hour. It updates extensions installed from the store when you’re away from the keyboard and mouse and the extension isn’t in use. If a new version starts running in the background or does more with the services you connected, it waits for your approval in My Extensions.");
pub const STORE_OFF: Text = Text::new("已关闭「允许连接扩展商店」，不会连接商店。可在「设置 › 常规」开启。", "“Allow connections to the Extension Store” is turned off. To browse the store, turn it on in Settings › General.");

/// The store as the window's top row names it, and what its empty box says.
pub const STORE_TITLE: Text = Text::new("扩展商店", "Extension Store");
pub const SEARCH: Text = Text::new("搜索扩展商店", "Search Extension Store");
pub const REFRESH: Text = Text::new("刷新", "Refresh");
/// What of the store is shown, beside its categories.
pub const FRONT: Text = Text::new("发现", "Discover");
pub const ALL: Text = Text::new("全部", "All");
/// The plug-ins on 发现 that are in no category.
pub const OTHERS: Text = Text::new("其他", "More");
pub const SEE_ALL: Text = Text::new("查看全部", "See All");
/// To the plug-ins an update waits for, where there is none to bring in at once.
pub const SEE: Text = Text::new("查看", "View");
pub const GO_TO_STORE: Text = Text::new("逛商店", "Browse Store");
/// To a plug-in's own page.
pub const VIEW: Text = Text::new("在商店查看", "View in Store");
/// Brings the plug-in up in the input window.
pub const OPEN: Text = Text::new("打开", "Open");
/// The mark on a card.
pub const IS_NEW: Text = Text::new("新扩展", "New Extension");
pub const NEW_FEATURE: Text = Text::new("新功能", "New Feature");
/// From a card of a feature to the page that tells of it.
pub const STORY: Text = Text::new("更新介绍", "Learn More");
/// All that is new, and the way there.
pub const ALL_NEW: Text = Text::new("新鲜事", "What’s New");
pub const SEE_NEW: Text = Text::new("全部新鲜事", "See All New");
pub const TODAY: Text = Text::new("今天", "Today");
pub const YESTERDAY: Text = Text::new("昨天", "Yesterday");
pub const EARLIER: Text = Text::new("更早", "Earlier");
pub const NOTHING_NEW: Text = Text::new("最近 30 天没有新东西。", "Nothing new in the last 30 days.");
/// On the page that tells of a feature.
pub const BEFORE: Text = Text::new("以前", "Before");
pub const NOW: Text = Text::new("现在", "Now");
pub const CHANGED: Text = Text::new("更新了什么", "What Changed");
pub const HOW: Text = Text::new("怎么用", "How to Use It");
pub const IN_FULL: Text = Text::new("完整更新内容", "Full Release Notes");
pub const DETAILS: Text = Text::new("查看详情", "View Details");
/// On a plug-in's page.
pub const DOES: Text = Text::new("能做什么", "What It Does");
pub const NEWS: Text = Text::new("新内容", "What’s New");
pub const THIS_UPDATE: Text = Text::new("这次更新了什么", "What’s New in This Update");
pub const PRIVACY: Text = Text::new("隐私与运行", "Privacy & Background Use");
pub const ABOUT: Text = Text::new("信息", "Information");
/// Others of the same category.
pub const ALIKE: Text = Text::new("同类扩展", "Similar Extensions");
pub const OPENS_WITH: Text = Text::new("打开方式", "Opens with");
pub const TYPE_IT: Text = Text::new("在输入窗输入", "Type in the launcher");
pub const NETWORK: Text = Text::new("联网", "Internet");
pub const ONLINE: Text = Text::new("会联网", "Goes Online");
pub const OFFLINE: Text = Text::new("不联网", "Stays Offline");
pub const IN_BACKGROUND: Text = Text::new("后台", "Background");
pub const STAYS_RUNNING: Text = Text::new("会运行", "Keeps Running");
pub const ENDS: Text = Text::new("不运行", "Doesn’t Run");
pub const SIZE: Text = Text::new("大小", "Size");
/// Beside the keywords a plug-in's page says first.
pub const ALSO: Text = Text::new("也可以输入", "Also opens with");
pub const ON_GITHUB: Text = Text::new("在 GitHub 上查看 ↗", "View on GitHub ↗");
pub const INSTALL: Text = Text::new("安装", "Install");
pub const UPDATE: Text = Text::new("更新", "Update");
pub const UPDATE_ALL: Text = Text::new("全部更新", "Update All");
pub const REMOVE: Text = Text::new("移除…", "Remove…");
pub const CONFIRM_REMOVE: Text = Text::new("移除", "Remove");
pub const CANCEL: Text = Text::new("取消", "Cancel");
/// To a plug-in on 我的扩展.
pub const MANAGE: Text = Text::new("管理", "Manage");
pub const RETRY: Text = Text::new("重试", "Try Again");
/// In place of 安装 on the row of the plug-in being fetched.
pub const FETCHING: Text = Text::new("下载中…", "Downloading…");
/// The same, on one that is fetched once others have come.
pub const WAITING: Text = Text::new("等待中…", "Waiting…");
pub const ENABLE: Text = Text::new("启用", "Use this extension");
pub const KEYWORDS: Text = Text::new("触发关键字（用空格分隔）", "Keywords (separated by spaces)");
pub const SAVE_KEYWORDS: Text = Text::new("保存关键字", "Save Keywords");
pub const DEFAULT_KEYWORDS: Text = Text::new("恢复默认关键字", "Restore Default Keywords");
pub const CHECK_UPDATES: Text = Text::new("检查扩展更新", "Check for Extension Updates");
/// Before every install and update.
pub const TRUST: Text = Text::new("扩展以你的身份运行，可以访问你的文件、网络和其他程序。请只安装你信任的扩展。", "Extensions run with your Windows account and can access your files, network, and other apps. Install only extensions you trust.");
pub const BACKGROUND: Text = Text::new("此扩展会在后台持续运行。", "This extension keeps running in the background.");
/// The switch of an installed plug-in that is made to.
pub const STAYS: Text = Text::new("在后台运行", "Run in background");
/// The switch of one that shows something at the end of the input row.
pub const IN_INPUT_ROW: Text = Text::new("在输入栏显示", "Show in the launcher’s input row");
/// One that is to run all the time and does not: it crashed too often, or the person ended it.
pub const NOT_RUNNING: Text = Text::new("目前没有运行。从输入窗打开它，或重新启动 FinalTools，就会再次运行。", "Not running. It starts again when you open it from the launcher or reopen FinalTools.");
pub const END: Text = Text::new("结束", "Quit");
pub const SOURCE: Text = Text::new("来源：GitHub 上的 finalseries/FinalTools-plugins，由 FinalTools 的发布密钥签名。", "Source: finalseries/FinalTools-plugins on GitHub, signed with the FinalTools release key.");

pub const LOADING: Text = Text::new("正在获取扩展列表…", "Loading extensions…");
pub const NOT_FETCHED: Text = Text::new("尚未获取扩展列表。", "The extension list hasn’t been loaded yet.");
pub const EMPTY_STORE: Text = Text::new("商店里还没有扩展。", "There are no extensions in the store yet.");
/// Under [`not_found`], and the button there.
pub const TRY_ANOTHER: Text = Text::new("换个说法试试，或者看看全部扩展。", "Try different words, or look through all the extensions.");
pub const SHOW_ALL: Text = Text::new("查看全部扩展", "See All Extensions");
pub const EMPTY_INSTALLED: Text = Text::new("还没有安装扩展。", "No extensions installed yet.");
pub const UNREACHABLE: Text = Text::new("无法连接到 GitHub，未能获取扩展列表。", "Couldn’t connect to GitHub, so the extension list couldn’t be loaded.");
pub const UNVERIFIABLE: Text = Text::new("扩展列表无法验证，已忽略。", "The extension list couldn’t be verified, so it wasn’t used.");
pub const NO_KEY: Text = Text::new("此版本没有内置验证密钥，无法使用扩展商店。", "This version has no built-in verification key, so it can’t use the Extension Store.");
pub const DEV_BUILD: Text = Text::new("开发版本不连接扩展商店。", "Development versions don’t connect to the Extension Store.");
pub const BUSY: Text = Text::new("请等待当前操作完成。", "Wait for the current operation to finish.");
/// An install or a removal of a plug-in whose program could not be ended.
pub const STILL_RUNS: Text = Text::new("扩展还没有退出，请稍后再试。", "The extension is still quitting. Try again later.");
/// 停用 of one whose program could not be ended: it is off, and will not be started again.
pub const OFF_STILL_RUNS: Text = Text::new("扩展已停用，但还没有退出。", "The extension is turned off, but it’s still quitting.");
/// 允许运行 of a folder that is not the one the page showed any more.
pub const FOLDER_CHANGED: Text = Text::new("扩展文件夹已变化，请重新查看后再允许。", "The extension’s folder has changed. Review it again before you allow it to run.");
/// 全部更新 found the folder of one not as it was when the button was pressed: gone, or another.
pub const CHANGED_MEANWHILE: Text = Text::new("扩展文件夹在此期间有变化。", "The extension’s folder changed during this time.");
/// An install while the folder the plug-in worked in before it was removed cannot be put away.
pub const DATA_HELD: Text = Text::new("扩展以前的数据还在使用中，请稍后再试。", "The extension’s previous data is still in use. Try again later.");
pub const LIST_CHANGED: Text = Text::new("扩展列表已变化，请重新查看后再安装。", "The extension list has changed. Review it again before you install.");
pub const NEEDS_NEWER: Text = Text::new("需要更新 FinalTools 才能安装此扩展。", "To install this extension, update FinalTools.");
/// Listed, and still built for an earlier host API.
pub const NOT_UPDATED: Text = Text::new("扩展尚未更新，暂时无法安装。", "This extension hasn’t been updated for this version of FinalTools, so it can’t be installed yet.");
pub const HASH_FAILED: Text = Text::new("下载的扩展包校验失败，已删除。", "The downloaded package couldn’t be verified, so it was deleted.");
pub const DOWNLOAD_FAILED: Text = Text::new("下载扩展包失败。", "The extension package couldn’t be downloaded.");
pub const NOT_SAVED: Text = Text::new("设置未保存。", "Your change wasn’t saved.");
pub const RECORD_NOT_SAVED: Text = Text::new("扩展设置未能写入文件。", "The extension settings couldn’t be saved.");
/// The plug-in's installation could not be read when its keywords were saved: nothing saved.
pub const KEYWORDS_LATER: Text = Text::new("暂时无法读取扩展文件夹，关键字未保存，请稍后再试。", "The extension’s folder can’t be read right now, so the keywords weren’t saved. Try again later.");
pub const KEYWORDS_REFUSED: Text = Text::new("关键字须为 1 到 8 个，每个不超过 32 个字符，不含空格，互不重复。", "Enter 1 to 8 different keywords, each up to 32 characters with no spaces.");
pub const INSTALLED_MARK: Text = Text::new("已安装", "Installed");
/// Beside the name of one that runs all the time.
pub const BACKGROUND_TAG: Text = Text::new("后台常驻", "Runs in Background");
pub const DISABLED_MARK: Text = Text::new("已停用", "Off");
pub const BROKEN_MARK: Text = Text::new("无法加载", "Can’t Be Loaded");
/// Installed, and built for an earlier host API.
pub const OUTDATED_MARK: Text = Text::new("需要更新扩展", "Update Required");
pub const OUTDATED: Text = Text::new("此扩展是为旧版 FinalTools 制作的，更新后才能使用。它保存的数据会保留。", "This extension was made for an earlier version of FinalTools. Update it to use it again. Its saved data is kept.");
/// A folder the store did not make, until the person allows it once.
pub const HAND_MADE_MARK: Text = Text::new("尚未允许", "Not Allowed Yet");
pub const HAND_MADE: Text = Text::new("不是从商店安装。", "Not installed from the store.");
pub const ALLOW: Text = Text::new("允许运行", "Allow");
/// The list of plug-ins turned off could not be read: a plug-in is shown neither on nor off.
pub const STATE_UNKNOWN_MARK: Text = Text::new("状态未知", "Unknown");
pub const STATE_UNKNOWN: Text = Text::new("无法读取停用列表，扩展的启用状态未知，暂时不能启用或停用。", "The list of turned-off extensions can’t be read, so FinalTools can’t tell which extensions are on. You can’t turn extensions on or off right now.");
/// `plugins.json` could not be read at the start: nothing is known of the settings, so the store stays off and
/// nothing is written over the file.
pub const RECORD_UNKNOWN: Text = Text::new("无法读取扩展设置文件：本次不运行扩展，不连接扩展商店，也不保存扩展设置。", "The extension settings file can’t be read. Until FinalTools is reopened, extensions don’t run, the store isn’t available, and extension settings aren’t saved.");
pub const REINSTALL: Text = Text::new("重新安装", "Reinstall");
pub const NOT_LISTED: Text = Text::new("商店列表里没有这个扩展。", "This extension isn’t in the store.");
pub const NOT_IN_STORE: Text = Text::new("商店列表里没有这个扩展，无法重新安装；可以移除它。", "This extension isn’t in the store, so it can’t be reinstalled. You can remove it.");
pub const REINSTALL_NEEDS_LIST: Text = Text::new("获取扩展列表后可以重新安装（点击「检查扩展更新」）；也可以移除它。", "To reinstall this extension, click “Check for Extension Updates” to load the extension list. You can also remove it.");
pub const DOWNLOAD_STOPPED: Text = Text::new("已停止下载扩展包。", "The extension download was stopped.");

/// Installing from a folder or a zip of the person's own: the button, and what it asks.
pub const FROM_FILE: Text = Text::new("从文件安装…", "Install from File…");
pub const FROM_FILE_TITLE: Text = Text::new("从文件安装扩展", "Install an Extension from File");
pub const FROM_FILE_NOTE: Text = Text::new("用来安装自己做的扩展，或别人给你的测试版。选择直接放着 plugin.json 的文件夹，或由它压缩成的 zip；也可以把它拖进这个窗口。", "Use this for an extension you made, or a test version someone gave you. Choose the folder that has plugin.json right in it, or a zip of that folder. You can also drag it into this window.");
pub const PICK_ZIP: Text = Text::new("选择 zip…", "Choose Zip…");
pub const PICK_FOLDER: Text = Text::new("选择文件夹…", "Choose Folder…");
pub const ZIP_FILES: Text = Text::new("扩展包", "Extension packages");
/// Over the page while files are held over it.
pub const DROP_HERE: Text = Text::new("松开，从文件安装扩展", "Drop to install the extension");
pub const REPLACE: Text = Text::new("替换", "Replace");
pub const CLOSE: Text = Text::new("关闭", "Close");
/// Before one that the store does not know is installed.
pub const OWN_FILE: Text = Text::new("它来自你的文件，不是从商店安装的，没有经过审核。", "It comes from your own files, not from the store, and hasn’t been reviewed.");
/// To the version of the store from one of the person's own.
pub const BACK_TO_STORE: Text = Text::new("换回商店版", "Switch to Store Version");
pub const ONE_AT_A_TIME: Text = Text::new("一次只能安装一个扩展", "Install One Extension at a Time");
pub const ONE_AT_A_TIME_NOTE: Text = Text::new("请只拖入一个文件夹或一个 zip 文件。", "Drag in just one folder or one zip file.");

/// Before that.
pub fn ask_back(name: &str) -> String {
    trf!("把「{name}」换回商店版？", "Switch “{name}” to the Store Version?")
}

/// Over why one of the person's own files is not installed.
pub fn not_from_file(name: &str) -> String {
    trf!("无法安装「{name}」", "Couldn’t Install “{name}”")
}

/// Where what is to be installed lies.
pub fn from_file(path: &str) -> String {
    trf!("来源：{path}", "From: {path}")
}

/// What comes of the version there is: one of the store's, or not.
pub fn replaces(version: &Version, stores: bool) -> String {
    if stores {
        trf!("会替换从商店安装的 {version}，设置和数据保留。之后不会自动更新，直到你换回商店版。", "This replaces version {version} from the store. Settings and data are kept. It won’t update automatically until you switch back to the store version.")
    } else {
        trf!("会替换现在的 {version}，设置和数据保留。", "This replaces version {version}. Settings and data are kept.")
    }
}

/// What in the folder does not come along.
pub fn left_out(names: &[String]) -> String {
    const SHOWN: usize = 5;
    let listed = names.iter().take(SHOWN).map(|n| trf!("「{n}」", "“{n}”")).collect::<Vec<_>>().join(tr!("", ", "));
    let listed = if names.len() > SHOWN { trf!("{listed}等 {} 项", "{listed} and {} more", if ft_common::lang::current() == ft_common::lang::Lang::Zh { names.len() } else { names.len() - SHOWN }) } else { listed };
    trf!("不会装进去：{listed}。扩展不能有子文件夹，文件名只能用英文字母、数字和 . _ -。", "Not included: {listed}. An extension can’t have subfolders, and its file names can use only English letters, numbers, and . _ -.")
}

/// Why files of the person's own are no plug-in.
pub fn own_refused(why: &Refusal) -> String {
    match why {
        Refusal::Archive(zip::Refusal::NotZip) => tr!("它不是 zip 文件，或者文件已损坏。可以安装的是扩展的文件夹或 zip。", "It isn’t a zip file, or the file is damaged. You can install an extension from its folder or a zip.").to_string(),
        Refusal::Archive(zip::Refusal::TooManyEntries) => trf!("文件太多：一个扩展最多有 {} 个文件。", "It has too many files. An extension can have up to {} files.", crate::package::LIMITS.entries),
        Refusal::Archive(zip::Refusal::EntryTooLarge(_) | zip::Refusal::TotalTooLarge) => {
            let (one, all) = (crate::package::LIMITS.entry >> 20, crate::package::LIMITS.total >> 20);
            trf!("文件太大：单个不能超过 {one} MB，合计不能超过 {all} MB。", "Its files are too large. Each can be up to {one} MB, and all of them together up to {all} MB.")
        }
        Refusal::Archive(why) => trf!("这个 zip 无法读取，可以改用文件夹安装。（{why}）", "This zip can’t be read. Try installing from the folder instead. ({why})"),
        Refusal::NoManifest => tr!("里面没有 plugin.json。请选择直接放着 plugin.json 和程序的那个文件夹，或由它压缩成的 zip。", "There’s no plugin.json in it. Choose the folder that has plugin.json and the program right in it, or a zip of that folder.").to_string(),
        Refusal::Manifest(why) => trf!("plugin.json 有问题：{why}", "There’s a problem with plugin.json: {why}"),
        Refusal::NoEntry(name) => trf!("plugin.json 里写的程序「{name}」不在里面。", "The program named in plugin.json, “{name}”, isn’t there."),
        Refusal::NotProgram(name) => trf!("「{name}」不是 64 位的 Windows 程序，或者文件不完整。", "“{name}” isn’t a 64-bit Windows program, or the file is incomplete."),
        Refusal::NoIcon(name) => trf!("plugin.json 里写的图标「{name}」不在里面。", "The icon named in plugin.json, “{name}”, isn’t there."),
        Refusal::Mismatch(_) => package_refused(&why.to_string()),
    }
}

/// A file or folder of the person's own could not be read.
pub fn own_unreadable(name: &str, why: &str) -> String {
    trf!("无法读取「{name}」：{why}", "“{name}” can’t be read: {why}")
}

/// An installed plug-in runs, with so many bytes of memory of its own, when that is known.
pub fn running(memory: Option<u64>) -> String {
    memory.map_or_else(|| tr!("正在运行。", "Running.").into(), |bytes| trf!("正在运行，占用内存 {:.1} MB。", "Running, using {:.1} MB of memory.", bytes as f64 / f64::from(1 << 20)))
}

pub fn http(status: u32) -> String {
    trf!("未能获取扩展列表：GitHub 返回了 {status}。", "The extension list couldn’t be loaded: GitHub returned {status}.")
}

/// Over the store's rows: how many there are, and how fresh the list is.
pub fn listed(plugins: usize, age_secs: u64) -> String {
    trf!(zh: ("{plugins} 个 · {}更新", ft_update_core::text::age(age_secs)), en: ("{} · updated {}", ft_common::lang::count(plugins, "extension", "extensions"), ft_update_core::text::age(age_secs)))
}

/// A category by its name.
pub const fn category(of: Category) -> Text {
    match of {
        Category::Files => Text::new("文件", "Files"),
        Category::Ask => Text::new("AI 与查询", "AI & Lookup"),
        Category::Media => Text::new("影音与创作", "Media & Creation"),
        Category::System => Text::new("设备与系统", "Devices & System"),
    }
}

/// In the place of what a search finds, when that is nothing.
pub fn not_found(query: &str) -> String {
    trf!("没有找到「{query}」", "No results for “{query}”")
}

/// Over what a search finds.
pub fn found(plugins: usize) -> String {
    trf!(zh: ("{plugins} 个结果"), en: ("{}", ft_common::lang::count(plugins, "result", "results")))
}

/// Over the names of those an update waits for.
pub fn updates(plugins: usize) -> String {
    trf!(zh: ("{plugins} 个扩展可以更新"), en: ("{}", ft_common::lang::count(plugins, "update available", "updates available")))
}

/// A version, or the one there is and the one it goes to ([`from_to`]).
pub fn version_of(version: &str) -> String {
    trf!("版本 {version}", "Version {version}")
}

/// On a card: the day something came, and the version when it is a feature.
pub fn came(date: &str, today: &str, version: Option<&str>) -> String {
    let day = match ago(date, today) {
        Ago::Today if date == today => TODAY.to_string(),
        Ago::Yesterday => YESTERDAY.to_string(),
        _ => month_day(date),
    };
    match version {
        Some(v) => trf!("{day} · 版本 {v}", "{day} · Version {v}"),
        None => day,
    }
}

/// `YYYY-MM-DD` without its year; empty for a day there is not.
fn month_day(date: &str) -> String {
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let number = |at: std::ops::Range<usize>| date.get(at).and_then(|p| p.parse::<usize>().ok());
    match number(5..7).zip(number(8..10)).filter(|_| crate::page::is_day(date)) {
        Some((m, d)) => trf!(zh: ("{m} 月 {d} 日"), en: ("{} {d}", MONTHS[m - 1])),
        None => String::new(),
    }
}

/// What a version changed, on the page of all that is new.
pub fn version_brought(version: &Version, change: Option<&str>) -> String {
    match change {
        Some(change) => trf!("版本 {version}：{change}", "Version {version}: {change}"),
        None => version_of(&version.to_string()),
    }
}

/// What has to be there before a feature can be used.
pub fn requires(what: &str) -> String {
    trf!("需要：{what}", "Requires: {what}")
}

/// FinalTools itself, beside its name.
pub fn version_here(version: &str) -> String {
    trf!("你现在用的是版本 {version}", "You have version {version}")
}

/// The heading of what asks before an install, an update or a reinstall.
pub fn ask(verb: &str, name: &str) -> String {
    trf!("{verb}「{name}」？", "{verb} “{name}”?")
}

/// Before an update of an app to a version with more of the service's tools.
pub fn asks_for_more(name: &str, version: &Version) -> String {
    trf!("「{name}」{version} 会在你接入的服务里做更多事，更新后才能用到。", "“{name}” {version} does more with the services you connected. To use the new features, update it.")
}

/// `YYYY-MM-DD` as a day is written; empty for anything else, and for a day there is not in the calendar.
pub fn day(released: &str) -> String {
    if !crate::page::is_day(released) {
        return String::new();
    }
    let mut parts = released.split('-').map(|p| p.parse::<u32>().ok());
    match (parts.next().flatten(), parts.next().flatten(), parts.next().flatten()) {
        (Some(y), Some(m), Some(d)) => trf!(zh: ("{y} 年 {m} 月 {d} 日"), en: ("{y}-{m:02}-{d:02}")),
        _ => String::new(),
    }
}

/// How a plug-in just installed is opened, after [`installed`] or [`updated`].
pub fn try_it(keyword: &str) -> String {
    trf!("在输入窗输入「{keyword}」就能用。", "Type “{keyword}” in the launcher to use it.")
}

/// A package's size.
pub fn size(bytes: u64) -> String {
    let kb = bytes.div_ceil(1 << 10);
    if kb < 1 << 10 { format!("{kb} KB") } else { format!("{:.1} MB", bytes as f64 / f64::from(1 << 20)) }
}

/// The version there is and the one an update brings.
pub fn from_to(installed: &Version, available: &Version) -> String {
    format!("{installed} → {available}")
}

pub fn downloading(name: &str) -> String {
    trf!("正在下载「{name}」…", "Downloading “{name}”…")
}

/// Asked for, and fetched once others have come.
pub fn waiting(name: &str) -> String {
    trf!("「{name}」正在等待下载…", "“{name}” is waiting to download…")
}

/// One of several put in place one after another: the how-manieth of how many.
pub fn downloading_of(name: &str, at: usize, of: usize) -> String {
    trf!("正在下载「{name}」（{at} / {of}）…", "Downloading “{name}” ({at} of {of})…")
}

pub fn installing(name: &str) -> String {
    trf!("正在安装「{name}」…", "Installing “{name}”…")
}

pub fn removing(name: &str) -> String {
    trf!("正在移除「{name}」…", "Removing “{name}”…")
}

pub fn installed(name: &str, v: &Version) -> String {
    trf!("已安装「{name}」{v}。", "Installed “{name}” {v}.")
}

pub fn updated(name: &str, v: &Version) -> String {
    trf!("已将「{name}」更新到 {v}。", "Updated “{name}” to {v}.")
}

/// After updates nobody asked for, each with its version.
pub fn auto_updated(updates: &[(String, Version)]) -> String {
    trf!("已自动更新：{}。", "Updated automatically: {}.", each_with_version(updates))
}

fn each_with_version(updates: &[(String, Version)]) -> String {
    updates.iter().map(|(name, v)| trf!("「{name}」{v}", "“{name}” {v}")).collect::<Vec<_>>().join(tr!("、", ", "))
}

/// After 全部更新: what was updated, what was not and why (those with the same reason together), and those whose update
/// is confirmed on its own.
pub fn updated_all(done: &[(String, Version)], failed: &[(String, String)], apart: &[String]) -> String {
    let mut out = Vec::new();
    if !done.is_empty() {
        out.push(trf!("已更新：{}。", "Updated: {}.", each_with_version(done)));
    }
    let mut reasons: Vec<(&str, String)> = Vec::new();
    for (name, why) in failed {
        match reasons.iter_mut().find(|(r, _)| r == why) {
            Some((_, names)) => names.push_str(&trf!("「{name}」", ", “{name}”")),
            None => reasons.push((why, trf!("「{name}」", "“{name}”"))),
        }
    }
    for (why, names) in reasons {
        out.push(trf!(zh: ("{names}没有更新：{}。", why.trim_end_matches('。')), en: ("Not updated: {names}. {why}")));
    }
    if !apart.is_empty() {
        let names: Vec<String> = apart.iter().map(|name| trf!("「{name}」", "“{name}”")).collect();
        out.push(trf!(zh: ("{}需要选中后单独更新。", names.concat()), en: ("To update these, select each one separately: {}.", names.join(", "))));
    }
    out.join(gap())
}

pub fn removed(name: &str) -> String {
    trf!("已移除「{name}」。", "Removed “{name}”.")
}

pub fn package_refused(why: &str) -> String {
    trf!("扩展包不符合要求，没有安装：{why}", "The extension wasn’t installed because its package doesn’t meet the requirements: {why}")
}

pub fn install_failed(why: &str) -> String {
    trf!("安装失败，已恢复原状：{why}", "The extension couldn’t be installed, and all changes were undone: {why}")
}

pub fn remove_failed(why: &str) -> String {
    trf!("移除失败：{why}", "The extension couldn’t be removed: {why}")
}

pub fn remove(name: &str) -> String {
    trf!("移除「{name}」？", "Remove “{name}”?")
}

pub fn confirm_remove(name: &str) -> String {
    trf!("确定移除「{name}」？它的文件和设置都会删除。", "Remove “{name}”? Its files and settings will be deleted.")
}

/// Before the removal of one that says something of its own first, in a window of its own.
pub fn asked_there(name: &str) -> String {
    trf!("请在「{name}」打开的窗口里确认。", "Continue in the window that “{name}” opened.")
}

/// To go on without it, when there is no such window, say.
pub const WAIT_NO_LONGER: Text = Text::new("不再等待", "Stop Waiting");

/// It is to go, and another step is under way.
pub fn goes_next(name: &str) -> String {
    trf!("其他操作完成后移除「{name}」。", "“{name}” will be removed when the other tasks are done.")
}

/// It could not say it; `told` is what its manifest has for that.
pub fn unheard(name: &str, told: &str) -> String {
    sentences([&*trf!("「{name}」没有回应，无法由它自己说明移除后会留下什么。", "“{name}” didn’t respond, so it can’t explain what stays behind after it’s removed."), told, &*trf!("仍要移除「{name}」？它的文件和设置都会删除。", "Remove “{name}” anyway? Its files and settings will be deleted.")])
}

/// The same, asked while FinalTools is uninstalled.
pub fn unheard_uninstall(name: &str, told: &str) -> String {
    sentences([&*trf!("扩展「{name}」没有回应，无法由它自己说明移除后会留下什么。", "The extension “{name}” didn’t respond, so it can’t explain what stays behind after it’s removed."), told, tr!("仍要继续卸载 FinalTools？", "Continue uninstalling FinalTools?")])
}

pub fn not_removed(name: &str) -> String {
    trf!("没有移除「{name}」。", "“{name}” wasn’t removed.")
}

/// One that the person closes, since it is not ended for this while it runs.
pub fn close_to_remove(name: &str) -> String {
    trf!("「{name}」正在运行。请先完全退出它，再移除。", "“{name}” is running. Quit it completely, then remove it.")
}

pub fn close_to_update(name: &str) -> String {
    trf!("「{name}」正在运行，没有更新，现在的版本可以继续使用。请先完全退出它，再更新。", "“{name}” is running, so it wasn’t updated. You can keep using the current version. To update, quit it completely, then try again.")
}

pub fn close_to_uninstall(name: &str) -> String {
    trf!("扩展「{name}」正在运行。请先完全退出它，再点「重试」。", "The extension “{name}” is running. Quit it completely, then click Retry.")
}

/// `line`, one of those three, for one that may run in the background: there it has nothing but its icon in the taskbar.
pub fn or_in_the_taskbar(line: &str) -> String {
    trf!("{line}如果看不到它的窗口，它可能正在后台运行：请用任务栏右下角它的图标退出，图标可能收在隐藏的图标里。", "{line} If you don’t see its window, it may be running in the background: quit it from its icon at the right end of the taskbar, which may be among the hidden icons.")
}

/// The store lists an older version than the one installed.
pub fn version_installed_newer(installed: &Version, listed: &Version) -> String {
    trf!("已安装 {installed}，商店列出的是 {listed}", "Installed: {installed}. Listed in the store: {listed}")
}

/// A refresh failed with a list in hand: the list stays on the page, under this line.
pub fn refresh_failed(why: &str) -> String {
    trf!("刷新失败：{why}下面是上次获取的列表。", "The list couldn’t be refreshed: {why} The last loaded list is shown below.")
}

/// A new version runs all the time and the installed one does not: said before the update.
pub fn starts_to_stay(name: &str, v: &Version) -> String {
    trf!("「{name}」{v} 会在后台持续运行，当前版本不会。", "“{name}” {v} keeps running in the background. The current version doesn’t.")
}

/// A plug-in whose folder does not load, on the installed page.
pub fn broken_line(why: &str) -> String {
    trf!("无法加载：{why}", "Can’t be loaded: {why}")
}

/// What 更新 would install for a plug-in built for an earlier host API.
pub fn update_line(v: &Version) -> String {
    trf!("可以从商店更新到 {v}。", "You can update to {v} from the store.")
}

/// What 重新安装 would install for a plug-in whose folder does not load.
pub fn reinstall_line(v: &Version) -> String {
    trf!("可以从商店重新安装 {v}。", "You can reinstall {v} from the store.")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failed_refresh_says_what_is_shown() {
        assert_eq!(refresh_failed(UNREACHABLE.s()), "刷新失败：无法连接到 GitHub，未能获取扩展列表。下面是上次获取的列表。");
    }

    #[test]
    fn what_stays_out_is_named_and_the_rest_counted() {
        let names = |n: usize| (0..n).map(|n| n.to_string()).collect::<Vec<_>>();
        assert!(left_out(&names(2)).starts_with("不会装进去：「0」「1」。"));
        assert!(left_out(&names(7)).starts_with("不会装进去：「0」「1」「2」「3」「4」等 7 项。"));
        ft_common::lang::with(ft_common::lang::Lang::En, || assert!(left_out(&names(7)).starts_with("Not included: “0”, “1”, “2”, “3”, “4” and 2 more.")));
        for why in [Refusal::NoManifest, Refusal::NoEntry("a".into()), Refusal::Archive(zip::Refusal::NotZip), Refusal::Archive(zip::Refusal::Zip64), Refusal::Archive(zip::Refusal::TotalTooLarge), Refusal::Manifest("x".into())] {
            assert!(!own_refused(&why).is_empty());
        }
    }

    #[test]
    fn a_card_says_when_it_came() {
        let on = |date| came(date, "2027-01-01", None);
        assert_eq!([on("2027-01-01"), on("2026-12-31"), on("2026-12-05"), on("2027-01-03")], ["今天", "昨天", "12 月 5 日", "1 月 3 日"], "a day to come by its date");
        assert_eq!(came("2026-12-31", "2027-01-01", Some("0.4.0")), "昨天 · 版本 0.4.0");
        let v = Version { major: 0, minor: 4, patch: 1 };
        assert_eq!([version_brought(&v, Some("更快")), version_brought(&v, None)], ["版本 0.4.1：更快", "版本 0.4.1"]);
    }

    #[test]
    fn no_text_holds_a_line_break() {
        let v = Version { major: 0, minor: 1, patch: 0 };
        for t in [STORE, INSTALLED, SWITCH, SWITCH_NOTE, AUTO_UPDATE, AUTO_UPDATE_NOTE, STORE_OFF, STORE_TITLE, SEARCH, REFRESH, FRONT, ALL, OTHERS, SEE_ALL, SEE, PRIVACY, ABOUT, ALIKE, OPENS_WITH, NETWORK, ONLINE, OFFLINE, IN_BACKGROUND, STAYS_RUNNING, ENDS, SIZE, ALSO, TRY_ANOTHER, SHOW_ALL, GO_TO_STORE, VIEW, OPEN, IS_NEW, NEW_FEATURE, STORY, ALL_NEW, SEE_NEW, TODAY, YESTERDAY, EARLIER, NOTHING_NEW, BEFORE, NOW, CHANGED, HOW, IN_FULL, DETAILS, DOES, NEWS, THIS_UPDATE, TYPE_IT, ON_GITHUB, INSTALL, UPDATE, UPDATE_ALL, REMOVE, CONFIRM_REMOVE, CANCEL, ENABLE, KEYWORDS, SAVE_KEYWORDS, DEFAULT_KEYWORDS, CHECK_UPDATES, TRUST, SOURCE, LOADING, NOT_FETCHED, EMPTY_STORE, EMPTY_INSTALLED, MANAGE, RETRY, FETCHING, WAITING, BACKGROUND_TAG, UNREACHABLE, UNVERIFIABLE, NO_KEY, DEV_BUILD, BUSY, STILL_RUNS, OFF_STILL_RUNS, DATA_HELD, FOLDER_CHANGED, CHANGED_MEANWHILE, LIST_CHANGED, NEEDS_NEWER, HASH_FAILED, DOWNLOAD_FAILED, NOT_SAVED, RECORD_NOT_SAVED, KEYWORDS_LATER, KEYWORDS_REFUSED, INSTALLED_MARK, DISABLED_MARK, BROKEN_MARK, STATE_UNKNOWN_MARK, STATE_UNKNOWN, RECORD_UNKNOWN, BACKGROUND, NOT_UPDATED, OUTDATED_MARK, OUTDATED, HAND_MADE_MARK, HAND_MADE, ALLOW, REINSTALL, NOT_LISTED, NOT_IN_STORE, REINSTALL_NEEDS_LIST, DOWNLOAD_STOPPED, FROM_FILE, FROM_FILE_TITLE, FROM_FILE_NOTE, PICK_ZIP, PICK_FOLDER, ZIP_FILES, DROP_HERE, REPLACE, CLOSE, OWN_FILE, BACK_TO_STORE, ONE_AT_A_TIME, ONE_AT_A_TIME_NOTE] {
            assert!(!t.contains('\n') && !t.is_empty(), "{t:?}");
        }
        for t in [http(429), category(Category::Files).s().into(), category(Category::Ask).s().into(), category(Category::Media).s().into(), category(Category::System).s().into(), not_found("E"), found(2), updates(2), version_of("1"), listed(5, 0), ask(INSTALL.s(), "E"), try_it("e"), from_to(&v, &v), downloading("E"), waiting("E"), downloading_of("E", 1, 2), installing("E"), removing("E"), installed("E", &v), updated("E", &v), auto_updated(&[("E".into(), v)]), removed("E"), package_refused("x"), install_failed("x"), remove_failed("x"), confirm_remove("E"), starts_to_stay("E", &v), refresh_failed("x"), update_line(&v), version_installed_newer(&v, &v), broken_line("x"), reinstall_line(&v)] {
            assert!(!t.contains('\n') && !t.is_empty(), "{t:?}");
        }
        let (a, b, c) = (|| "A".to_string(), || "B".to_string(), || "C".to_string());
        assert_eq!(updated_all(&[(a(), v), (b(), v)], &[], &[]), "已更新：「A」0.1.0、「B」0.1.0。");
        assert_eq!(updated_all(&[(a(), v)], &[(b(), DOWNLOAD_FAILED.into()), (c(), DOWNLOAD_FAILED.into())], &[]), "已更新：「A」0.1.0。「B」「C」没有更新：下载扩展包失败。");
        assert_eq!(updated_all(&[], &[(a(), "x".into()), (b(), "y".into())], &[c()]), "「A」没有更新：x。「B」没有更新：y。「C」需要选中后单独更新。");
        assert_eq!(updated_all(&[], &[(a(), "路径不能是 ..".into())], &[]), "「A」没有更新：路径不能是 ..。", "no end of a sentence");
        ft_common::lang::with(ft_common::lang::Lang::En, || {
            assert_eq!(
                updated_all(&[(a(), v)], &[(b(), DOWNLOAD_FAILED.into()), (c(), DOWNLOAD_FAILED.into())], &["D".into(), "E".into()]),
                "Updated: “A” 0.1.0. Not updated: “B”, “C”. The extension package couldn’t be downloaded. To update these, select each one separately: “D”, “E”."
            );
            assert_eq!(updated_all(&[], &[(a(), "The path cannot be file.".into())], &[]), "Not updated: “A”. The path cannot be file.");
            assert_eq!(updated_all(&[], &[], &["D".into()]), "To update these, select each one separately: “D”.");
            assert_eq!((updated_all(&[(a(), v)], &[], &[]), listed(1, 180)), ("Updated: “A” 0.1.0.".into(), "1 extension · updated 3 min ago".into()));
            assert_eq!(day("2026-12-04"), "2026-12-04");
        });
        assert_eq!([size(1), size(518_144), size(1 << 20), size(3 << 19)], ["1 KB", "506 KB", "1.0 MB", "1.5 MB"]);
        assert_eq!((listed(5, 0), listed(2, 180)), ("5 个 · 刚刚更新".into(), "2 个 · 3 分钟前更新".into()));
        assert_eq!([day("2026-12-04"), day(""), day("soon")], ["2026 年 12 月 4 日", "", ""]);
        assert_eq!(["2026-02-29", "2026-13-01", "2026-12-4", "2026-12-04-1"].map(day), [""; 4]);
    }

    #[test]
    fn several_updates_are_listed_in_the_language_of_the_sentence() {
        let v = Version { major: 0, minor: 1, patch: 0 };
        let said = || auto_updated(&[("A".into(), v), ("B".into(), v)]);
        assert_eq!(said(), "已自动更新：「A」0.1.0、「B」0.1.0。");
        assert_eq!(ft_common::lang::with(ft_common::lang::Lang::En, said), "Updated automatically: “A” 0.1.0, “B” 0.1.0.");
    }
}
