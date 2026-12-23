//! Every text the store shows, in the project's interface language and its house style (「」 around names).

use ft_plugin_core::manifest::Files;
use ft_plugin_core::version::Version;

/// The two pages under 插件.
pub const STORE: &str = "商店";
pub const INSTALLED: &str = "已安装";

/// The store switch on 常规 and the line under it.
pub const SWITCH: &str = "允许连接插件商店";
pub const SWITCH_NOTE: &str = "打开商店页、点击「刷新」、检查插件更新、安装插件，或启动时补装安装程序里选的插件，会连接 GitHub 获取插件列表与插件包，不上报任何使用情况。关闭后不会连接插件商店。";
pub const STORE_OFF: &str = "已关闭「允许连接插件商店」，不会连接商店。可在「设置 › 常规」开启。";

pub const SEARCH: &str = "搜索插件";
pub const REFRESH: &str = "刷新";
pub const INSTALL: &str = "安装";
pub const UPDATE: &str = "更新";
pub const REMOVE: &str = "移除…";
pub const CONFIRM_REMOVE: &str = "移除";
pub const CANCEL: &str = "取消";
pub const CONFIRM_UPDATE: &str = "确认更新";
pub const ENABLE: &str = "启用";
pub const DISABLE: &str = "停用";
pub const KEYWORDS: &str = "触发关键字（用空格分隔）";
pub const SAVE_KEYWORDS: &str = "保存关键字";
pub const DEFAULT_KEYWORDS: &str = "恢复默认关键字";
pub const CHECK_UPDATES: &str = "检查插件更新";
pub const SANDBOX: &str = "插件在沙盒中运行，只能读取你交给它的文件。";
pub const SOURCE: &str = "来源：GitHub 上的 finalseries/FinalTools-plugins，由 FinalTools 的发布密钥签名。";

pub const LOADING: &str = "正在获取插件列表…";
pub const NOT_FETCHED: &str = "尚未获取插件列表。";
pub const EMPTY_STORE: &str = "商店里还没有插件。";
pub const NO_MATCH: &str = "没有匹配的插件。";
pub const EMPTY_INSTALLED: &str = "还没有安装插件。";
pub const PICK_ONE: &str = "在列表里选一个插件查看详情。";
pub const UNREACHABLE: &str = "无法连接到 GitHub，未能获取插件列表。";
pub const UNVERIFIABLE: &str = "插件列表无法验证，已忽略。";
pub const NO_KEY: &str = "此版本没有内置验证密钥，无法使用插件商店。";
pub const DEV_BUILD: &str = "开发版本不连接插件商店。";
pub const BUSY: &str = "请等待当前操作完成。";
pub const LIST_CHANGED: &str = "插件列表已变化，请重新查看后再安装。";
pub const NEEDS_NEWER: &str = "需要更新 FinalTools 才能安装此插件。";
pub const HASH_FAILED: &str = "下载的插件包校验失败，已删除。";
pub const DOWNLOAD_FAILED: &str = "下载插件包失败。";
pub const NOT_SAVED: &str = "设置未保存。";
pub const RECORD_NOT_SAVED: &str = "插件设置未能写入文件。";
/// The plug-in's installation could not be read when its keywords were saved: nothing saved.
pub const KEYWORDS_LATER: &str = "暂时无法读取插件文件夹，关键字未保存，请稍后再试。";
pub const KEYWORDS_REFUSED: &str = "关键字须为 1 到 8 个，每个不超过 32 个字符，不含空格，互不重复。";
pub const INSTALLED_MARK: &str = "已安装";
pub const UPDATE_MARK: &str = "可更新";
pub const DISABLED_MARK: &str = "已停用";
pub const BROKEN_MARK: &str = "无法加载";
/// The list of plug-ins turned off could not be read: a plug-in is shown neither on nor off.
pub const STATE_UNKNOWN_MARK: &str = "状态未知";
pub const STATE_UNKNOWN: &str = "无法读取停用列表，插件的启用状态未知，暂时不能启用或停用。";
/// `plugins.json` could not be read at the start: nothing is known of the settings, so the store stays off and
/// nothing is written over the file.
pub const RECORD_UNKNOWN: &str = "无法读取插件设置文件：本次不连接插件商店，也不保存插件设置。";
pub const REINSTALL: &str = "重新安装";
pub const NOT_LISTED: &str = "商店列表里没有这个插件。";
pub const NOT_IN_STORE: &str = "商店列表里没有这个插件，无法重新安装；可以移除它。";
pub const REINSTALL_NEEDS_LIST: &str = "获取插件列表后可以重新安装（点击「检查插件更新」）；也可以移除它。";
pub const DOWNLOAD_STOPPED: &str = "已停止下载插件包。";
pub const NO_PERMISSIONS: &str = "权限：无（不读取文件，不联网）";

pub fn http(status: u32) -> String {
    format!("未能获取插件列表：GitHub 返回了 {status}。")
}

pub fn fetched(age_secs: u64) -> String {
    format!("插件列表已更新（{}）。", ft_update_core::text::age(age_secs))
}

