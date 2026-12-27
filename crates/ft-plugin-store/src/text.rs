//! Every text the store shows, in the project's interface language and its house style (「」 around names).

use ft_common::lang::{gap, Text};
use ft_common::{tr, trf};
use ft_plugin_core::version::Version;

/// The two pages under 插件.
pub const STORE: Text = Text::new("商店", "Store");
pub const INSTALLED: Text = Text::new("已安装", "Installed");

/// The store switch on 常规 and the line under it.
pub const SWITCH: Text = Text::new("允许连接插件商店", "Allow connecting to the plug-in store");
pub const SWITCH_NOTE: Text = Text::new("打开商店、应用或插件的页面、点击「刷新」、检查插件更新、安装插件、自动更新插件，或启动时补装安装程序里选的插件，会连接 GitHub 获取插件列表、图标、截图与插件包，不上报任何使用情况。关闭后不会连接插件商店。", "Opening the store or the page of an app or plug-in, clicking “Refresh”, checking for plug-in updates, installing plug-ins, updating them automatically, or installing at startup the plug-ins chosen in the installer connects to GitHub for the plug-in list, icons, screenshots and packages. No usage is reported. When off, the plug-in store is never connected to.");
/// The switch under it, and its line.
pub const AUTO_UPDATE: Text = Text::new("自动更新插件", "Update plug-ins automatically");
pub const AUTO_UPDATE_NOTE: Text = Text::new("启动后和之后每 6 小时检查一次，在你离开键盘鼠标、插件没在使用时更新从商店安装的插件。新版本要改为在后台持续运行，或要在你接入的服务里做更多事时，仍由你在「已安装」确认。", "Checks after startup and every 6 hours, and updates plug-ins installed from the store while you are away from the keyboard and mouse and the plug-in is not in use. A new version that starts to run in the background, or that does more in the services you connected, still waits for you to confirm it under “Installed”.");
pub const STORE_OFF: Text = Text::new("已关闭「允许连接插件商店」，不会连接商店。可在「设置 › 常规」开启。", "“Allow connecting to the plug-in store” is off, so the store is not connected to. Turn it on under “Settings › General”.");

/// The store as the window's top row names it, and what its empty box says.
pub const STORE_TITLE: Text = Text::new("插件商店", "Plug-in store");
pub const SEARCH: Text = Text::new("搜索插件商店", "Search the plug-in store");
pub const REFRESH: Text = Text::new("刷新", "Refresh");
/// Which of its plug-ins the store lists.
pub const ALL: Text = Text::new("全部", "All");
pub const NOT_HERE: Text = Text::new("还没装的", "Not installed");
pub const ALL_HERE: Text = Text::new("商店里的插件都已安装。", "All plug-ins in the store are installed.");
/// The search over the installed plug-ins, and the names over their rows.
pub const FIND: Text = Text::new("搜索已安装", "Search installed");
pub const WITH_UPDATE: Text = Text::new("有更新", "Updates available");
pub const GO_TO_STORE: Text = Text::new("逛商店", "Browse the store");
/// To a plug-in's own page.
pub const VIEW: Text = Text::new("在商店查看", "View in store");
/// Brings the plug-in up in the input window.
pub const OPEN: Text = Text::new("打开", "Open");
/// On a plug-in's page.
pub const DOES: Text = Text::new("能做什么", "What it does");
pub const NEWS: Text = Text::new("更新内容", "What's new");
pub const THIS_UPDATE: Text = Text::new("这次更新了什么", "What's new in this update");
pub const TYPE_IT: Text = Text::new("在输入窗输入", "Type in the launcher");
pub const ON_GITHUB: Text = Text::new("在 GitHub 上查看 ↗", "View on GitHub ↗");
pub const INSTALL: Text = Text::new("安装", "Install");
pub const UPDATE: Text = Text::new("更新", "Update");
pub const UPDATE_ALL: Text = Text::new("全部更新", "Update all");
pub const REMOVE: Text = Text::new("移除…", "Remove…");
pub const CONFIRM_REMOVE: Text = Text::new("移除", "Remove");
pub const CANCEL: Text = Text::new("取消", "Cancel");
/// To a plug-in's row on 已安装.
pub const MANAGE: Text = Text::new("管理", "Manage");
pub const CLEAR_SEARCH: Text = Text::new("清空搜索", "Clear search");
pub const RETRY: Text = Text::new("重试", "Retry");
/// In place of 安装 on the row of the plug-in being fetched.
pub const FETCHING: Text = Text::new("下载中…", "Downloading…");
pub const ENABLE: Text = Text::new("启用", "Enable");
pub const KEYWORDS: Text = Text::new("触发关键字（用空格分隔）", "Keywords (separated by spaces)");
pub const SAVE_KEYWORDS: Text = Text::new("保存关键字", "Save keywords");
pub const DEFAULT_KEYWORDS: Text = Text::new("恢复默认关键字", "Restore default keywords");
pub const CHECK_UPDATES: Text = Text::new("检查插件更新", "Check for plug-in updates");
/// Before every install and update.
pub const TRUST: Text = Text::new("插件以你的身份运行，可以访问你的文件、网络和其他程序。请只安装你信任的插件。", "Plug-ins run as you and can reach your files, your network and your other programs. Install only the ones you trust.");
pub const BACKGROUND: Text = Text::new("此插件会在后台持续运行。", "This plug-in keeps running in the background.");
/// The switch of an installed plug-in that is made to.
pub const STAYS: Text = Text::new("在后台运行", "Run in background");
/// The switch of one that shows something at the end of the input row.
pub const IN_INPUT_ROW: Text = Text::new("在输入栏显示", "Show in the launcher's input row");
/// One that is to run all the time and does not: it crashed too often, or the person ended it.
pub const NOT_RUNNING: Text = Text::new("目前没有运行。从输入窗打开它，或重新启动 FinalTools，就会再次运行。", "Not running now. It runs again when you open it from the launcher or restart FinalTools.");
pub const END: Text = Text::new("结束", "End");
pub const SOURCE: Text = Text::new("来源：GitHub 上的 finalseries/FinalTools-plugins，由 FinalTools 的发布密钥签名。", "Source: finalseries/FinalTools-plugins on GitHub, signed with FinalTools' release key.");

