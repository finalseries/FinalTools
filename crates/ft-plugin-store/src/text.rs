//! Every text the store shows, in the project's interface language and its house style (「」 around names).

use ft_plugin_core::version::Version;

/// The two pages under 插件.
pub const STORE: &str = "商店";
pub const INSTALLED: &str = "已安装";

/// The store switch on 常规 and the line under it.
pub const SWITCH: &str = "允许连接插件商店";
pub const SWITCH_NOTE: &str = "打开商店、应用或插件的页面、点击「刷新」、检查插件更新、安装插件、自动更新插件，或启动时补装安装程序里选的插件，会连接 GitHub 获取插件列表、图标、截图与插件包，不上报任何使用情况。关闭后不会连接插件商店。";
/// The switch under it, and its line.
pub const AUTO_UPDATE: &str = "自动更新插件";
pub const AUTO_UPDATE_NOTE: &str = "启动后和之后每 6 小时检查一次，在你离开键盘鼠标、插件没在使用时更新从商店安装的插件。新版本要改为在后台持续运行，或要在你接入的服务里做更多事时，仍由你在「已安装」确认。";
pub const STORE_OFF: &str = "已关闭「允许连接插件商店」，不会连接商店。可在「设置 › 常规」开启。";

/// The store as the window's top row names it, and what its empty box says.
pub const STORE_TITLE: &str = "插件商店";
pub const SEARCH: &str = "搜索插件商店";
pub const REFRESH: &str = "刷新";
/// Which of its plug-ins the store lists.
pub const ALL: &str = "全部";
pub const NOT_HERE: &str = "还没装的";
pub const ALL_HERE: &str = "商店里的插件都已安装。";
/// The search over the installed plug-ins, and the names over their rows.
pub const FIND: &str = "搜索已安装";
pub const WITH_UPDATE: &str = "有更新";
pub const GO_TO_STORE: &str = "逛商店";
/// To a plug-in's own page.
pub const VIEW: &str = "在商店查看";
/// Brings the plug-in up in the input window.
pub const OPEN: &str = "打开";
/// On a plug-in's page.
pub const DOES: &str = "能做什么";
pub const NEWS: &str = "更新内容";
pub const THIS_UPDATE: &str = "这次更新了什么";
pub const TYPE_IT: &str = "在输入窗输入";
pub const ON_GITHUB: &str = "在 GitHub 上查看 ↗";
pub const INSTALL: &str = "安装";
pub const UPDATE: &str = "更新";
pub const UPDATE_ALL: &str = "全部更新";
pub const REMOVE: &str = "移除…";
pub const CONFIRM_REMOVE: &str = "移除";
pub const CANCEL: &str = "取消";
/// To a plug-in's row on 已安装.
pub const MANAGE: &str = "管理";
pub const CLEAR_SEARCH: &str = "清空搜索";
pub const RETRY: &str = "重试";
/// In place of 安装 on the row of the plug-in being fetched.
pub const FETCHING: &str = "下载中…";
pub const ENABLE: &str = "启用";
pub const KEYWORDS: &str = "触发关键字（用空格分隔）";
pub const SAVE_KEYWORDS: &str = "保存关键字";
pub const DEFAULT_KEYWORDS: &str = "恢复默认关键字";
pub const CHECK_UPDATES: &str = "检查插件更新";
/// Before every install and update.
pub const TRUST: &str = "插件以你的身份运行，可以访问你的文件、网络和其他程序。请只安装你信任的插件。";
pub const BACKGROUND: &str = "此插件会在后台持续运行。";
/// The switch of an installed plug-in that is made to.
pub const STAYS: &str = "在后台运行";
/// The switch of one that shows something at the end of the input row.
pub const IN_INPUT_ROW: &str = "在输入栏显示";
/// One that is to run all the time and does not: it crashed too often, or the person ended it.
pub const NOT_RUNNING: &str = "目前没有运行。从输入窗打开它，或重新启动 FinalTools，就会再次运行。";
pub const END: &str = "结束";
pub const SOURCE: &str = "来源：GitHub 上的 finalseries/FinalTools-plugins，由 FinalTools 的发布密钥签名。";

