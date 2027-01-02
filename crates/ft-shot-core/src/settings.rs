//! SC-REQ-123/124. A snapshot never doubles as the file to write back.
use crate::{
    ocr::{Layout, Recognition, TextSize},
    record::{Rate, Shown, Switches},
};
use serde::{Deserialize, Serialize};
use serde_json::{value::RawValue, Value};
use std::collections::BTreeMap;

/// The host resolves Pictures and Videos. The helper supplies the installed languages (SC-EDGE-806).
pub struct Context<'a> {
    pub pictures: &'a str,
    pub videos: &'a str,
    pub installed: &'a dyn Fn(&str) -> bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Selection {
    Toolbar,
    Copy,
    Save,
    Pin,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SaveMode {
    Ask,
    Automatic,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Format {
    Png,
    Jpeg,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ColorFormat {
    Hex,
    Rgb,
    Numbers,
}

// One table ties each file key to its snapshot field, default and notification label.
macro_rules! settings {
    ($ctx:ident; $($id:ident $key:ident: $ty:ty = $default:expr, $zh:literal, $en:literal;)+) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Key { $($id,)+ }

        #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(deny_unknown_fields)]
        pub struct Settings { $(pub $key: $ty,)+ }

        impl Settings {
            pub fn copy_from(&mut self, key: Key, other: &Self) {
                match key { $(Key::$id => self.$key.clone_from(&other.$key),)+ }
            }

            pub fn defaults($ctx: &Context<'_>) -> Self {
                Self { $($key: $default,)+ }
            }
        }

        impl Key {
            pub const ALL: &'static [Key] = &[$(Self::$id,)+];
            pub fn name(self) -> &'static str {
                match self { $(Self::$id => stringify!($key),)+ }
            }
            pub fn label(self) -> &'static str {
                match self { $(Self::$id => ft_common::tr!($zh, $en),)+ }
            }

            fn apply(self, snapshot: &mut Settings, value: Value, ctx: &Context<'_>) -> Result<(), Error> {
                if !self.in_range(&value, ctx) { return Err(Error::Invalid(self)); }
                match self {
                    $(Self::$id => snapshot.$key = serde_json::from_value(value).map_err(|_| Error::Invalid(self))?,)+
                }
                Ok(())
            }
        }
    }
}

settings! {
    ctx;
    CaptureKey capture_key: Option<String> = None, "截图快捷键", "Screenshot shortcut";
    OcrKey ocr_key: Option<String> = None, "文字识别快捷键", "Text recognition shortcut";
    ClipboardKey clipboard_key: Option<String> = None, "从剪贴板贴图快捷键", "Pin from Clipboard shortcut";
    FileKey file_key: Option<String> = None, "从文件贴图快捷键", "Pin from File shortcut";
    ToggleKey toggle_key: Option<String> = None, "收起或叫回所有贴图快捷键", "Show or Hide All Pins shortcut";
    CloseKey close_key: Option<String> = None, "关闭所有贴图快捷键", "Close All Pins shortcut";
    Selection selection: Selection = Selection::Toolbar, "确认选区后的动作", "After you select an area";
    HidePins hide_pins: bool = false, "框选期间收起贴图", "Hide pins while selecting";
    SaveMode save_mode: SaveMode = SaveMode::Ask, "保存方式", "When you save";
    Folder folder: String = ctx.pictures.to_owned(), "保存文件夹", "Save to";
    Format format: Format = Format::Png, "保存格式", "File format";
    Quality quality: u8 = 85, "JPEG 质量", "JPEG quality";
    Topmost topmost: bool = true, "新贴图保持在最上层", "Keep new pins on top";
    Loupe loupe: bool = true, "放大镜", "Magnifier";
    ColorFormat color_format: ColorFormat = ColorFormat::Hex, "色码格式", "Color format";
    DetectWindows detect_windows: bool = true, "窗口自动检测", "Detect windows automatically";
    DetectControls detect_controls: bool = true, "识别窗口里的控件", "Find controls in windows";
    Language language: Option<String> = None, "文字识别语言", "Text recognition language";
    OcrLayout ocr_layout: Layout = Layout::Lines, "识别结果的版面", "Recognized text layout";
    OcrCopy ocr_copy: bool = false, "识别后自动复制文字", "Automatically copy recognized text";
    OcrPicture ocr_picture: bool = true, "识别结果旁显示原图", "Show original image beside text";
    OcrMarks ocr_marks: bool = false, "在原图上标出识别到的文字", "Highlight recognized text on image";
    OcrSize ocr_size: TextSize = TextSize::Normal, "识别结果的文字大小", "Recognized text size";
    RecordSystem record_system: bool = true, "录制电脑声音", "Record computer audio";
    RecordMicrophone record_microphone: bool = false, "录制麦克风", "Record microphone";
    RecordKeys record_keys: bool = true, "显示按键", "Show keys";
    RecordShown record_shown: Shown = Shown::Shortcuts, "显示哪些按键", "Keys to show";
    RecordPointer record_pointer: bool = true, "显示鼠标点击与轨迹", "Show mouse clicks and trail";
    RecordRate record_rate: Rate = Rate::Thirty, "影片流畅度", "Frame rate";
    RecordFolder record_folder: String = ctx.videos.to_owned(), "录屏文件夹", "Save recordings to";
}