pub const LOADING: Text = Text::new("正在获取插件列表…", "Getting the plug-in list…");
pub const NOT_FETCHED: Text = Text::new("尚未获取插件列表。", "The plug-in list has not been fetched yet.");
pub const EMPTY_STORE: Text = Text::new("商店里还没有插件。", "There are no plug-ins in the store yet.");
pub const NO_MATCH: Text = Text::new("没有匹配的插件。", "No matching plug-ins.");
pub const EMPTY_INSTALLED: Text = Text::new("还没有安装插件。", "No plug-ins installed yet.");
pub const UNREACHABLE: Text = Text::new("无法连接到 GitHub，未能获取插件列表。", "Could not connect to GitHub, so the plug-in list was not fetched.");
pub const UNVERIFIABLE: Text = Text::new("插件列表无法验证，已忽略。", "The plug-in list could not be verified and was ignored.");
pub const NO_KEY: Text = Text::new("此版本没有内置验证密钥，无法使用插件商店。", "This version has no built-in verification key and can't use the plug-in store.");
pub const DEV_BUILD: Text = Text::new("开发版本不连接插件商店。", "Development versions don't connect to the plug-in store.");
pub const BUSY: Text = Text::new("请等待当前操作完成。", "Wait for the current operation to finish.");
/// An install or a removal of a plug-in whose program could not be ended.
pub const STILL_RUNS: Text = Text::new("插件还没有退出，请稍后再试。", "The plug-in has not exited yet. Try again later.");
/// 停用 of one whose program could not be ended: it is off, and will not be started again.
pub const OFF_STILL_RUNS: Text = Text::new("插件已停用，但还没有退出。", "The plug-in is disabled but has not exited yet.");
/// 允许运行 of a folder that is not the one the page showed any more.
pub const FOLDER_CHANGED: Text = Text::new("插件文件夹已变化，请重新查看后再允许。", "The plug-in's folder has changed. Look at it again before allowing it.");
/// 全部更新 found the folder of one not as it was when the button was pressed: gone, or another.
pub const CHANGED_MEANWHILE: Text = Text::new("插件文件夹在此期间有变化。", "The plug-in's folder changed in the meantime.");
/// An install while the folder the plug-in worked in before it was removed cannot be put away.
pub const DATA_HELD: Text = Text::new("插件以前的数据还在使用中，请稍后再试。", "The plug-in's earlier data is still in use. Try again later.");
pub const LIST_CHANGED: Text = Text::new("插件列表已变化，请重新查看后再安装。", "The plug-in list has changed. Look at it again before installing.");
pub const NEEDS_NEWER: Text = Text::new("需要更新 FinalTools 才能安装此插件。", "Update FinalTools to install this plug-in.");
/// Listed, and still built for an earlier host API.
pub const NOT_UPDATED: Text = Text::new("插件尚未更新，暂时无法安装。", "This plug-in has not been updated yet and can't be installed for now.");
pub const HASH_FAILED: Text = Text::new("下载的插件包校验失败，已删除。", "The downloaded package did not pass verification and was deleted.");
pub const DOWNLOAD_FAILED: Text = Text::new("下载插件包失败。", "The plug-in package could not be downloaded.");
pub const NOT_SAVED: Text = Text::new("设置未保存。", "The setting was not saved.");
pub const RECORD_NOT_SAVED: Text = Text::new("插件设置未能写入文件。", "The plug-in settings could not be written to a file.");
/// The plug-in's installation could not be read when its keywords were saved: nothing saved.
pub const KEYWORDS_LATER: Text = Text::new("暂时无法读取插件文件夹，关键字未保存，请稍后再试。", "The plug-in's folder can't be read right now, so the keywords were not saved. Try again later.");
pub const KEYWORDS_REFUSED: Text = Text::new("关键字须为 1 到 8 个，每个不超过 32 个字符，不含空格，互不重复。", "Enter 1 to 8 different keywords of up to 32 characters each, without spaces inside them.");
pub const INSTALLED_MARK: Text = Text::new("已安装", "Installed");
/// Beside the name of one that runs all the time.
pub const BACKGROUND_TAG: Text = Text::new("后台常驻", "Runs in background");
pub const DISABLED_MARK: Text = Text::new("已停用", "Disabled");
pub const BROKEN_MARK: Text = Text::new("无法加载", "Can't be loaded");
/// Installed, and built for an earlier host API.
pub const OUTDATED_MARK: Text = Text::new("需要更新插件", "Plug-in update needed");
pub const OUTDATED: Text = Text::new("此插件是为旧版 FinalTools 制作的，更新后才能使用。它保存的数据会保留。", "This plug-in was made for an older FinalTools and works again after an update. The data it saved is kept.");
/// A folder the store did not make, until the person allows it once.
pub const HAND_MADE_MARK: Text = Text::new("尚未允许", "Not allowed yet");
pub const HAND_MADE: Text = Text::new("不是从商店安装。", "Not installed from the store.");
pub const ALLOW: Text = Text::new("允许运行", "Allow to run");
/// The list of plug-ins turned off could not be read: a plug-in is shown neither on nor off.
pub const STATE_UNKNOWN_MARK: Text = Text::new("状态未知", "Unknown");
pub const STATE_UNKNOWN: Text = Text::new("无法读取停用列表，插件的启用状态未知，暂时不能启用或停用。", "The list of disabled plug-ins can't be read, so it is not known which are enabled. They can't be enabled or disabled for now.");
/// `plugins.json` could not be read at the start: nothing is known of the settings, so the store stays off and
/// nothing is written over the file.
pub const RECORD_UNKNOWN: Text = Text::new("无法读取插件设置文件：本次不运行插件，不连接插件商店，也不保存插件设置。", "The plug-in settings file can't be read: this time no plug-ins are run, the store is not connected to, and plug-in settings are not saved.");
pub const REINSTALL: Text = Text::new("重新安装", "Reinstall");
pub const NOT_LISTED: Text = Text::new("商店列表里没有这个插件。", "This plug-in is not in the store's list.");
pub const NOT_IN_STORE: Text = Text::new("商店列表里没有这个插件，无法重新安装；可以移除它。", "This plug-in is not in the store's list and can't be reinstalled. You can remove it.");
pub const REINSTALL_NEEDS_LIST: Text = Text::new("获取插件列表后可以重新安装（点击「检查插件更新」）；也可以移除它。", "You can reinstall it once the plug-in list is fetched (click “Check for plug-in updates”), or remove it.");
pub const DOWNLOAD_STOPPED: Text = Text::new("已停止下载插件包。", "The plug-in download was stopped.");