pub const LOADING: &str = "正在获取插件列表…";
pub const NOT_FETCHED: &str = "尚未获取插件列表。";
pub const EMPTY_STORE: &str = "商店里还没有插件。";
pub const NO_MATCH: &str = "没有匹配的插件。";
pub const EMPTY_INSTALLED: &str = "还没有安装插件。";
pub const UNREACHABLE: &str = "无法连接到 GitHub，未能获取插件列表。";
pub const UNVERIFIABLE: &str = "插件列表无法验证，已忽略。";
pub const NO_KEY: &str = "此版本没有内置验证密钥，无法使用插件商店。";
pub const DEV_BUILD: &str = "开发版本不连接插件商店。";
pub const BUSY: &str = "请等待当前操作完成。";
/// An install or a removal of a plug-in whose program could not be ended.
pub const STILL_RUNS: &str = "插件还没有退出，请稍后再试。";
/// 停用 of one whose program could not be ended: it is off, and will not be started again.
pub const OFF_STILL_RUNS: &str = "插件已停用，但还没有退出。";
/// 允许运行 of a folder that is not the one the page showed any more.
pub const FOLDER_CHANGED: &str = "插件文件夹已变化，请重新查看后再允许。";
/// 全部更新 found the folder of one not as it was when the button was pressed: gone, or another.
pub const CHANGED_MEANWHILE: &str = "插件文件夹在此期间有变化。";
/// An install while the folder the plug-in worked in before it was removed cannot be put away.
pub const DATA_HELD: &str = "插件以前的数据还在使用中，请稍后再试。";
pub const LIST_CHANGED: &str = "插件列表已变化，请重新查看后再安装。";
pub const NEEDS_NEWER: &str = "需要更新 FinalTools 才能安装此插件。";
/// Listed, and still built for an earlier host API.
pub const NOT_UPDATED: &str = "插件尚未更新，暂时无法安装。";
pub const HASH_FAILED: &str = "下载的插件包校验失败，已删除。";
pub const DOWNLOAD_FAILED: &str = "下载插件包失败。";
pub const NOT_SAVED: &str = "设置未保存。";
pub const RECORD_NOT_SAVED: &str = "插件设置未能写入文件。";
/// The plug-in's installation could not be read when its keywords were saved: nothing saved.
pub const KEYWORDS_LATER: &str = "暂时无法读取插件文件夹，关键字未保存，请稍后再试。";
pub const KEYWORDS_REFUSED: &str = "关键字须为 1 到 8 个，每个不超过 32 个字符，不含空格，互不重复。";
pub const INSTALLED_MARK: &str = "已安装";
/// Beside the name of one that runs all the time.
pub const BACKGROUND_TAG: &str = "后台常驻";
pub const DISABLED_MARK: &str = "已停用";
pub const BROKEN_MARK: &str = "无法加载";
/// Installed, and built for an earlier host API.
pub const OUTDATED_MARK: &str = "需要更新插件";
pub const OUTDATED: &str = "此插件是为旧版 FinalTools 制作的，更新后才能使用。它保存的数据会保留。";
/// A folder the store did not make, until the person allows it once.
pub const HAND_MADE_MARK: &str = "尚未允许";
pub const HAND_MADE: &str = "不是从商店安装。";
pub const ALLOW: &str = "允许运行";
/// The list of plug-ins turned off could not be read: a plug-in is shown neither on nor off.
pub const STATE_UNKNOWN_MARK: &str = "状态未知";
pub const STATE_UNKNOWN: &str = "无法读取停用列表，插件的启用状态未知，暂时不能启用或停用。";
/// `plugins.json` could not be read at the start: nothing is known of the settings, so the store stays off and
/// nothing is written over the file.
pub const RECORD_UNKNOWN: &str = "无法读取插件设置文件：本次不运行插件，不连接插件商店，也不保存插件设置。";
pub const REINSTALL: &str = "重新安装";
pub const NOT_LISTED: &str = "商店列表里没有这个插件。";
pub const NOT_IN_STORE: &str = "商店列表里没有这个插件，无法重新安装；可以移除它。";
pub const REINSTALL_NEEDS_LIST: &str = "获取插件列表后可以重新安装（点击「检查插件更新」）；也可以移除它。";
pub const DOWNLOAD_STOPPED: &str = "已停止下载插件包。";

/// An installed plug-in runs, with so many bytes of memory of its own, when that is known.
pub fn running(memory: Option<u64>) -> String {
    memory.map_or_else(|| "正在运行。".into(), |bytes| format!("正在运行，占用内存 {:.1} MB。", bytes as f64 / f64::from(1 << 20)))
}

pub fn http(status: u32) -> String {
    format!("未能获取插件列表：GitHub 返回了 {status}。")
}

/// Over the store's rows: how many there are, and how fresh the list is.
pub fn listed(plugins: usize, age_secs: u64) -> String {
    format!("{plugins} 个 · {}更新", ft_update_core::text::age(age_secs))
}

/// The heading of what asks before an install, an update or a reinstall.
pub fn ask(verb: &str, name: &str) -> String {
    format!("{verb}「{name}」？")
}