impl Key {
    /// Newer than the first backups, which cannot name it.
    fn newer(self) -> bool {
        matches!(self, Self::DetectControls | Self::OcrLayout | Self::OcrCopy | Self::OcrPicture | Self::OcrMarks | Self::OcrSize | Self::RecordSystem | Self::RecordMicrophone | Self::RecordKeys | Self::RecordShown | Self::RecordPointer | Self::RecordRate | Self::RecordFolder)
    }

    fn in_range(self, value: &Value, ctx: &Context<'_>) -> bool {
        match self {
            Self::Folder | Self::RecordFolder => value.as_str().is_some_and(valid_folder),
            Self::Quality => value.as_u64().is_some_and(|n| (1..=100).contains(&n)),
            Self::Language => value.is_null() || value.as_str().is_some_and(ctx.installed),
            Self::Selection | Self::SaveMode | Self::Format | Self::ColorFormat | Self::OcrLayout | Self::OcrSize | Self::RecordShown | Self::RecordRate => value.is_string(),
            _ => true, // Checked by the field type. Hotkey registration belongs to the host.
        }
    }

    pub fn check(self, value: &Value, ctx: &Context<'_>) -> Result<(), Error> {
        self.apply(&mut Settings::defaults(ctx), value.clone(), ctx)
    }
}

