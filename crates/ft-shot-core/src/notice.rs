//! SC-REQ-128. No general-purpose message, path, or error detail crosses back to the host.
use crate::{
    loupe::ColorCode,
    settings::{valid_component, Key},
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String")]
pub struct FileName(String);

impl TryFrom<String> for FileName {
    type Error = &'static str;
    fn try_from(name: String) -> Result<Self, Self::Error> {
        if valid_component(&name)
            && name
                .rsplit_once('.')
                .is_some_and(|(_, ext)| matches!(ext.to_ascii_lowercase().as_str(), "png" | "jpg" | "jpeg"))
        {
            Ok(Self(name))
        } else {
            Err("invalid screenshot file name")
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SaveError {
    CreateFolder,
    Permission,
    DiskFull,
    PathTooLong,
    Write,
    JpegSize,
}

/// Why there is no pin from the clipboard or a file (SC-REQ-918).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PinError {
    NoImage,
    ClipboardUnreadable,
    Unsupported,
    Damaged,
    NotFound,
    Unreadable,
    PathTooLong,
    WebAddress,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "code", content = "args", rename_all = "snake_case", deny_unknown_fields)]
pub enum Notice {
    NoPins,
    Copied,
    CopyFailed,
    CopyFailedCleared,
    ColorCopied { color: ColorCode },
    ColorFailed,
    ColorFailedCleared,
    Saved { file_name: FileName },
    SaveFailed { reason: SaveError },
    OcrNoText,
    OcrNoLanguage,
    OcrLanguageInvalid,
    OcrTooLarge { max: u32 },
    OcrTimeout,
    OcrFailed,
    OcrNothingToCopy,
    OutOfMemory,
    DisplayChanged { discarded_marks: bool },
    CaptureFailed,
    PinFailed { reason: PinError },
    PinReducedDepth,
}

impl Notice {
    pub fn text(&self) -> String {
        match self {
            Self::NoPins => "目前没有贴图",
            Self::Copied => "已复制",
            Self::CopyFailed => "复制失败，请重试",
            Self::CopyFailedCleared => "复制失败，剪贴板原内容可能已清空",
            Self::ColorCopied { color } => return format!("已复制 {}", color.text()),
            Self::ColorFailed => "取色失败，请重试",
            Self::ColorFailedCleared => "取色失败，剪贴板原内容可能已清空",
            Self::Saved { file_name } => return format!("已保存 {}", file_name.0),
            Self::SaveFailed { reason } => match reason {
                SaveError::CreateFolder => "保存失败，无法创建文件夹",
                SaveError::Permission => "保存失败，没有写入权限",
                SaveError::DiskFull => "保存失败，磁盘空间不足",
                SaveError::PathTooLong => "保存失败，路径过长",
                SaveError::Write => "保存失败，无法写入文件",
                SaveError::JpegSize => "图片尺寸超出 JPEG 限制，请改用 PNG",
            },
            Self::OcrNoText => "图中找不到可识别的文字",
            Self::OcrNoLanguage => "没有可用的识别语言，请在 Windows 设置中安装或在设置中心选择已安装的语言",
            Self::OcrLanguageInvalid => "所选识别语言不可用，已改用系统语言",
            Self::OcrTooLarge { max } => return format!("图片超过识别上限（最大边长 {max} 像素）"),
            Self::OcrTimeout => "识别超时，请重试",
            Self::OcrFailed => "识别失败，请重试",
            Self::OcrNothingToCopy => "没有可复制的文字",
            Self::OutOfMemory => "内存不足，无法完成截图或创建贴图",
            Self::DisplayChanged { discarded_marks } => {
                if *discarded_marks {
                    "屏幕设置已改变，截图已取消，标注已舍弃"
                } else {
                    "屏幕设置已改变，截图已取消"
                }
            }
            Self::CaptureFailed => "无法截图",
            Self::PinFailed { reason } => match reason {
                PinError::NoImage => "剪贴板中没有可用的图片",
                PinError::ClipboardUnreadable => "无法读取剪贴板，请重试",
                PinError::Unsupported => "不支持此图片格式",
                PinError::Damaged => "图片文件已损坏",
                PinError::NotFound => "找不到图片文件",
                PinError::Unreadable => "无法读取图片文件",
                PinError::PathTooLong => "无法打开图片，路径过长",
                PinError::WebAddress => "不支持从网址打开图片",
            },
            Self::PinReducedDepth => "贴图已创建，图片已转换为每通道 8 位",
        }
        .to_owned()
    }
}

/// Only the host can issue lifecycle or configuration notifications.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HostNotice {
    Helper(Notice),
    Invalid(Key),
    HotkeyFailed(Key),
    Mismatch,
    ProtocolError,
    StartupFailed,
    Crashed,
    Ended,
    Hung,
    Paused,
    NotRunning,
    ExitTimeout,
}

impl HostNotice {
    pub fn text(&self) -> String {
        match self {
            Self::Helper(n) => return n.text(),
            Self::Invalid(key) => return format!("“{}”设置无效，已使用默认值", key.label()),
            Self::HotkeyFailed(key) => return format!("{}注册失败", key.label()),
            Self::Mismatch => "截图插件版本不符，请重新安装 FinalTools",
            Self::ProtocolError => "截图插件通信错误，已请求结束插件",
            Self::StartupFailed => "截图插件启动失败",
            Self::Crashed => "截图插件已停止",
            Self::Ended => "已结束截图插件",
            Self::Hung => "截图插件没有响应，已自动结束",
            Self::Paused => "截图插件已暂停",
            Self::NotRunning => "截图插件未在运行",
            Self::ExitTimeout => "等待截图插件退出超时",
        }
        .to_owned()
    }
}
