//! The settings this module needs (REQ-60). 04-preferences edits them; changes apply without a restart.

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
        }
    }
}
