//! Every text the update shows, in the project's interface language and its house style (「」 around names).

use crate::version::Version;

/// The two switches of the 常规 page and the line under them.
pub const AUTO_CHECK: &str = "自动检查更新";
pub const INSTALL_ON_EXIT: &str = "退出时自动安装更新";
pub const SWITCHES_NOTE: &str = "检查更新时只连接 GitHub 获取版本信息，不上报任何使用情况；发现新版本会在后台下载并校验。关闭「自动检查更新」后不会发出任何网络请求。";

/// The 关于 page: the line that replaces 本程序不联网, the buttons and the status.
pub const ABOUT_NOTE: &str = "本程序只在检查更新时连接 GitHub 获取版本信息，不上报使用情况。";
pub const CHECK: &str = "检查更新";
pub const INSTALL: &str = "重新启动以更新";
pub const OPEN_PAGE: &str = "打开下载页面";
pub const NEVER: &str = "尚未检查过更新。";
pub const CHECKING: &str = "正在检查更新…";
pub const UNREACHABLE: &str = "上次检查失败：无法连接到 GitHub。";
pub const UNVERIFIABLE: &str = "更新信息无法验证，没有下载。请到下载页面手动更新。";
pub const NO_KEY: &str = "此版本没有内置验证密钥，无法自动更新。请到下载页面手动更新。";
pub const HASH_FAILED: &str = "下载的更新文件校验失败，已删除。请到下载页面手动更新。";
pub const DOWNLOAD_FAILED: &str = "下载更新失败。";
pub const DOWNLOAD_GAVE_UP: &str = "多次下载更新失败，已停止自动重试。请到下载页面手动更新。";
pub const INSTALL_FAILED: &str = "更新安装失败，请查看日志或手动更新。";
pub const NOT_INSTALLED: &str = "此副本不是用安装程序安装的，不会自动安装更新。";
pub const AUTO_SOON: &str = "将在后台自动下载。";
pub const CLICK_TO_INSTALL: &str = "点击「重新启动以更新」下载并安装。";
pub const RESTART_OR_EXIT: &str = "点击「重新启动以更新」立即安装，或在退出 FinalTools 时自动安装。";
pub const RESTART_ONLY: &str = "点击「重新启动以更新」安装。";
/// A development build: nothing of the update reaches a network.
pub const DEV_BUILD: &str = "开发版本不检查更新。正式版本见下载页面。";
/// Before the status line while `update.json` could not be written.
pub const RECORD_NOT_SAVED: &str = "更新状态未能写入文件。";
pub const OPENED: &str = "已在浏览器中打开下载页面。";
pub const OPEN_FAILED: &str = "无法打开浏览器。";

pub fn found(v: &Version) -> String {
    format!("发现新版本 {v}。")
}

/// What an earlier run found, not verified again in this one: the check confirms it, the page is the other way.
pub fn found_before(v: &Version) -> String {
    format!("上次检查发现新版本 {v}。点击「检查更新」确认后可安装。")
}

pub fn up_to_date(age_secs: u64) -> String {
    format!("已是最新版本（{}检查）。", age(age_secs))
}

pub fn failed_http(status: u32) -> String {
    format!("上次检查失败：GitHub 返回了 {status}。")
}

pub fn downloading(v: &Version) -> String {
    format!("正在下载 {v}…")
}

/// A downloaded and verified installer: what the person can do, with 退出时自动安装更新 on or off.
pub fn ready(v: &Version, on_exit: bool) -> String {
    format!("{v} 已下载。{}", if on_exit { RESTART_OR_EXIT } else { RESTART_ONLY })
}

pub fn installing(v: &Version) -> String {
    format!("正在安装 {v}，FinalTools 将重新启动。")
}

/// The tray notice when a new version is found and only told about (a copy that cannot install it).
pub fn notice(v: &Version) -> String {
    format!("FinalTools 有新版本 {v}，可在设置的「关于」页查看。")
}

/// The tray notice when a new version is downloaded and verified.
pub fn notice_ready(v: &Version) -> String {
    format!("FinalTools 新版本 {v} 已下载，可在设置的「关于」页重新启动以更新。")
}

/// How long ago, in round words: 刚刚, n 分钟前, n 小时前, n 天前.
pub fn age(secs: u64) -> String {
    match secs {
        0..=59 => "刚刚".to_string(),
        60..=3599 => format!("{} 分钟前", secs / 60),
        3600..=86399 => format!("{} 小时前", secs / 3600),
        _ => format!("{} 天前", secs / 86400),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ages_round_down_to_the_largest_unit() {
        assert_eq!(age(0), "刚刚");
        assert_eq!(age(59), "刚刚");
        assert_eq!(age(60), "1 分钟前");
        assert_eq!(age(3599), "59 分钟前");
        assert_eq!(age(3600), "1 小时前");
        assert_eq!(age(86399), "23 小时前");
        assert_eq!(age(86400), "1 天前");
        assert_eq!(age(10 * 86400 + 5), "10 天前");
        assert_eq!(up_to_date(120), "已是最新版本（2 分钟前检查）。");
    }

    #[test]
    fn no_text_holds_a_line_break() {
        let v = Version { major: 0, minor: 1, patch: 1 };
        for t in [AUTO_CHECK, INSTALL_ON_EXIT, SWITCHES_NOTE, ABOUT_NOTE, CHECK, INSTALL, OPEN_PAGE, NEVER, CHECKING, UNREACHABLE, UNVERIFIABLE, NO_KEY, HASH_FAILED, DOWNLOAD_FAILED, DOWNLOAD_GAVE_UP, INSTALL_FAILED, NOT_INSTALLED, AUTO_SOON, CLICK_TO_INSTALL, RESTART_OR_EXIT, RESTART_ONLY, DEV_BUILD, RECORD_NOT_SAVED, OPENED, OPEN_FAILED] {
            assert!(!t.contains('\n') && !t.is_empty(), "{t:?}");
        }
        for t in [found(&v), found_before(&v), downloading(&v), ready(&v, true), ready(&v, false), installing(&v), notice(&v), notice_ready(&v), failed_http(429)] {
            assert!(!t.contains('\n') && t.contains("0.1.1") || t.contains("429"), "{t:?}");
        }
    }
}