/// An installed plug-in runs, with so many bytes of memory of its own, when that is known.
pub fn running(memory: Option<u64>) -> String {
    memory.map_or_else(|| tr!("正在运行。", "Running.").into(), |bytes| trf!("正在运行，占用内存 {:.1} MB。", "Running, using {:.1} MB of memory.", bytes as f64 / f64::from(1 << 20)))
}

pub fn http(status: u32) -> String {
    trf!("未能获取插件列表：GitHub 返回了 {status}。", "The plug-in list was not fetched: GitHub returned {status}.")
}

/// Over the store's rows: how many there are, and how fresh the list is.
pub fn listed(plugins: usize, age_secs: u64) -> String {
    trf!(zh: ("{plugins} 个 · {}更新", ft_update_core::text::age(age_secs)), en: ("{} · updated {}", ft_common::lang::count(plugins, "plug-in", "plug-ins"), ft_update_core::text::age(age_secs)))
}

/// The heading of what asks before an install, an update or a reinstall.
pub fn ask(verb: &str, name: &str) -> String {
    trf!("{verb}「{name}」？", "{verb} “{name}”?")
}

/// Before an update of an app to a version with more of the service's tools.
pub fn asks_for_more(name: &str, version: &Version) -> String {
    trf!("「{name}」{version} 会在你接入的服务里做更多事，更新后才能用到。", "“{name}” {version} does more in the services you connected. Update it to use that.")
}