/// SC-EDGE-307. Syntax only, even for disconnected drives and shares.
/// https://learn.microsoft.com/en-us/windows/win32/fileio/naming-a-file
pub fn valid_folder(path: &str) -> bool {
    let extended = path.strip_prefix(r"\\?\");
    // Only ordinary Win32 paths have their forward slashes normalized.
    let normalized;
    let path = if extended.is_none() && path.contains('/') {
        normalized = path.replace('/', r"\");
        normalized.as_str()
    } else {
        path
    };
    let unc = match extended {
        Some(p) => p.get(..4).filter(|s| s.eq_ignore_ascii_case(r"UNC\")).map(|_| &p[4..]),
        None => path.strip_prefix(r"\\"),
    };
    if let Some(share) = unc {
        let mut parts = share.strip_suffix('\\').unwrap_or(share).split('\\');
        return parts.next().is_some_and(valid_component)
            && parts.next().is_some_and(valid_component)
            && parts.all(valid_component);
    }
    let drive = extended.unwrap_or(path);
    let [letter, b':', b'\\', ..] = drive.as_bytes() else {
        return false;
    };
    let tail = &drive[3..];
    letter.is_ascii_alphabetic()
        && (tail.is_empty() || tail.strip_suffix('\\').unwrap_or(tail).split('\\').all(valid_component))
}

pub(crate) fn valid_component(s: &str) -> bool {
    if s.is_empty() || s.ends_with([' ', '.']) || s.chars().any(|c| c.is_control() || r#"<>:"/\|?*"#.contains(c)) {
        return false;
    }
    let stem = s
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end_matches(' ')
        .to_ascii_uppercase();
    !matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        && !stem
            .strip_prefix("COM")
            .or_else(|| stem.strip_prefix("LPT"))
            .is_some_and(|n| matches!(n, "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"))
}

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Document,
    Invalid(Key),
}

#[derive(Deserialize)]
struct Envelope<'a> {
    v: u32,
    #[serde(borrow)]
    data: &'a RawValue,
}

/// Borrow the original token spans, including arbitrary future fields and invalid values.
pub struct Document<'a> {
    source: &'a str,
    data: &'a str,
    fields: BTreeMap<String, &'a RawValue>,
}

impl<'a> Document<'a> {
    /// Pass None only for a missing file. If reading fails or returns Error::Document,
    /// tell the user first. A single-setting edit must never overwrite an unreadable
    /// file with a fresh document of defaults.
    pub fn read(file: Option<&'a str>) -> Result<Self, Error> {
        let source = file.unwrap_or(r#"{"v":1,"data":{}}"#);
        let envelope: Envelope = serde_json::from_str(source).map_err(|_| Error::Document)?;
        if envelope.v != 1 || !source.trim_start().starts_with('{') {
            return Err(Error::Document);
        }
        let data = envelope.data.get();
        let fields = serde_json::from_str(data).map_err(|_| Error::Document)?;
        Ok(Self { source, data, fields })
    }

    pub fn effective(&self, ctx: &Context<'_>) -> (Settings, Vec<Key>) {
        let mut snapshot = Settings::defaults(ctx);
        let mut invalid = Vec::new();
        for &key in Key::ALL {
            if let Some(raw) = self.fields.get(key.name()) {
                let result = serde_json::from_str(raw.get())
                    .map_err(|_| Error::Invalid(key))
                    .and_then(|value| key.apply(&mut snapshot, value, ctx));
                if result.is_err() {
                    invalid.push(key);
                }
            }
        }
        (snapshot, invalid)
    }

    /// Copy just the field the page edited. Other tokens, including unknown ones, stay verbatim.
    pub fn set(&self, key: Key, snapshot: &Settings, ctx: &Context<'_>) -> Result<String, Error> {
        let data = serde_json::to_value(snapshot).map_err(|_| Error::Document)?;
        self.edit(key, &data[key.name()], ctx)
    }

    pub fn reset(&self, key: Key, ctx: &Context<'_>) -> Result<String, Error> {
        let defaults = serde_json::to_value(Settings::defaults(ctx)).map_err(|_| Error::Document)?;
        self.edit(key, &defaults[key.name()], ctx)
    }

    pub fn edit(&self, key: Key, value: &Value, ctx: &Context<'_>) -> Result<String, Error> {
        key.check(value, ctx)?;
        let mut out = self.source.to_owned();
        // Both RawValues are borrowed directly from source. Offsets are UTF-8 byte offsets.
        let offset = |s: &str| s.as_ptr() as usize - self.source.as_ptr() as usize;
        if let Some(old) = self.fields.get(key.name()) {
            let start = offset(old.get());
            out.replace_range(start..start + old.get().len(), &value.to_string());
        } else {
            let comma = if self.fields.is_empty() { "" } else { "," };
            out.insert_str(
                offset(self.data) + self.data.len() - 1,
                &format!(r#"{comma}"{}":{value}"#, key.name()),
            );
        }
        Ok(out)
    }
}

impl Settings {
    /// The keys a [`Recognition`] holds.
    pub const RECOGNITION: [Key; 6] = [
        Key::Language,
        Key::OcrLayout,
        Key::OcrCopy,
        Key::OcrPicture,
        Key::OcrMarks,
        Key::OcrSize,
    ];

    pub fn set_recognition(&mut self, r: Recognition) {
        self.language = r.language;
        self.ocr_layout = r.layout;
        self.ocr_copy = r.copy;
        self.ocr_picture = r.picture;
        self.ocr_marks = r.marks;
        self.ocr_size = r.size;
    }

    /// The keys that [`Switches`] hold.
    pub const SWITCHES: [Key; 5] =
        [Key::RecordSystem, Key::RecordMicrophone, Key::RecordKeys, Key::RecordShown, Key::RecordPointer];

    pub fn set_switches(&mut self, to: Switches) {
        (self.record_system, self.record_microphone) = (to.system, to.microphone);
        (self.record_keys, self.record_shown, self.record_pointer) = (to.keys, to.shown, to.pointer);
    }

    pub fn switches(&self) -> Switches {
        Switches {
            system: self.record_system,
            microphone: self.record_microphone,
            keys: self.record_keys,
            shown: self.record_shown,
            pointer: self.record_pointer,
        }
    }

    pub fn recognition(&self) -> Recognition {
        Recognition {
            language: self.language.clone(),
            layout: self.ocr_layout,
            copy: self.ocr_copy,
            picture: self.ocr_picture,
            marks: self.ocr_marks,
            size: self.ocr_size,
        }
    }

    pub fn backup(&self) -> Result<String, Error> {
        serde_json::to_string(self).map_err(|_| Error::Document)
    }

    /// A backup replaces every known value. In particular, a missing optional
    /// field is not interchangeable with an explicit null.
    pub fn from_backup(text: &str, ctx: &Context<'_>) -> Result<Self, Error> {
        let data: Value = serde_json::from_str(text).map_err(|_| Error::Document)?;
        let mut snapshot = Self::defaults(ctx);
        for &key in Key::ALL {
            let value = match data.get(key.name()) {
                Some(value) => value,
                None if key.newer() => continue,
                None => return Err(Error::Invalid(key)),
            };
            key.apply(&mut snapshot, value.clone(), ctx)?;
        }
        Ok(snapshot)
    }

    pub fn merge_into(&self, local: Option<&str>, ctx: &Context<'_>) -> Result<String, Error> {
        let mut text = Document::read(local).or_else(|_| Document::read(None))?.source.to_owned();
        let data = serde_json::to_value(self).map_err(|_| Error::Document)?;
        for &key in Key::ALL {
            text = Document::read(Some(&text))?.edit(key, &data[key.name()], ctx)?;
        }
        Ok(text)
    }
}