/// Before an update of an app to a version with more of the service's tools.
pub fn asks_for_more(name: &str, version: &Version) -> String {
    format!("「{name}」{version} 会在你接入的服务里做更多事，更新后才能用到。")
}

/// Looking in the store for what is not installed.
pub fn find_in_store(what: &str) -> String {
    format!("到商店找「{what}」")
}

/// `YYYY-MM-DD` as a day is written; empty for anything else, and for a day there is not in the calendar.
pub fn day(released: &str) -> String {
    if !crate::page::is_day(released) {
        return String::new();
    }
    let mut parts = released.split('-').map(|p| p.parse::<u32>().ok());
    match (parts.next().flatten(), parts.next().flatten(), parts.next().flatten()) {
        (Some(y), Some(m), Some(d)) => format!("{y} 年 {m} 月 {d} 日"),
        _ => String::new(),
    }
}

/// How a plug-in just installed is opened, after [`installed`] or [`updated`].
pub fn try_it(keyword: &str) -> String {
    format!("在输入窗输入「{keyword}」就能用。")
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
    format!("正在下载「{name}」…")
}

/// One of several fetched one after another: the how-manieth of how many.
pub fn downloading_of(name: &str, at: usize, of: usize) -> String {
    format!("正在下载「{name}」（{at} / {of}）…")
}

pub fn installing(name: &str) -> String {
    format!("正在安装「{name}」…")
}

pub fn removing(name: &str) -> String {
    format!("正在移除「{name}」…")
}

pub fn installed(name: &str, v: &Version) -> String {
    format!("已安装「{name}」{v}。")
}

pub fn updated(name: &str, v: &Version) -> String {
    format!("已将「{name}」更新到 {v}。")
}

/// After updates nobody asked for, each with its version.
pub fn auto_updated(updates: &[(String, Version)]) -> String {
    format!("已自动更新：{}。", each_with_version(updates))
}

fn each_with_version(updates: &[(String, Version)]) -> String {
    updates.iter().map(|(name, v)| format!("「{name}」{v}")).collect::<Vec<_>>().join("、")
}

/// After 全部更新: what was updated, what was not and why (those with the same reason together), and those whose update
/// is confirmed on its own.
pub fn updated_all(done: &[(String, Version)], failed: &[(String, String)], apart: &[String]) -> String {
    let mut out = if done.is_empty() { String::new() } else { format!("已更新：{}。", each_with_version(done)) };
    let mut reasons: Vec<(&str, String)> = Vec::new();
    for (name, why) in failed {
        match reasons.iter_mut().find(|(r, _)| r == why) {
            Some((_, names)) => names.push_str(&format!("「{name}」")),
            None => reasons.push((why, format!("「{name}」"))),
        }
    }
    for (why, names) in reasons {
        out.push_str(&format!("{names}没有更新：{}。", why.trim_end_matches('。')));
    }
    if !apart.is_empty() {
        out.push_str(&format!("{}需要选中后单独更新。", apart.iter().map(|name| format!("「{name}」")).collect::<String>()));
    }
    out
}

pub fn removed(name: &str) -> String {
    format!("已移除「{name}」。")
}

pub fn package_refused(why: &str) -> String {
    format!("插件包不符合要求，没有安装：{why}")
}

pub fn install_failed(why: &str) -> String {
    format!("安装失败，已恢复原状：{why}")
}

pub fn remove_failed(why: &str) -> String {
    format!("移除失败：{why}")
}

pub fn confirm_remove(name: &str) -> String {
    format!("确定移除「{name}」？它的文件和设置都会删除。")
}

/// The store lists an older version than the one installed.
pub fn version_installed_newer(installed: &Version, listed: &Version) -> String {
    format!("已安装 {installed}，商店列出的是 {listed}")
}

/// A refresh failed with a list in hand: the list stays on the page, under this line.
pub fn refresh_failed(why: &str) -> String {
    format!("刷新失败：{why}下面是上次获取的列表。")
}

/// A new version runs all the time and the installed one does not: said before the update.
pub fn starts_to_stay(name: &str, v: &Version) -> String {
    format!("「{name}」{v} 会在后台持续运行，当前版本不会。")
}

/// A plug-in whose folder does not load, on the installed page.
pub fn broken_line(why: &str) -> String {
    format!("无法加载：{why}")
}

/// What 更新 would install for a plug-in built for an earlier host API.
pub fn update_line(v: &Version) -> String {
    format!("可以从商店更新到 {v}。")
}

