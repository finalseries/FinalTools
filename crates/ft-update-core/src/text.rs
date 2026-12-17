//! Every text the update shows, in the project's interface language and its house style (「」 around names).

use crate::version::Version;

/// The two switches of the 常规 page and the line under them.
pub const AUTO_CHECK: &str = "自动检查更新";
pub const AUTO_INSTALL: &str = "发现新版本时自动安装";
pub const SWITCHES_NOTE: &str = "检查更新时只连接 GitHub 获取版本信息，不上报任何使用情况。关闭后不会发出任何网络请求。";

/// The 关于 page: the line that replaces 本程序不联网, the buttons and the status.
pub const ABOUT_NOTE: &str = "本程序只在检查更新时连接 GitHub 获取版本信息，不上报使用情况。";
pub const CHECK: &str = "检查更新";
pub const INSTALL: &str = "立即安装";
pub const OPEN_PAGE: &str = "打开下载页面";
pub const NEVER: &str = "尚未检查过更新。";
pub const CHECKING: &str = "正在检查更新…";
pub const UNREACHABLE: &str = "上次检查失败：无法连接到 GitHub。";
pub const UNVERIFIABLE: &str = "更新信息无法验证，没有下载。请到下载页面手动更新。";
pub const NO_KEY: &str = "此版本没有内置验证密钥，无法自动更新。请到下载页面手动更新。";
pub const HASH_FAILED: &str = "下载的更新文件校验失败，已删除。请到下载页面手动更新。";
pub const DOWNLOAD_FAILED: &str = "下载更新失败，稍后会再试。";
pub const INSTALL_FAILED: &str = "更新安装失败，请查看日志或手动更新。";
pub const NOT_INSTALLED: &str = "此副本不是用安装程序安装的，不会自动安装更新。";
pub const AUTO_SOON: &str = "将在空闲时自动安装。";
pub const CLICK_TO_INSTALL: &str = "点击「立即安装」后 FinalTools 会自动重启。";
pub const OPENED: &str = "已在浏览器中打开下载页面。";
pub const OPEN_FAILED: &str = "无法打开浏览器。";

pub fn found(v: &Version) -> String {
    format!("发现新版本 {v}。")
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

pub fn ready(v: &Version) -> String {
    format!("{v} 已下载，等待空闲时安装。")
}

pub fn installing(v: &Version) -> String {
    format!("正在安装 {v}，FinalTools 将重新启动。")
}

/// The tray notice when a new version is found and only told about.
pub fn notice(v: &Version) -> String {
    format!("FinalTools 有新版本 {v}，可在设置的「关于」页安装。")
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
        for t in [AUTO_CHECK, AUTO_INSTALL, SWITCHES_NOTE, ABOUT_NOTE, CHECK, INSTALL, OPEN_PAGE, NEVER, CHECKING, UNREACHABLE, UNVERIFIABLE, NO_KEY, HASH_FAILED, DOWNLOAD_FAILED, INSTALL_FAILED, NOT_INSTALLED, AUTO_SOON, CLICK_TO_INSTALL, OPENED, OPEN_FAILED] {
            assert!(!t.contains('\n') && !t.is_empty(), "{t:?}");
        }
        for t in [found(&v), downloading(&v), ready(&v), installing(&v), notice(&v), failed_http(429)] {
            assert!(!t.contains('\n') && t.contains("0.1.1") || t.contains("429"), "{t:?}");
        }
    }
}