pub fn downloading(name: &str) -> String {
    format!("正在下载「{name}」…")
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

pub fn version_line(v: &Version) -> String {
    format!("版本 {v}")
}

pub fn version_update_line(installed: &Version, available: &Version) -> String {
    format!("已安装 {installed}，可更新到 {available}")
}

/// The store lists an older version than the one installed.
pub fn version_installed_newer(installed: &Version, listed: &Version) -> String {
    format!("已安装 {installed}，商店列出的是 {listed}")
}

pub fn author_line(author: &str) -> String {
    format!("作者：{author}")
}

pub fn keywords_line(keywords: &[String]) -> String {
    format!("触发关键字：{}", keywords.join("、"))
}

/// A refresh failed with a list in hand: the list stays on the page, under this line.
pub fn refresh_failed(why: &str) -> String {
    format!("刷新失败：{why}下面是上次获取的列表。")
}

/// The permissions of the version an update brings, as the installed page shows them before 更新.
pub fn new_version_permissions(v: &Version, files: Files, net: &[String]) -> String {
    format!("新版本 {v} 的{}", permissions_line(files, net))
}

/// What a new version asks for beyond the installed one; shown, and confirmed, before the update.
pub fn added_permissions_line(files: Files, net: &[String]) -> String {
    format!("新版本新增的权限：{}", permission_parts(files, net).join("；"))
}

pub fn confirm_update(name: &str, v: &Version) -> String {
    format!("「{name}」{v} 要求比当前版本更多的权限，确定更新？")
}

fn permission_parts(files: Files, net: &[String]) -> Vec<String> {
    let mut parts = Vec::new();
    if files.read {
        parts.push("读取你交给它的文件".to_string());
    }
    if files.write {
        parts.push("在你同意的位置写出文件".to_string());
    }
    if !net.is_empty() {
        parts.push(format!("连接 {}", net.join("、")));
    }
    parts
}

/// What the plug-in may reach, as the person reads it before installing.
pub fn permissions_line(files: Files, net: &[String]) -> String {
    let parts = permission_parts(files, net);
    if parts.is_empty() {
        NO_PERMISSIONS.to_string()
    } else {
        format!("权限：{}", parts.join("；"))
    }
}

/// A plug-in whose folder does not load, on the installed page.
pub fn broken_line(why: &str) -> String {
    format!("无法加载：{why}")
}

/// What 重新安装 would install for a plug-in whose folder does not load.
pub fn reinstall_line(v: &Version) -> String {
    format!("可以从商店重新安装 {v}。")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn permissions_read_as_a_sentence() {
        assert_eq!(permissions_line(Files::default(), &[]), NO_PERMISSIONS);
        assert_eq!(permissions_line(Files { read: true, write: false }, &[]), "权限：读取你交给它的文件");
        assert_eq!(permissions_line(Files { read: true, write: true }, &["api.tinify.com".into()]), "权限：读取你交给它的文件；在你同意的位置写出文件；连接 api.tinify.com");
        assert_eq!(permissions_line(Files::default(), &["a.com".into(), "b.org".into()]), "权限：连接 a.com、b.org");
        let v = Version { major: 0, minor: 2, patch: 0 };
        assert_eq!(new_version_permissions(&v, Files { read: true, write: false }, &[]), "新版本 0.2.0 的权限：读取你交给它的文件");
        assert_eq!(new_version_permissions(&v, Files::default(), &[]), "新版本 0.2.0 的权限：无（不读取文件，不联网）");
        assert_eq!(added_permissions_line(Files { read: false, write: true }, &["c.com".into()]), "新版本新增的权限：在你同意的位置写出文件；连接 c.com");
        assert_eq!(refresh_failed(UNREACHABLE), "刷新失败：无法连接到 GitHub，未能获取插件列表。下面是上次获取的列表。");
    }

    #[test]
    fn no_text_holds_a_line_break() {
        let v = Version { major: 0, minor: 1, patch: 0 };
        for t in [STORE, INSTALLED, SWITCH, SWITCH_NOTE, STORE_OFF, SEARCH, REFRESH, INSTALL, UPDATE, REMOVE, CONFIRM_REMOVE, CANCEL, CONFIRM_UPDATE, ENABLE, DISABLE, KEYWORDS, SAVE_KEYWORDS, DEFAULT_KEYWORDS, CHECK_UPDATES, SANDBOX, SOURCE, LOADING, NOT_FETCHED, EMPTY_STORE, NO_MATCH, EMPTY_INSTALLED, PICK_ONE, UNREACHABLE, UNVERIFIABLE, NO_KEY, DEV_BUILD, BUSY, LIST_CHANGED, NEEDS_NEWER, HASH_FAILED, DOWNLOAD_FAILED, NOT_SAVED, RECORD_NOT_SAVED, KEYWORDS_LATER, KEYWORDS_REFUSED, INSTALLED_MARK, UPDATE_MARK, DISABLED_MARK, BROKEN_MARK, STATE_UNKNOWN_MARK, STATE_UNKNOWN, RECORD_UNKNOWN, NO_PERMISSIONS, REINSTALL, NOT_LISTED, NOT_IN_STORE, REINSTALL_NEEDS_LIST, DOWNLOAD_STOPPED] {
            assert!(!t.contains('\n') && !t.is_empty(), "{t:?}");
        }
        for t in [http(429), fetched(0), downloading("E"), installing("E"), removing("E"), installed("E", &v), updated("E", &v), removed("E"), package_refused("x"), install_failed("x"), remove_failed("x"), confirm_remove("E"), confirm_update("E", &v), refresh_failed("x"), new_version_permissions(&v, Files::default(), &[]), added_permissions_line(Files::default(), &["a.com".into()]), version_line(&v), version_update_line(&v, &v), version_installed_newer(&v, &v), author_line("A"), keywords_line(&["a".into(), "b".into()]), broken_line("x"), reinstall_line(&v)] {
            assert!(!t.contains('\n') && !t.is_empty(), "{t:?}");
        }
        assert_eq!(keywords_line(&["a".into(), "b".into()]), "触发关键字：a、b");
        assert_eq!(version_update_line(&v, &Version { major: 0, minor: 2, patch: 0 }), "已安装 0.1.0，可更新到 0.2.0");
    }
}