/// What 重新安装 would install for a plug-in whose folder does not load.
pub fn reinstall_line(v: &Version) -> String {
    format!("可以从商店重新安装 {v}。")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failed_refresh_says_what_is_shown() {
        assert_eq!(refresh_failed(UNREACHABLE), "刷新失败：无法连接到 GitHub，未能获取插件列表。下面是上次获取的列表。");
    }

    #[test]
    fn no_text_holds_a_line_break() {
        let v = Version { major: 0, minor: 1, patch: 0 };
        for t in [STORE, INSTALLED, SWITCH, SWITCH_NOTE, AUTO_UPDATE, AUTO_UPDATE_NOTE, STORE_OFF, STORE_TITLE, SEARCH, REFRESH, ALL, NOT_HERE, ALL_HERE, FIND, WITH_UPDATE, GO_TO_STORE, VIEW, OPEN, DOES, NEWS, THIS_UPDATE, TYPE_IT, ON_GITHUB, INSTALL, UPDATE, UPDATE_ALL, REMOVE, CONFIRM_REMOVE, CANCEL, ENABLE, KEYWORDS, SAVE_KEYWORDS, DEFAULT_KEYWORDS, CHECK_UPDATES, TRUST, SOURCE, LOADING, NOT_FETCHED, EMPTY_STORE, NO_MATCH, EMPTY_INSTALLED, MANAGE, CLEAR_SEARCH, RETRY, FETCHING, BACKGROUND_TAG, UNREACHABLE, UNVERIFIABLE, NO_KEY, DEV_BUILD, BUSY, STILL_RUNS, OFF_STILL_RUNS, DATA_HELD, FOLDER_CHANGED, CHANGED_MEANWHILE, LIST_CHANGED, NEEDS_NEWER, HASH_FAILED, DOWNLOAD_FAILED, NOT_SAVED, RECORD_NOT_SAVED, KEYWORDS_LATER, KEYWORDS_REFUSED, INSTALLED_MARK, DISABLED_MARK, BROKEN_MARK, STATE_UNKNOWN_MARK, STATE_UNKNOWN, RECORD_UNKNOWN, BACKGROUND, NOT_UPDATED, OUTDATED_MARK, OUTDATED, HAND_MADE_MARK, HAND_MADE, ALLOW, REINSTALL, NOT_LISTED, NOT_IN_STORE, REINSTALL_NEEDS_LIST, DOWNLOAD_STOPPED] {
            assert!(!t.contains('\n') && !t.is_empty(), "{t:?}");
        }
        for t in [http(429), listed(5, 0), ask(INSTALL, "E"), find_in_store("x"), try_it("e"), from_to(&v, &v), downloading("E"), downloading_of("E", 1, 2), installing("E"), removing("E"), installed("E", &v), updated("E", &v), auto_updated(&[("E".into(), v)]), removed("E"), package_refused("x"), install_failed("x"), remove_failed("x"), confirm_remove("E"), starts_to_stay("E", &v), refresh_failed("x"), update_line(&v), version_installed_newer(&v, &v), broken_line("x"), reinstall_line(&v)] {
            assert!(!t.contains('\n') && !t.is_empty(), "{t:?}");
        }
        assert_eq!(auto_updated(&[("A".into(), v), ("B".into(), v)]), "已自动更新：「A」0.1.0、「B」0.1.0。");
        let (a, b, c) = (|| "A".to_string(), || "B".to_string(), || "C".to_string());
        assert_eq!(updated_all(&[(a(), v), (b(), v)], &[], &[]), "已更新：「A」0.1.0、「B」0.1.0。");
        assert_eq!(updated_all(&[(a(), v)], &[(b(), DOWNLOAD_FAILED.into()), (c(), DOWNLOAD_FAILED.into())], &[]), "已更新：「A」0.1.0。「B」「C」没有更新：下载插件包失败。");
        assert_eq!(updated_all(&[], &[(a(), "x".into()), (b(), "y".into())], &[c()]), "「A」没有更新：x。「B」没有更新：y。「C」需要选中后单独更新。");
        assert_eq!([size(1), size(518_144), size(1 << 20), size(3 << 19)], ["1 KB", "506 KB", "1.0 MB", "1.5 MB"]);
        assert_eq!((listed(5, 0), listed(2, 180)), ("5 个 · 刚刚更新".into(), "2 个 · 3 分钟前更新".into()));
        assert_eq!([day("2026-12-04"), day(""), day("soon")], ["2026 年 12 月 4 日", "", ""]);
        assert_eq!(["2026-02-29", "2026-13-01", "2026-12-4", "2026-12-04-1"].map(day), [""; 4]);
    }
}