/// Looking in the store for what is not installed.
pub fn find_in_store(what: &str) -> String {
    trf!("到商店找「{what}」", "Look for “{what}” in the store")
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

/// One of several fetched one after another: the how-manieth of how many.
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
        // The sentence ends after it. A “.” after no word is what it is about, as the end of a path.
        let word = |w: &&str| w.ends_with(|c: char| c.is_alphanumeric() || matches!(c, ')' | '”' | '’'));
        let why = tr!(why.trim_end_matches('。'), why.strip_suffix('.').filter(word).unwrap_or(why));
        out.push(trf!("{names}没有更新：{why}。", "Not updated: {names} ({why})."));
    }
    if !apart.is_empty() {
        let names: Vec<String> = apart.iter().map(|name| trf!("「{name}」", "“{name}”")).collect();
        out.push(trf!(zh: ("{}需要选中后单独更新。", names.concat()), en: ("To update separately, select: {}.", names.join(", "))));
    }
    out.join(gap())
}

pub fn removed(name: &str) -> String {
    trf!("已移除「{name}」。", "Removed “{name}”.")
}

pub fn package_refused(why: &str) -> String {
    trf!("插件包不符合要求，没有安装：{why}", "The plug-in package does not meet the requirements and was not installed: {why}")
}

pub fn install_failed(why: &str) -> String {
    trf!("安装失败，已恢复原状：{why}", "The installation failed and was undone: {why}")
}

pub fn remove_failed(why: &str) -> String {
    trf!("移除失败：{why}", "Could not remove it: {why}")
}

pub fn confirm_remove(name: &str) -> String {
    trf!("确定移除「{name}」？它的文件和设置都会删除。", "Remove “{name}”? Its files and settings will be deleted.")
}

/// The store lists an older version than the one installed.
pub fn version_installed_newer(installed: &Version, listed: &Version) -> String {
    trf!("已安装 {installed}，商店列出的是 {listed}", "Installed: {installed}. Listed in the store: {listed}")
}

/// A refresh failed with a list in hand: the list stays on the page, under this line.
pub fn refresh_failed(why: &str) -> String {
    trf!("刷新失败：{why}下面是上次获取的列表。", "The refresh failed: {why} The list below is the last one fetched.")
}

/// A new version runs all the time and the installed one does not: said before the update.
pub fn starts_to_stay(name: &str, v: &Version) -> String {
    trf!("「{name}」{v} 会在后台持续运行，当前版本不会。", "“{name}” {v} keeps running in the background; the current version does not.")
}

/// A plug-in whose folder does not load, on the installed page.
pub fn broken_line(why: &str) -> String {
    trf!("无法加载：{why}", "Can't be loaded: {why}")
}

/// What 更新 would install for a plug-in built for an earlier host API.
pub fn update_line(v: &Version) -> String {
    trf!("可以从商店更新到 {v}。", "It can be updated to {v} from the store.")
}

