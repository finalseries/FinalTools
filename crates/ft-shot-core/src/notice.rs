//! SC-REQ-128. No general-purpose message, path, or error detail crosses back to the host.
use ft_common::{tr, trf};
use crate::{
    loupe::ColorCode,
    settings::{valid_component, Key},
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String")]
pub struct FileName(String);

impl FileName {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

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
    /// The installed languages could not be read, or not in time.
    OcrUnavailable,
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
    /// The action waits for no one: a dialog of the plug-in is in its way.
    DialogOpen,
    /// There is no recording: its folder can not be used (SC-EDGE-1105).
    RecordFolder { reason: SaveError },
    /// Before it began (SC-EDGE-1108).
    RecordDisplayChanged,
    RecordFailed,
    /// No recording meanwhile (SC-EDGE-1120).
    MakingGif,
    /// The film was moved or deleted (SC-REQ-1148).
    GifNoFilm,
    /// The same, for a copy of it or of its GIF (SC-REQ-1153).
    RecordingGone,
}

impl Notice {
    pub fn text(&self) -> String {
        match self {
            Self::NoPins => tr!("目前没有贴图", "No Pins"),
            Self::Copied => tr!("已复制", "Copied"),
            Self::CopyFailed => tr!("复制失败，请重试", "Couldn’t copy. Try again"),
            Self::CopyFailedCleared => tr!("复制失败，剪贴板原内容可能已清空", "Couldn’t copy. The clipboard may now be empty"),
            Self::ColorCopied { color } => return trf!("已复制 {}", "Copied {}", color.text()),
            Self::ColorFailed => tr!("取色失败，请重试", "Couldn’t pick the color. Try again"),
            Self::ColorFailedCleared => tr!("取色失败，剪贴板原内容可能已清空", "Couldn’t copy the color. The clipboard may now be empty"),
            Self::Saved { file_name } => return trf!("已保存 {}", "Saved {}", file_name.0),
            Self::SaveFailed { reason } => match reason {
                SaveError::CreateFolder => tr!("保存失败，无法创建文件夹", "Couldn’t save because the folder couldn’t be created"),
                SaveError::Permission => tr!("保存失败，没有写入权限", "Couldn’t save because you don’t have permission to write to this location"),
                SaveError::DiskFull => tr!("保存失败，磁盘空间不足", "Couldn’t save because the disk is full"),
                SaveError::PathTooLong => tr!("保存失败，路径过长", "Couldn’t save because the path is too long"),
                SaveError::Write => tr!("保存失败，无法写入文件", "Couldn’t save because the file couldn’t be written"),
                SaveError::JpegSize => tr!("图片尺寸超出 JPEG 限制，请改用 PNG", "This image is too large for JPEG. Use PNG instead"),
            },
            Self::OcrNoText => tr!("图中找不到可识别的文字", "No text was found in the image"),
            Self::OcrNoLanguage => tr!("没有可用的识别语言，请在 Windows 设置中安装或在设置中心选择已安装的语言", "No text recognition languages are available. Install one in Windows Settings, or choose an installed one in Settings"),
            Self::OcrUnavailable => tr!("文字识别暂时无法使用，请稍后再试", "Text recognition isn’t available right now. Try again in a moment"),
            Self::OcrLanguageInvalid => tr!("所选识别语言不可用，已改用系统语言", "The selected recognition language isn’t available, so the system language is used"),
            Self::OcrTooLarge { max } => return trf!("图片超过识别上限（最大边长 {max} 像素）", "This image is too large for text recognition (longest side: {max} pixels)"),
            Self::OcrTimeout => tr!("识别超时，请重试", "Text recognition took too long. Try again"),
            Self::OcrFailed => tr!("识别失败，请重试", "Text recognition failed. Try again"),
            Self::OcrNothingToCopy => tr!("没有可复制的文字", "There’s no text to copy"),
            Self::OutOfMemory => tr!("内存不足，无法完成截图或创建贴图", "There isn’t enough memory to take the screenshot or create the pin"),
            Self::DisplayChanged { discarded_marks } => {
                if *discarded_marks {
                    tr!("屏幕设置已改变，截图已取消，标注已舍弃", "The display settings changed, so the screenshot was canceled and its annotations were discarded")
                } else {
                    tr!("屏幕设置已改变，截图已取消", "The display settings changed, so the screenshot was canceled")
                }
            }
            Self::CaptureFailed => tr!("无法截图", "Couldn’t take a screenshot"),
            Self::PinFailed { reason } => match reason {
                PinError::NoImage => tr!("剪贴板中没有可用的图片", "There’s no image on the clipboard that can be pinned"),
                PinError::ClipboardUnreadable => tr!("无法读取剪贴板，请重试", "Couldn’t read the clipboard. Try again"),
                PinError::Unsupported => tr!("不支持此图片格式", "This image format isn’t supported"),
                PinError::Damaged => tr!("图片文件已损坏", "This image file is damaged"),
                PinError::NotFound => tr!("找不到图片文件", "The image file couldn’t be found"),
                PinError::Unreadable => tr!("无法读取图片文件", "The image file couldn’t be read"),
                PinError::PathTooLong => tr!("无法打开图片，路径过长", "The image couldn’t be opened because its path is too long"),
                PinError::WebAddress => tr!("不支持从网址打开图片", "Images can’t be opened from a web address"),
            },
            Self::PinReducedDepth => tr!("贴图已创建，图片已转换为每通道 8 位", "The pin was created. Its image was converted to 8 bits per channel"),
            Self::DialogOpen => tr!("请先处理已打开的对话框", "Respond to the open dialog first"),
            Self::RecordFolder { reason } => match reason {
                SaveError::CreateFolder => tr!("无法开始录屏，录屏文件夹无法创建", "Couldn’t start recording because the recording folder couldn’t be created"),
                SaveError::Permission => tr!("无法开始录屏，录屏文件夹没有写入权限", "Couldn’t start recording because you don’t have permission to write to the recording folder"),
                SaveError::DiskFull => tr!("无法开始录屏，磁盘空间不足", "Couldn’t start recording because the disk is full"),
                SaveError::PathTooLong => tr!("无法开始录屏，录屏文件夹的路径过长", "Couldn’t start recording because the path of the recording folder is too long"),
                SaveError::Write | SaveError::JpegSize => tr!("无法开始录屏，录屏文件夹无法使用", "Couldn’t start recording because the recording folder can’t be used"),
            },
            Self::RecordDisplayChanged => tr!("屏幕设置已改变，录屏已取消", "The display settings changed, so the recording was canceled"),
            Self::RecordFailed => tr!("无法录屏，请重试", "Couldn’t record the screen. Try again"),
            Self::MakingGif => tr!("正在制作 GIF，完成或取消后才能录屏", "A GIF is being made. Record once it’s done or canceled"),
            Self::GifNoFilm => tr!("找不到这部视频，没有制作 GIF", "The video couldn’t be found, so no GIF was made"),
            Self::RecordingGone => tr!("没有复制：文件已不在原来的位置", "The file wasn’t copied because it’s no longer where it was saved"),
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
            Self::Invalid(key) => return trf!("“{}”设置无效，已使用默认值", "The setting “{}” isn’t valid, so its default is used", key.label()),
            Self::HotkeyFailed(key) => return trf!("{}注册失败", "Couldn’t register {}", key.label()),
            Self::Mismatch => tr!("截图扩展版本不符，请重新安装 FinalTools", "The screenshot extension doesn’t match this version of FinalTools. Reinstall FinalTools"),
            Self::ProtocolError => tr!("截图扩展通信错误，已请求结束扩展", "The screenshot extension sent an unexpected response and was asked to quit"),
            Self::StartupFailed => tr!("截图扩展启动失败", "The screenshot extension couldn’t be started"),
            Self::Crashed => tr!("截图扩展已停止", "The screenshot extension has stopped"),
            Self::Ended => tr!("已结束截图扩展", "The screenshot extension was force quit"),
            Self::Hung => tr!("截图扩展没有响应，已自动结束", "The screenshot extension wasn’t responding, so it was force quit"),
            Self::Paused => tr!("截图扩展已暂停", "The screenshot extension is paused"),
            Self::NotRunning => tr!("截图扩展未在运行", "The screenshot extension isn’t running"),
            Self::ExitTimeout => tr!("等待截图扩展退出超时", "The screenshot extension took too long to quit"),
        }
        .to_owned()
    }
}
