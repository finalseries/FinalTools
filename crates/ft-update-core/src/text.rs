//! Every text the update shows, in both interface languages and the house style of each (「」 or “” around names).
//! No text ends with a space: whoever puts two sentences together puts `lang::gap()` between them.

use ft_common::lang::{count, Text};
use ft_common::{tr, trf};
use crate::version::Version;

/// The two switches of the 常规 page and the line under them.
pub const AUTO_CHECK: Text = Text::new("自动检查更新", "Check for updates automatically");
pub const INSTALL_ON_EXIT: Text = Text::new("自动安装更新（闲置或退出时）", "Install updates automatically (when idle or on exit)");
pub const SWITCHES_NOTE: Text = Text::new("检查更新时只连接 GitHub 获取版本信息，不上报任何使用情况；发现新版本会在后台下载并校验。关闭「自动检查更新」后不会发出任何网络请求。", "Checking for updates only connects to GitHub for version information and reports no usage. New versions are downloaded and verified in the background. With “Check for updates automatically” off, no network requests are made.");

/// The 关于 page: the line that replaces 本程序不联网, the buttons and the status.
pub const ABOUT_NOTE: Text = Text::new("本程序只在检查更新时连接 GitHub 获取版本信息，不上报使用情况。", "FinalTools only connects to GitHub for version information when it checks for updates, and reports no usage.");
pub const CHECK: Text = Text::new("检查更新", "Check for updates");
pub const INSTALL: Text = Text::new("重新启动以更新", "Restart to update");
pub const OPEN_PAGE: Text = Text::new("打开下载页面", "Open download page");
pub const NEVER: Text = Text::new("尚未检查过更新。", "Updates have not been checked yet.");
pub const CHECKING: Text = Text::new("正在检查更新…", "Checking for updates…");
pub const UNREACHABLE: Text = Text::new("上次检查失败：无法连接到 GitHub。", "The last check failed: could not connect to GitHub.");
pub const UNVERIFIABLE: Text = Text::new("更新信息无法验证，没有下载。请到下载页面手动更新。", "The update information could not be verified, so nothing was downloaded. Update manually from the download page.");
pub const NO_KEY: Text = Text::new("此版本没有内置验证密钥，无法自动更新。请到下载页面手动更新。", "This version has no built-in verification key and can't update itself. Update manually from the download page.");
pub const HASH_FAILED: Text = Text::new("下载的更新文件校验失败，已删除。请到下载页面手动更新。", "The downloaded update did not pass verification and was deleted. Update manually from the download page.");
pub const DOWNLOAD_FAILED: Text = Text::new("下载更新失败。", "The update could not be downloaded.");
pub const DOWNLOAD_GAVE_UP: Text = Text::new("多次下载更新失败，已停止自动重试。请到下载页面手动更新。", "Downloading the update failed several times, so automatic retries have stopped. Update manually from the download page.");
pub const INSTALL_FAILED: Text = Text::new("更新安装失败，请查看日志或手动更新。", "The update could not be installed. See the log, or update manually.");
pub const NOT_INSTALLED: Text = Text::new("此副本不是用安装程序安装的，不会自动安装更新。", "This copy was not installed with the installer, so updates are not installed automatically.");
pub const AUTO_SOON: Text = Text::new("将在后台自动下载。", "It will be downloaded in the background.");
pub const CLICK_TO_INSTALL: Text = Text::new("点击「重新启动以更新」下载并安装。", "Click “Restart to update” to download and install it.");
pub const RESTART_OR_EXIT: Text = Text::new("等待闲置或退出时自动安装。点击「重新启动以更新」立即安装。", "It is installed when idle or on exit. Click “Restart to update” to install it now.");
pub const RESTART_ONLY: Text = Text::new("点击「重新启动以更新」安装。", "Click “Restart to update” to install it.");
/// A development build: nothing of the update reaches a network.
pub const DEV_BUILD: Text = Text::new("开发版本不检查更新。正式版本见下载页面。", "Development versions don't check for updates. Released versions are on the download page.");
/// Before the status line while `update.json` could not be written.
pub const RECORD_NOT_SAVED: Text = Text::new("更新状态未能写入文件。", "The update status could not be written to a file.");
pub const OPENED: Text = Text::new("已在浏览器中打开下载页面。", "The download page was opened in your browser.");
pub const OPEN_FAILED: Text = Text::new("无法打开浏览器。", "Could not open the browser.");