/// What 重新安装 would install for a plug-in whose folder does not load.
pub fn reinstall_line(v: &Version) -> String {
    trf!("可以从商店重新安装 {v}。", "{v} can be reinstalled from the store.")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failed_refresh_says_what_is_shown() {
        assert_eq!(refresh_failed(UNREACHABLE.s()), "刷新失败：无法连接到 GitHub，未能获取插件列表。下面是上次获取的列表。");
    }

    #[test]
    fn no_text_holds_a_line_break() {
        let v = Version { major: 0, minor: 1, patch: 0 };
        for t in [STORE, INSTALLED, SWITCH, SWITCH_NOTE, AUTO_UPDATE, AUTO_UPDATE_NOTE, STORE_OFF, STORE_TITLE, SEARCH, REFRESH, ALL, NOT_HERE, ALL_HERE, FIND, WITH_UPDATE, GO_TO_STORE, VIEW, OPEN, DOES, NEWS, THIS_UPDATE, TYPE_IT, ON_GITHUB, INSTALL, UPDATE, UPDATE_ALL, REMOVE, CONFIRM_REMOVE, CANCEL, ENABLE, KEYWORDS, SAVE_KEYWORDS, DEFAULT_KEYWORDS, CHECK_UPDATES, TRUST, SOURCE, LOADING, NOT_FETCHED, EMPTY_STORE, NO_MATCH, EMPTY_INSTALLED, MANAGE, CLEAR_SEARCH, RETRY, FETCHING, BACKGROUND_TAG, UNREACHABLE, UNVERIFIABLE, NO_KEY, DEV_BUILD, BUSY, STILL_RUNS, OFF_STILL_RUNS, DATA_HELD, FOLDER_CHANGED, CHANGED_MEANWHILE, LIST_CHANGED, NEEDS_NEWER, HASH_FAILED, DOWNLOAD_FAILED, NOT_SAVED, RECORD_NOT_SAVED, KEYWORDS_LATER, KEYWORDS_REFUSED, INSTALLED_MARK, DISABLED_MARK, BROKEN_MARK, STATE_UNKNOWN_MARK, STATE_UNKNOWN, RECORD_UNKNOWN, BACKGROUND, NOT_UPDATED, OUTDATED_MARK, OUTDATED, HAND_MADE_MARK, HAND_MADE, ALLOW, REINSTALL, NOT_LISTED, NOT_IN_STORE, REINSTALL_NEEDS_LIST, DOWNLOAD_STOPPED] {
            assert!(!t.contains('\n') && !t.is_empty(), "{t:?}");
        }
        for t in [http(429), listed(5, 0), ask(INSTALL.s(), "E"), find_in_store("x"), try_it("e"), from_to(&v, &v), downloading("E"), downloading_of("E", 1, 2), installing("E"), removing("E"), installed("E", &v), updated("E", &v), auto_updated(&[("E".into(), v)]), removed("E"), package_refused("x"), install_failed("x"), remove_failed("x"), confirm_remove("E"), starts_to_stay("E", &v), refresh_failed("x"), update_line(&v), version_installed_newer(&v, &v), broken_line("x"), reinstall_line(&v)] {
            assert!(!t.contains('\n') && !t.is_empty(), "{t:?}");
        }
        assert_eq!(auto_updated(&[("A".into(), v), ("B".into(), v)]), "已自动更新：「A」0.1.0、「B」0.1.0。");
        let (a, b, c) = (|| "A".to_string(), || "B".to_string(), || "C".to_string());
        assert_eq!(updated_all(&[(a(), v), (b(), v)], &[], &[]), "已更新：「A」0.1.0、「B」0.1.0。");
        assert_eq!(updated_all(&[(a(), v)], &[(b(), DOWNLOAD_FAILED.into()), (c(), DOWNLOAD_FAILED.into())], &[]), "已更新：「A」0.1.0。「B」「C」没有更新：下载插件包失败。");
        assert_eq!(updated_all(&[], &[(a(), "x".into()), (b(), "y".into())], &[c()]), "「A」没有更新：x。「B」没有更新：y。「C」需要选中后单独更新。");
        assert_eq!(updated_all(&[], &[(a(), "路径不能是 ..".into())], &[]), "「A」没有更新：路径不能是 ..。", "no end of a sentence");
        ft_common::lang::with(ft_common::lang::Lang::En, || {
            assert_eq!(
                updated_all(&[(a(), v)], &[(b(), DOWNLOAD_FAILED.into()), (c(), DOWNLOAD_FAILED.into())], &["D".into(), "E".into()]),
                "Updated: “A” 0.1.0. Not updated: “B”, “C” (The plug-in package could not be downloaded). To update separately, select: “D”, “E”."
            );
            for path in [".", "..", r"a\."] {
                assert_eq!(updated_all(&[], &[(a(), format!("The path cannot be {path}"))], &[]), format!("Not updated: “A” (The path cannot be {path})."));
            }
            assert_eq!(updated_all(&[], &[], &["D".into()]), "To update separately, select: “D”.");
            assert_eq!((updated_all(&[(a(), v)], &[], &[]), listed(1, 180)), ("Updated: “A” 0.1.0.".into(), "1 plug-in · updated 3 min ago".into()));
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
