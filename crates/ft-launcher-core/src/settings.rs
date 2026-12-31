//! The settings this module needs (REQ-60). 04-preferences edits them; changes apply without a restart.

use std::fmt;

use ft_common::placement::LAUNCHER_SURFACE;
use ft_files_core::rules::Range;
use ft_files_core::tier::Tier;
use ft_files_core::wire;
use serde::{Deserialize, Serialize};

pub use ft_common::summon::{Hotkey, SummonPosition};

/// REQ-08.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum InputRetention {
    Immediately,
    After { seconds: u32 },
    Never,
}

/// 固定区样式: how the pinned icons and the recent area under them look (REQ-66 leaves it to the implementation). The icons,
/// their order and what is done with them are the same in all.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PinLook {
    /// 托盘: the icons lie on a tray.
    #[default]
    Tray,
    /// 简洁: no tray, and the recent area in two columns.
    Plain,
    /// 焦点: the icon the pointer is on or the keys went to is larger, with its name under it.
    Focus,
}

impl PinLook {
    pub const ALL: [PinLook; 3] = [PinLook::Tray, PinLook::Plain, PinLook::Focus];
}

/// 输入窗宽度: how wide the launcher window is, W. A name, once shipped, never changes: files hold it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LauncherWidth {
    /// 窄.
    Narrow,
    /// 适中.
    #[default]
    Medium,
    /// 宽.
    Wide,
}

impl LauncherWidth {
    pub const ALL: [LauncherWidth; 3] = [LauncherWidth::Narrow, LauncherWidth::Medium, LauncherWidth::Wide];

    /// In logical units.
    pub const fn dip(self) -> u32 {
        match self {
            LauncherWidth::Narrow => 640,
            LauncherWidth::Medium => LAUNCHER_SURFACE.width_dip,
            LauncherWidth::Wide => 860,
        }
    }
}

/// 搜索范围 (14's REQ-1401 and REQ-1403).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FileRange {
    /// The person has not chosen yet: nothing is searched, and they are told that it can be.
    #[default]
    Unasked,
    /// 不搜索文件
    Off,
    Personal,
    Usual,
    All,
}

/// 搜索文件 (14's REQ-1404, REQ-1410 and REQ-1411). `Debug` shows no path (14's SAFE-1404).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct FileSearch {
    pub range: FileRange,
    pub tier: Tier,
    /// 另外搜索的文件夹
    pub added: Vec<String>,
    /// 不搜索的文件夹
    pub excluded: Vec<String>,
    /// 次要位置, `None` as long as the list was not changed.
    pub secondary: Option<Vec<String>>,
}

impl Default for FileSearch {
    fn default() -> FileSearch {
        FileSearch { range: FileRange::Unasked, tier: Tier::Packed, added: Vec::new(), excluded: Vec::new(), secondary: None }
    }
}

impl fmt::Debug for FileSearch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let FileSearch { range, tier, added, excluded, secondary } = self;
        write!(f, "FileSearch({range:?}, {tier:?}, {} added, {} excluded, {:?} secondary)", added.len(), excluded.len(), secondary.as_ref().map(Vec::len))
    }
}

impl FileSearch {
    /// What is searched, as the program that does it takes it; `None` when nothing is.
    pub fn wanted(&self) -> Option<wire::Settings> {
        let range = match self.range {
            FileRange::Unasked | FileRange::Off => return None,
            FileRange::Personal => Range::Personal,
            FileRange::Usual => Range::Usual,
            FileRange::All => Range::All,
        };
        let FileSearch { tier, added, excluded, secondary, .. } = self.clone();
        Some(wire::Settings { range, tier, added, excluded, secondary })
    }
}

/// 识别图里的文字
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ReadPictures {
    /// Off, and the person is asked where only that could find what they look for (15's REQ-1518).
    #[default]
    Unasked,
    /// 不用了, or switched off in the settings.
    Off,
    On,
}

/// 15's settings.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ShotSearch {
    /// 搜索截图与录屏
    pub on: bool,
    /// 识别图里的文字
    pub read: ReadPictures,
    /// 识别语言: the tag of a language, `None` for 自动.
    pub language: Option<String>,
    /// 另外搜索的文件夹
    pub added: Vec<String>,
}

impl Default for ShotSearch {
    fn default() -> ShotSearch {
        ShotSearch { on: true, read: ReadPictures::Unasked, language: None, added: Vec::new() }
    }
}

impl fmt::Debug for ShotSearch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let ShotSearch { on, read, language, added } = self;
        write!(f, "ShotSearch({on}, {read:?}, {language:?}, {} added)", added.len())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub hotkey: Hotkey,
    pub summon_position: SummonPosition,
    pub input_retention: InputRetention,
    pub search_local_apps: bool,
    pub show_recents: bool,
    pub pinned_limit: u16,
    pub recents_limit: u16,
    /// 11's REQ-1138.
    pub show_notes: bool,
    pub files: FileSearch,
    /// 预览文件 (14's REQ-1441): the selected file is shown beside the results.
    pub preview_files: bool,
    /// 显示信息: what is known of that file is beside it as well.
    pub preview_info: bool,
    pub shots: ShotSearch,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            hotkey: Hotkey::DEFAULT,
            summon_position: SummonPosition::PointerMonitor,
            input_retention: InputRetention::After { seconds: 30 },
            search_local_apps: true,
            show_recents: true,
            pinned_limit: 10,
            recents_limit: 10,
            show_notes: true,
            files: FileSearch::default(),
            preview_files: true,
            preview_info: false,
            shots: ShotSearch::default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::persist::{decode_settings, encode_settings};

    #[test]
    fn files_are_searched_only_after_a_choice() {
        let old = decode_settings(r#"{ "v": 1, "data": { "show_notes": false } }"#).unwrap();
        assert_eq!((old.files.range, old.show_notes), (FileRange::Unasked, false), "a file from before");
        assert!(old.files.wanted().is_none());
        let off = FileSearch { range: FileRange::Off, added: vec![r"D:\工作".into()], ..FileSearch::default() };
        assert!(off.wanted().is_none());
        assert!(!format!("{off:?}").contains("工作"));
        for (mine, range) in [(FileRange::Personal, Range::Personal), (FileRange::Usual, Range::Usual), (FileRange::All, Range::All)] {
            let files = FileSearch { range: mine, tier: Tier::Drive, secondary: Some(vec!["cache".into()]), ..off.clone() };
            let settings = Settings { files: files.clone(), ..Settings::default() };
            assert_eq!(decode_settings(&encode_settings(&settings)).unwrap(), settings);
            let sent = files.wanted().unwrap();
            assert!(sent.range == range && sent.tier == Tier::Drive && sent.added == files.added && sent.secondary == files.secondary);
        }
    }
}