pub fn found(v: &Version) -> String {
    trf!("发现新版本 {v}。", "Version {v} is available.")
}

/// What an earlier run found, not verified again in this one: the check confirms it, the page is the other way.
pub fn found_before(v: &Version) -> String {
    trf!("上次检查发现新版本 {v}。点击「检查更新」确认后可安装。", "The last check found version {v}. Click “Check for updates” to confirm, then install it.")
}

pub fn up_to_date(age_secs: u64) -> String {
    trf!("已是最新版本（{}检查）。", "You have the latest version (checked {}).", age(age_secs))
}

pub fn failed_http(status: u32) -> String {
    trf!("上次检查失败：GitHub 返回了 {status}。", "The last check failed: GitHub returned {status}.")
}

pub fn downloading(v: &Version) -> String {
    trf!("正在下载 {v}…", "Downloading {v}…")
}

/// A downloaded and verified installer, with automatic installation on or off.
pub fn ready(v: &Version, on_exit: bool) -> String {
    trf!("{v} 已下载。{}", "{v} has been downloaded. {}", if on_exit { RESTART_OR_EXIT } else { RESTART_ONLY })
}

pub fn installing(v: &Version) -> String {
    trf!("正在安装 {v}，FinalTools 将重新启动。", "Installing {v}. FinalTools will restart.")
}

/// The input window's bar: what a press does, for plug-ins alone and with a new version, and after one that failed.
pub const UPDATE: Text = Text::new("更新", "Update");
pub const UPDATE_RESTARTS: Text = Text::new("更新并重启", "Update and restart");
pub const AGAIN: Text = Text::new("重试", "Try again");
/// The same bar while it goes on, and when it did not.
pub const FETCHING: Text = Text::new("下载更新", "Downloading update");
pub const RESTARTING: Text = Text::new("正在重启…", "Restarting…");
pub const FAILED: Text = Text::new("更新失败", "Update failed");

/// Said in the bar once the new version runs, when the person asked for it.
pub fn updated_to(v: &str) -> String {
    trf!("已更新到 {v}", "Updated to {v}")
}

/// The tray notice when a new version is found and only told about (a copy that cannot install it).
pub fn notice(v: &Version) -> String {
    trf!("FinalTools 有新版本 {v}，可在设置的「关于」页查看。", "FinalTools {v} is available. See the “About” page of Settings.")
}

/// The tray notice when a new version is downloaded and verified.
pub fn notice_ready(v: &Version) -> String {
    trf!("FinalTools 新版本 {v} 已下载，可在设置的「关于」页重新启动以更新。", "FinalTools {v} has been downloaded. Restart to update on the “About” page of Settings.")
}

/// How long ago, in round words: 刚刚, n 分钟前, n 小时前, n 天前.
pub fn age(secs: u64) -> String {
    match secs {
        0..=59 => tr!("刚刚", "just now").to_string(),
        60..=3599 => trf!("{} 分钟前", "{} min ago", secs / 60),
        3600..=86399 => trf!("{} 小时前", "{} h ago", secs / 3600),
        _ => trf!(zh: ("{} 天前", secs / 86400), en: ("{} ago", count(secs / 86400, "day", "days"))),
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
            assert_eq!(t.both()[1], t.both()[1].trim(), "`gap` stands between sentences");
        }
        for t in [found(&v), found_before(&v), downloading(&v), ready(&v, true), ready(&v, false), installing(&v), notice(&v), notice_ready(&v), failed_http(429)] {
            assert!(!t.contains('\n') && t.contains("0.1.1") || t.contains("429"), "{t:?}");
        }
    }
}
