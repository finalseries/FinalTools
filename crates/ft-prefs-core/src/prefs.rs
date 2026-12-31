//! This module's own settings (spec 2.9), kept in `preferences.json` in the data folder ([`encode`], [`decode`]).
//!
//! Each list keeps its rule in its type: its contents are private and its constructor refuses what the rule refuses,
//! so a value that breaks a rule cannot be built, saved or loaded. 开机启动 is not stored here: the system's own
//! startup entry is the truth.

use std::borrow::Borrow;
use std::cmp::Ordering;
use std::collections::BTreeSet;
use std::hash::{Hash, Hasher};

use ft_actions_core::registry::ContentKind;
use ft_actions_core::tools::Rgb;
use ft_common::lang::Lang;
use ft_common::pathkey::PathKey;
use ft_common::summon::Hotkey;
use ft_launcher_core::catalog::EntryKey;
pub use ft_launcher_core::settings::{LauncherWidth, PinLook};
use serde::{Deserialize, Serialize};

use crate::groups::{Field, Refused};
use crate::skin::{SkinChoice, SkinId};

/// The file, beside the other modules' files in the data folder.
pub const FILE: &str = "preferences.json";
pub const FORMAT_VERSION: u32 = 1;
/// The most command hotkeys (REQ-417 asks for at least 20).
pub const COMMAND_HOTKEY_CAP: usize = 100;
/// The program's own file, which the do-not-summon list cannot hold (REQ-422).
pub const OWN_EXE: &str = "finaltools.exe";
/// The longest program name, in UTF-16 units: a file name's limit on Windows.
const NAME_UNITS: usize = 255;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Prefs {
    /// 托盘图标 (REQ-411).
    pub tray: bool,
    /// 主题模式 (REQ-412).
    pub theme: ThemeMode,
    /// 主题色 (REQ-413).
    pub accent: Accent,
    /// The person chose [`Self::accent`], so it goes before the one an 外观主题 gives (REQ-413).
    pub own_accent: bool,
    /// 外观主题 (REQ-443).
    pub skin: SkinChoice,
    /// 显示人物: the character of an 外观主题 is drawn (REQ-445).
    pub show_character: bool,
    /// 全屏免打扰 (REQ-420).
    pub fullscreen_dnd: bool,
    /// 不呼出名单 (REQ-422).
    pub no_summon: NoSummonList,
    /// 指令快捷键 (REQ-417).
    pub command_hotkeys: CommandHotkeys,
    /// 停用的条目 (REQ-425).
    pub disabled_entries: DisabledEntries,
    /// 详细日志 (REQ-437).
    pub verbose_log: bool,
    /// 抢回呼出快捷键: the summon hotkey is taken back from a program that holds it (the owner's request).
    pub take_back_summon: bool,
    /// 固定区样式 (the owner's request).
    pub pin_look: PinLook,
    /// 输入窗宽度 (the owner's request).
    pub launcher_width: LauncherWidth,
    /// 动画帧率 (the owner's request).
    pub frame_rate: FrameRate,
    /// 单按 Win 键呼出 (REQ-440).
    pub win_tap_summon: bool,
    /// 全屏时单按 Win 键 (REQ-441).
    pub fullscreen_win_tap: FullscreenWinTap,
    /// 界面语言 (REQ-442).
    pub language: UiLanguage,
    /// 意外退出后提示 (REQ-456).
    pub crash_notice: bool,
}

/// 动画帧率: how often the windows are drawn while something on them moves. A name, once shipped, never changes: files
/// hold it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum FrameRate {
    /// 极致: as many pictures as the screen shows.
    #[default]
    #[serde(rename = "screen")]
    Screen,
    /// 平衡, about 60 pictures a second: as near to that as the screen shows evenly.
    #[serde(rename = "60")]
    Sixty,
    /// 省电, about 30.
    #[serde(rename = "30")]
    Thirty,
}

impl FrameRate {
    pub const ALL: [FrameRate; 3] = [FrameRate::Thirty, FrameRate::Sixty, FrameRate::Screen];
}

/// The language of the interface (REQ-442). A name, once shipped, never changes: files hold it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum UiLanguage {
    /// 跟随系统: what [`Lang::of_windows`] gives.
    #[default]
    #[serde(rename = "system")]
    System,
    #[serde(rename = "zh-CN")]
    Chinese,
    #[serde(rename = "en")]
    English,
}

impl UiLanguage {
    pub const ALL: [UiLanguage; 3] = [UiLanguage::System, UiLanguage::Chinese, UiLanguage::English];

    /// The language to show, on a Windows that gives `system`.
    pub fn lang(self, system: Lang) -> Lang {
        match self {
            UiLanguage::System => system,
            UiLanguage::Chinese => Lang::Zh,
            UiLanguage::English => Lang::En,
        }
    }

    /// The setting that shows `lang` on every Windows.
    pub fn always(lang: Lang) -> UiLanguage {
        match lang {
            Lang::Zh => UiLanguage::Chinese,
            Lang::En => UiLanguage::English,
        }
    }
}

/// What a tap of the Win key does while 全屏免打扰 keeps it from summoning (REQ-441).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FullscreenWinTap {
    /// 打开开始菜单, as if this program were not there.
    #[default]
    StartMenu,
    /// 不起作用.
    Nothing,
}

impl Default for Prefs {
    /// The defaults of spec 2.9; the accent is the one drawn before this module.
    fn default() -> Prefs {
        Prefs {
            tray: true,
            theme: ThemeMode::System,
            accent: Accent::Preset(Preset::Blue),
            own_accent: false,
            skin: SkinChoice::Default,
            show_character: true,
            fullscreen_dnd: true,
            no_summon: NoSummonList::default(),
            command_hotkeys: CommandHotkeys::default(),
            disabled_entries: DisabledEntries::default(),
            verbose_log: false,
            take_back_summon: false,
            pin_look: PinLook::default(),
            launcher_width: LauncherWidth::default(),
            frame_rate: FrameRate::default(),
            win_tap_summon: false,
            fullscreen_win_tap: FullscreenWinTap::default(),
            language: UiLanguage::default(),
            crash_notice: true,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeMode {
    System,
    Light,
    Dark,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Accent {
    Preset(Preset),
    Custom(Rgb),
}

/// The preset accents. A name, once shipped, never changes: files hold it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Preset {
    /// The accent drawn before this module: `#005FB8` light and `#60CDFF` dark.
    Blue,
    Teal,
    Green,
    Purple,
    Pink,
    Red,
    Orange,
    Graphite,
}

impl Preset {
    pub const ALL: [Preset; 8] =
        [Preset::Blue, Preset::Teal, Preset::Green, Preset::Purple, Preset::Pink, Preset::Red, Preset::Orange, Preset::Graphite];

    pub fn name(self) -> &'static str {
        match self {
            Preset::Blue => "blue",
            Preset::Teal => "teal",
            Preset::Green => "green",
            Preset::Purple => "purple",
            Preset::Pink => "pink",
            Preset::Red => "red",
            Preset::Orange => "orange",
            Preset::Graphite => "graphite",
        }
    }

    pub fn from_name(name: &str) -> Option<Preset> {
        Preset::ALL.into_iter().find(|p| p.name() == name)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HexError;

/// `#RRGGBB`, the digits in either case.
pub fn parse_hex(s: &str) -> Result<Rgb, HexError> {
    let digits = s.strip_prefix('#').ok_or(HexError)?;
    if digits.len() != 6 || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(HexError);
    }
    let byte = |i: usize| u8::from_str_radix(&digits[i..i + 2], 16).map_err(|_| HexError);
    Ok(Rgb(byte(0)?, byte(2)?, byte(4)?))
}

/// A program's file name, as the do-not-summon list holds it: compared without regard to case (REQ-422).
#[derive(Clone, Debug)]
pub struct ProgramName {
    shown: Box<str>,
    key: PathKey,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NameError {
    Empty,
    /// A path, a reserved name, a character a file name cannot hold, or longer than a file name may be.
    NotAFileName,
    /// The program itself, which cannot be kept from being summoned.
    Ours,
}

impl ProgramName {
    /// The name, trimmed.
    pub fn new(s: &str) -> Result<ProgramName, NameError> {
        let name = s.trim();
        if name.is_empty() {
            return Err(NameError::Empty);
        }
        let bad = |c: char| matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|') || c.is_control();
        if name.chars().any(bad) || name == "." || name == ".." || name.encode_utf16().count() > NAME_UNITS {
            return Err(NameError::NotAFileName);
        }
        let key = PathKey::from_windows_path(name);
        if key == PathKey::from_windows_path(OWN_EXE) {
            return Err(NameError::Ours);
        }
        Ok(ProgramName { shown: name.into(), key })
    }

    /// The name as it was first written.
    pub fn as_str(&self) -> &str {
        &self.shown
    }

    /// PR 6 (B12): the name where a line must stay short (the page's result line, the pick menu, the notices): as
    /// written up to [`SHORT_CHARS`] characters; a longer name keeps its first 14 and its last 9 characters (the
    /// extension stays) with `…` between, 24 characters in all. The full name is in the list's row.
    pub fn short(&self) -> String {
        let n = self.shown.chars().count();
        if n <= SHORT_CHARS {
            return self.shown.to_string();
        }
        let head: String = self.shown.chars().take(14).collect();
        let tail: String = self.shown.chars().skip(n - 9).collect();
        format!("{head}…{tail}")
    }
}

/// The longest name [`ProgramName::short`] shows as written.
pub const SHORT_CHARS: usize = 24;

/// The labels of a menu of names (finding 17 of review round 2): each name's [`ProgramName::short`], except that
/// names whose short forms are equal are all shown in full, so two entries never read alike.
pub fn short_labels(names: &[ProgramName]) -> Vec<String> {
    let shorts: Vec<String> = names.iter().map(ProgramName::short).collect();
    names
        .iter()
        .zip(&shorts)
        .map(|(n, s)| if shorts.iter().filter(|x| *x == s).count() > 1 { n.as_str().to_string() } else { s.clone() })
        .collect()
}

impl PartialEq for ProgramName {
    fn eq(&self, other: &Self) -> bool {
        self.key == other.key
    }
}

impl Eq for ProgramName {}

impl PartialOrd for ProgramName {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for ProgramName {
    fn cmp(&self, other: &Self) -> Ordering {
        self.key.cmp(&other.key)
    }
}

impl Hash for ProgramName {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.key.hash(state);
    }
}

impl Borrow<PathKey> for ProgramName {
    fn borrow(&self) -> &PathKey {
        &self.key
    }
}

/// 不呼出名单: program names, one entry per name whatever its case; the first spelling is kept.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NoSummonList(BTreeSet<ProgramName>);

impl NoSummonList {
    pub fn new(names: impl IntoIterator<Item = ProgramName>) -> NoSummonList {
        let mut set = BTreeSet::new();
        for n in names {
            // An equal name already in the set stays, with its spelling.
            set.insert(n);
        }
        NoSummonList(set)
    }

    /// Whether a program's file name is on the list, without regard to case.
    pub fn contains(&self, file_name: &str) -> bool {
        self.0.contains(&PathKey::from_windows_path(file_name.trim()))
    }

    pub fn iter(&self) -> impl Iterator<Item = &ProgramName> {
        self.0.iter()
    }

    /// PR 6 (REQ-422, 加入不呼出名单 and the page's 加入): the list with `name`, and whether it was already there (its
    /// first spelling then stays).
    pub fn with(&self, name: ProgramName) -> (NoSummonList, Listed) {
        let mut set = self.0.clone();
        let listed = if set.insert(name) { Listed::Added } else { Listed::Already };
        (NoSummonList(set), listed)
    }

    /// PR 6 (the page's 移除): the list without `file_name`, compared without regard to case.
    pub fn without(&self, file_name: &str) -> NoSummonList {
        let key = PathKey::from_windows_path(file_name.trim());
        NoSummonList(self.0.iter().filter(|n| n.key != key).cloned().collect())
    }
}

/// What [`NoSummonList::with`] found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Listed {
    Added,
    Already,
}

/// What a command hotkey runs: an entry or a named action, never a content action (REQ-417). A named action this
/// build does not know is kept, so a file from a newer build still loads; its hotkey's target is then lost (REQ-419).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandTarget(EntryKey);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TargetError {
    Empty,
    ContentAction,
}

const ACTION_PREFIX: &str = "action|";

impl CommandTarget {
    pub fn new(key: EntryKey) -> Result<CommandTarget, TargetError> {
        if key.as_str().is_empty() {
            return Err(TargetError::Empty);
        }
        if key.as_str().strip_prefix(ACTION_PREFIX).is_some_and(|id| ContentKind::from_id(id).is_some()) {
            return Err(TargetError::ContentAction);
        }
        Ok(CommandTarget(key))
    }

    pub fn key(&self) -> &EntryKey {
        &self.0
    }
}

/// One command hotkey. Its hotkey is stored as written: a bad form, or one equal to an earlier entry's, loads and is
/// not registered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandHotkey {
    pub hotkey: Hotkey,
    pub target: CommandTarget,
}

/// 指令快捷键, in their order; at most [`COMMAND_HOTKEY_CAP`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CommandHotkeys(Vec<CommandHotkey>);

/// More command hotkeys than the cap.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Full;

impl CommandHotkeys {
    pub fn new(list: Vec<CommandHotkey>) -> Result<CommandHotkeys, Full> {
        if list.len() > COMMAND_HOTKEY_CAP {
            return Err(Full);
        }
        Ok(CommandHotkeys(list))
    }

    pub fn iter(&self) -> impl Iterator<Item = &CommandHotkey> {
        self.0.iter()
    }
}

/// 停用的条目: entries only. Actions are switched off in 03's own `actions.json`, so 设置 can never be here.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DisabledEntries(BTreeSet<EntryKey>);

/// The key at `index` names an action, not an entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NotAnEntry {
    pub index: usize,
}

impl DisabledEntries {
    pub fn new(keys: impl IntoIterator<Item = EntryKey>) -> Result<DisabledEntries, NotAnEntry> {
        let mut set = BTreeSet::new();
        for (index, key) in keys.into_iter().enumerate() {
            if key.as_str().starts_with(ACTION_PREFIX) {
                return Err(NotAnEntry { index });
            }
            set.insert(key);
        }
        Ok(DisabledEntries(set))
    }

    pub fn contains(&self, key: &EntryKey) -> bool {
        self.0.contains(key)
    }

    pub fn iter(&self) -> impl Iterator<Item = &EntryKey> {
        self.0.iter()
    }

    /// The set with `key` disabled or enabled (REQ-425); a key that names an action is refused, as [`Self::new`]
    /// refuses it.
    pub fn set(&self, key: &EntryKey, disabled: bool) -> Result<DisabledEntries, NotAnEntry> {
        if key.as_str().starts_with(ACTION_PREFIX) {
            return Err(NotAnEntry { index: 0 });
        }
        let mut set = self.0.clone();
        if disabled {
            set.insert(key.clone());
        } else {
            set.remove(key);
        }
        Ok(DisabledEntries(set))
    }
}

#[derive(Serialize, Deserialize)]
struct Stored<T> {
    v: u32,
    data: T,
}

/// The settings as the file writes them; a setting the file leaves out has its default, and a field this build does
/// not know is ignored.
#[derive(Serialize, Deserialize)]
#[serde(default)]
struct Raw {
    tray: bool,
    theme: ThemeMode,
    accent: RawAccent,
    /// A file from before it leaves it out: an accent that is not the one the preferences start with was chosen.
    #[serde(skip_serializing_if = "Option::is_none")]
    own_accent: Option<bool>,
    skin: RawSkin,
    show_character: bool,
    fullscreen_dnd: bool,
    no_summon: Vec<String>,
    command_hotkeys: Vec<RawCommandHotkey>,
    disabled_entries: Vec<String>,
    verbose_log: bool,
    take_back_summon: bool,
    pin_look: PinLook,
    launcher_width: LauncherWidth,
    frame_rate: FrameRate,
    win_tap_summon: bool,
    fullscreen_win_tap: FullscreenWinTap,
    language: UiLanguage,
    crash_notice: bool,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum RawAccent {
    Preset(String),
    Custom(String),
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum RawSkin {
    Default,
    Installed(String),
    Own,
}

#[derive(Serialize, Deserialize)]
struct RawCommandHotkey {
    hotkey: Hotkey,
    target: String,
}

impl From<&Prefs> for Raw {
    fn from(p: &Prefs) -> Raw {
        Raw {
            tray: p.tray,
            theme: p.theme,
            accent: match p.accent {
                Accent::Preset(preset) => RawAccent::Preset(preset.name().to_owned()),
                Accent::Custom(rgb) => RawAccent::Custom(rgb.hex()),
            },
            own_accent: Some(p.own_accent),
            skin: match &p.skin {
                SkinChoice::Default => RawSkin::Default,
                SkinChoice::Installed(id) => RawSkin::Installed(id.as_str().to_owned()),
                SkinChoice::Own => RawSkin::Own,
            },
            show_character: p.show_character,
            fullscreen_dnd: p.fullscreen_dnd,
            no_summon: p.no_summon.iter().map(|n| n.as_str().to_owned()).collect(),
            command_hotkeys: p.command_hotkeys.iter().map(|c| RawCommandHotkey { hotkey: c.hotkey, target: c.target.key().as_str().to_owned() }).collect(),
            disabled_entries: p.disabled_entries.iter().map(|k| k.as_str().to_owned()).collect(),
            verbose_log: p.verbose_log,
            take_back_summon: p.take_back_summon,
            pin_look: p.pin_look,
            launcher_width: p.launcher_width,
            frame_rate: p.frame_rate,
            win_tap_summon: p.win_tap_summon,
            fullscreen_win_tap: p.fullscreen_win_tap,
            language: p.language,
            crash_notice: p.crash_notice,
        }
    }
}

impl Default for Raw {
    fn default() -> Raw {
        let mut raw = Raw::from(&Prefs::default());
        raw.own_accent = None;
        raw
    }
}

/// The file's text for these settings.
pub fn encode(p: &Prefs) -> String {
    serde_json::to_string_pretty(&Stored { v: FORMAT_VERSION, data: Raw::from(p) }).expect("plain data serializes")
}

/// The settings in a file's text: a format this build knows, every value within its rules. Two spellings of one
/// program name are one entry, not an error.
/// Whether every place of the file that holds named fields is a JSON object: the file, `data`, and each command
/// hotkey with its hotkey. serde reads a struct from a JSON array too, field by field in declaration order, which
/// would give `{"v":1,"data":[false,"dark"]}` meaning; the format names its fields, so such a file is unreadable.
fn objects_where_expected(doc: &serde_json::Value) -> bool {
    let Some(data) = doc.get("data") else { return true };
    let Some(data) = data.as_object() else { return false };
    match data.get("command_hotkeys") {
        Some(serde_json::Value::Array(entries)) => {
            entries.iter().all(|e| e.as_object().is_some_and(|o| o.get("hotkey").is_none_or(serde_json::Value::is_object)))
        }
        _ => true,
    }
}

pub fn decode(text: &str) -> Result<Prefs, Refused> {
    #[derive(Deserialize)]
    struct Head {
        v: u32,
    }
    let doc: serde_json::Value = serde_json::from_str(text).map_err(|_| Refused::Unreadable)?;
    if !doc.is_object() {
        return Err(Refused::Unreadable);
    }
    let head = Head::deserialize(&doc).map_err(|_| Refused::Unreadable)?;
    if head.v != FORMAT_VERSION {
        return Err(Refused::Version(head.v));
    }
    if !objects_where_expected(&doc) {
        return Err(Refused::Unreadable);
    }
    let raw = Stored::<Raw>::deserialize(&doc).map_err(|_| Refused::Unreadable)?.data;
    let accent = match &raw.accent {
        RawAccent::Preset(name) => Accent::Preset(Preset::from_name(name).ok_or(Refused::Invalid(Field::Accent))?),
        RawAccent::Custom(hex) => Accent::Custom(parse_hex(hex).map_err(|_| Refused::Invalid(Field::Accent))?),
    };
    let skin = match &raw.skin {
        RawSkin::Default => SkinChoice::Default,
        RawSkin::Own => SkinChoice::Own,
        RawSkin::Installed(id) => SkinChoice::Installed(SkinId::new(id).ok_or(Refused::Invalid(Field::Skin))?),
    };
    let names = raw
        .no_summon
        .iter()
        .enumerate()
        .map(|(index, n)| ProgramName::new(n).map_err(|_| Refused::Invalid(Field::NoSummon { index })))
        .collect::<Result<Vec<_>, _>>()?;
    if raw.command_hotkeys.len() > COMMAND_HOTKEY_CAP {
        return Err(Refused::Invalid(Field::CommandHotkeysFull));
    }
    let commands = raw
        .command_hotkeys
        .iter()
        .enumerate()
        .map(|(index, c)| {
            let target = CommandTarget::new(EntryKey::new(c.target.as_str())).map_err(|_| Refused::Invalid(Field::CommandTarget { index }))?;
            Ok(CommandHotkey { hotkey: c.hotkey, target })
        })
        .collect::<Result<Vec<_>, Refused>>()?;
    let disabled = DisabledEntries::new(raw.disabled_entries.iter().map(|k| EntryKey::new(k.as_str())))
        .map_err(|e| Refused::Invalid(Field::DisabledEntry { index: e.index }))?;
    Ok(Prefs {
        tray: raw.tray,
        theme: raw.theme,
        accent,
        own_accent: raw.own_accent.unwrap_or(accent != Prefs::default().accent),
        skin,
        show_character: raw.show_character,
        fullscreen_dnd: raw.fullscreen_dnd,
        no_summon: NoSummonList::new(names),
        command_hotkeys: CommandHotkeys::new(commands).map_err(|_| Refused::Invalid(Field::CommandHotkeysFull))?,
        disabled_entries: disabled,
        verbose_log: raw.verbose_log,
        take_back_summon: raw.take_back_summon,
        pin_look: raw.pin_look,
        launcher_width: raw.launcher_width,
        frame_rate: raw.frame_rate,
        win_tap_summon: raw.win_tap_summon,
        fullscreen_win_tap: raw.fullscreen_win_tap,
        language: raw.language,
        crash_notice: raw.crash_notice,
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    const CTRL_ALT_L: Hotkey = Hotkey { ctrl: true, alt: true, shift: false, win: false, virtual_key: 0x4C };

    fn command(hotkey: Hotkey, target: &str) -> CommandHotkey {
        CommandHotkey { hotkey, target: CommandTarget::new(EntryKey::new(target)).unwrap() }
    }

    /// A value with every field away from its default.
    pub(crate) fn every_field_changed() -> Prefs {
        let bare_k = Hotkey { ctrl: false, alt: false, shift: false, win: false, virtual_key: 0x4B };
        Prefs {
            tray: false,
            theme: ThemeMode::Dark,
            accent: Accent::Custom(Rgb(0x3A, 0x7B, 0xD5)),
            own_accent: true,
            skin: SkinChoice::Installed(SkinId::new("sakura").unwrap()),
            show_character: false,
            fullscreen_dnd: false,
            no_summon: NoSummonList::new(["Game.exe", "obs64.exe"].map(|n| ProgramName::new(n).unwrap())),
            command_hotkeys: CommandHotkeys::new(vec![command(CTRL_ALT_L, "action|lock"), command(bare_k, "item|C:\\TOOLS\\A.EXE")]).unwrap(),
            disabled_entries: DisabledEntries::new([EntryKey::new("lnk|C:\\MENU\\X.LNK")]).unwrap(),
            verbose_log: true,
            take_back_summon: true,
            pin_look: PinLook::Focus,
            launcher_width: LauncherWidth::Narrow,
            frame_rate: FrameRate::Thirty,
            win_tap_summon: true,
            fullscreen_win_tap: FullscreenWinTap::Nothing,
            language: UiLanguage::English,
            crash_notice: false,
        }
    }

    fn with_data(data: &str) -> String {
        format!(r#"{{ "v": 1, "data": {data} }}"#)
    }

    /// PR 6 (B11): the pick menu and the list share one equality. Two spellings that differ only in a non-ASCII
    /// letter's case are one program; the first spelling stays.
    #[test]
    fn a_name_differing_only_in_non_ascii_case_is_one_entry() {
        let first = ProgramName::new("É.exe").unwrap();
        let second = ProgramName::new("é.EXE").unwrap();
        assert_eq!(first, second);
        let (list, listed) = NoSummonList::default().with(first);
        assert_eq!(listed, Listed::Added);
        let (list, listed) = list.with(second);
        assert_eq!(listed, Listed::Already);
        assert_eq!(list.iter().map(ProgramName::as_str).collect::<Vec<_>>(), ["É.exe"]);
        assert!(list.contains("é.exe"));
    }

    /// PR 6 (sketch 12.1, 移除): a removal named in another case takes that one entry off, whatever its spelling, and
    /// keeps every other name with its own spelling; a name not listed changes nothing.
    #[test]
    fn a_removal_in_another_case_takes_one_entry_and_keeps_the_others() {
        let names = ["Game.exe", "obs64.exe", "Steam.EXE"].map(|n| ProgramName::new(n).unwrap());
        let list = NoSummonList::new(names);
        let after = list.without("gAME.EXE");
        assert_eq!(after.iter().map(ProgramName::as_str).collect::<Vec<_>>(), ["obs64.exe", "Steam.EXE"]);
        assert!(!after.contains("game.exe"));
        let after = after.without(" STEAM.exe ");
        assert_eq!(after.iter().map(ProgramName::as_str).collect::<Vec<_>>(), ["obs64.exe"], "trimmed and folded as `contains` does");
        assert_eq!(after.without("Games.exe").iter().map(ProgramName::as_str).collect::<Vec<_>>(), ["obs64.exe"], "an unlisted name removes nothing");
        assert_eq!(list.iter().count(), 3, "the original list is not changed");
    }

    #[test]
    fn a_long_name_is_shortened_to_24_characters_with_its_extension() {
        let fits = ProgramName::new("abcdefghijklmnopqrst.exe").unwrap();
        assert_eq!(fits.short(), "abcdefghijklmnopqrst.exe", "24 characters: as written");
        let wide = ProgramName::new(&format!("{}.exe", "游".repeat(251))).unwrap();
        assert_eq!(wide.short(), format!("{}…{}.exe", "游".repeat(14), "游".repeat(5)));
        assert_eq!(wide.short().chars().count(), SHORT_CHARS);
        // A character outside the BMP is one character, never split.
        let astral = ProgramName::new(&format!("{}.exe", "😀".repeat(30))).unwrap();
        assert_eq!(astral.short().chars().count(), SHORT_CHARS);
    }

    #[test]
    fn two_names_that_shorten_alike_are_shown_in_full() {
        let a = ProgramName::new("abcdefghijklmnAA12345.exe").unwrap();
        let b = ProgramName::new("abcdefghijklmnBB12345.exe").unwrap();
        let c = ProgramName::new("game.exe").unwrap();
        assert_eq!(a.short(), b.short(), "the review's pair: the last nine characters are the same");
        assert_eq!(
            short_labels(&[a, b, c]),
            ["abcdefghijklmnAA12345.exe", "abcdefghijklmnBB12345.exe", "game.exe"],
            "both shown in full; the others as short() gives"
        );
    }

    #[test]
    fn prefs_round_trip_and_rules() {
        let p = every_field_changed();
        assert_eq!(decode(&encode(&p)), Ok(p.clone()));
        assert_eq!(decode(&with_data("{}")), Ok(Prefs::default()));
        assert_eq!(decode(r#"{ "v": 1, "data": { "tray": false, "mystery": [1, 2] } }"#).map(|p| p.tray), Ok(false), "an unknown field is ignored");
        assert_eq!(decode(r#"{ "v": 2, "data": {} }"#), Err(Refused::Version(2)));
        assert_eq!(decode(r#"{ "v": 1 }"#), Err(Refused::Unreadable), "no data");
        assert_eq!(decode("{ broken"), Err(Refused::Unreadable));
        assert_eq!(decode(&with_data(r#"{ "theme": "sepia" }"#)), Err(Refused::Unreadable), "an unknown mode");
        assert_eq!(decode(&with_data(r#"{ "pin_look": "plain" }"#)).map(|p| p.pin_look), Ok(PinLook::Plain));
        for (name, rate) in [("screen", FrameRate::Screen), ("60", FrameRate::Sixty), ("30", FrameRate::Thirty)] {
            assert_eq!(decode(&with_data(&format!(r#"{{ "frame_rate": "{name}" }}"#))).map(|p| p.frame_rate), Ok(rate));
        }
        for (name, width) in [("narrow", LauncherWidth::Narrow), ("medium", LauncherWidth::Medium), ("wide", LauncherWidth::Wide)] {
            assert_eq!(decode(&with_data(&format!(r#"{{ "launcher_width": "{name}" }}"#))).map(|p| p.launcher_width), Ok(width));
        }
        for (name, language, shown) in [("system", UiLanguage::System, Lang::En), ("zh-CN", UiLanguage::Chinese, Lang::Zh), ("en", UiLanguage::English, Lang::En)] {
            assert_eq!(decode(&with_data(&format!(r#"{{ "language": "{name}" }}"#))).map(|p| p.language), Ok(language));
            assert_eq!(language.lang(Lang::En), shown, "on an English Windows");
        }
        // 外观主题, and whether the accent was chosen: a file from before the two says it by the accent.
        assert_eq!(decode(&with_data(r#"{ "skin": "default" }"#)).map(|p| p.skin), Ok(SkinChoice::Default));
        assert_eq!(decode(&with_data(r#"{ "skin": { "installed": "sakura" } }"#)).map(|p| p.skin), Ok(p.skin.clone()));
        assert_eq!(decode(&with_data(r#"{ "skin": "own" }"#)).map(|p| (p.skin, p.show_character)), Ok((SkinChoice::Own, true)));
        assert_eq!(decode(&encode(&Prefs { skin: SkinChoice::Own, ..Prefs::default() })).map(|p| p.skin), Ok(SkinChoice::Own));
        for bad in ["", "..", "a/b", "Sakura"] {
            assert_eq!(decode(&with_data(&format!(r#"{{ "skin": {{ "installed": "{bad}" }} }}"#))), Err(Refused::Invalid(Field::Skin)), "{bad}");
        }
        for (data, own) in [
            (r#"{ "accent": { "preset": "blue" } }"#, false),
            (r#"{ "accent": { "preset": "pink" } }"#, true),
            (r#"{ "accent": { "preset": "blue" }, "own_accent": true }"#, true),
            (r#"{ "accent": { "preset": "pink" }, "own_accent": false }"#, false),
        ] {
            assert_eq!(decode(&with_data(data)).map(|p| p.own_accent), Ok(own), "{data}");
        }
        // The accent.
        assert_eq!(parse_hex("#3a7bd5"), parse_hex("#3A7BD5"));
        assert_eq!(parse_hex("#3a7bd5").map(Rgb::hex), Ok("#3A7BD5".to_string()));
        for bad in ["3A7BD5", "#3A7BD", "#3A7BD5F", "#GGGGGG", "#+1+2+3"] {
            assert_eq!(parse_hex(bad), Err(HexError), "{bad}");
        }
        let lower = decode(&with_data(r##"{ "accent": { "custom": "#3a7bd5" } }"##)).unwrap();
        assert_eq!(lower.accent, Accent::Custom(Rgb(0x3A, 0x7B, 0xD5)));
        assert!(encode(&lower).contains("#3A7BD5"), "written upper case");
        assert!(encode(&Prefs::default()).contains(r#""preset": "blue""#));
        assert_eq!(decode(&with_data(r#"{ "accent": { "preset": "mauve" } }"#)), Err(Refused::Invalid(Field::Accent)));
        assert_eq!(decode(&with_data(r#"{ "accent": { "custom": "blue" } }"#)), Err(Refused::Invalid(Field::Accent)));
        // Command hotkeys: bad forms and duplicates load; more than the cap, or a content action, do not.
        let bare = r#"{ "ctrl": false, "alt": false, "shift": false, "win": false, "virtual_key": 75 }"#;
        let two = with_data(&format!(r#"{{ "command_hotkeys": [ {{ "hotkey": {bare}, "target": "action|lock" }}, {{ "hotkey": {bare}, "target": "action|sleep" }} ] }}"#));
        assert_eq!(decode(&two).map(|p| p.command_hotkeys.iter().count()), Ok(2));
        let many: Vec<String> = (0..=COMMAND_HOTKEY_CAP).map(|i| format!(r#"{{ "hotkey": {bare}, "target": "item|{i}" }}"#)).collect();
        assert_eq!(decode(&with_data(&format!(r#"{{ "command_hotkeys": [{}] }}"#, many.join(",")))), Err(Refused::Invalid(Field::CommandHotkeysFull)));
        assert_eq!(CommandHotkeys::new(vec![command(CTRL_ALT_L, "action|lock"); COMMAND_HOTKEY_CAP]).map(|c| c.iter().count()), Ok(COMMAND_HOTKEY_CAP));
        let content = with_data(&format!(r#"{{ "command_hotkeys": [ {{ "hotkey": {bare}, "target": "item|a" }}, {{ "hotkey": {bare}, "target": "action|web-search" }} ] }}"#));
        assert_eq!(decode(&content), Err(Refused::Invalid(Field::CommandTarget { index: 1 })));
        assert_eq!(CommandTarget::new(EntryKey::new("")), Err(TargetError::Empty));
        assert!(CommandTarget::new(EntryKey::new("action|from-a-newer-build")).is_ok(), "kept; REQ-419 marks it lost");
        // The do-not-summon list.
        for (bad, why) in [("FinalTools.EXE", NameError::Ours), ("a\\b.exe", NameError::NotAFileName), ("  ", NameError::Empty), ("..", NameError::NotAFileName), ("a\tb.exe", NameError::NotAFileName)] {
            assert_eq!(ProgramName::new(bad).err(), Some(why), "{bad:?}");
        }
        assert_eq!(ProgramName::new(&"a".repeat(256)).err(), Some(NameError::NotAFileName));
        assert!(ProgramName::new(&"a".repeat(255)).is_ok());
        assert_eq!(decode(&with_data(r#"{ "no_summon": ["Game.exe", "finaltools.exe"] }"#)), Err(Refused::Invalid(Field::NoSummon { index: 1 })));
        let merged = decode(&with_data(r#"{ "no_summon": [" Game.exe ", "game.EXE"] }"#)).unwrap();
        assert_eq!(merged.no_summon.iter().map(ProgramName::as_str).collect::<Vec<_>>(), vec!["Game.exe"], "one entry, the first spelling");
        assert!(merged.no_summon.contains("GAME.exe"));
        assert!(!merged.no_summon.contains("Games.exe"));
        // Disabled entries.
        assert_eq!(decode(&with_data(r#"{ "disabled_entries": ["lnk|a", "action|lock"] }"#)), Err(Refused::Invalid(Field::DisabledEntry { index: 1 })));
        assert_eq!(DisabledEntries::new([EntryKey::new("action|settings")]), Err(NotAnEntry { index: 0 }));
    }

    /// REQ-425: the page's setter adds and removes an entry and refuses an action's key, 设置's too.
    #[test]
    fn disabled_entries_set_takes_entries_only() {
        let set = DisabledEntries::default().set(&EntryKey::new("lnk|a"), true).unwrap();
        assert!(set.contains(&EntryKey::new("lnk|a")));
        assert_eq!(set.set(&EntryKey::new("lnk|a"), false), Ok(DisabledEntries::default()));
        assert_eq!(set.set(&EntryKey::new("action|settings"), true), Err(NotAnEntry { index: 0 }), "设置 can never be in the set");
    }

    /// The format of spec 2.9's file as this build writes it: the wrapper, the names, and a hotkey in 01's form.
    #[test]
    fn the_file_reads_from_outside() {
        let text = r##"{ "v": 1, "data": {
            "tray": true, "theme": "system", "accent": { "custom": "#3A7BD5" }, "fullscreen_dnd": true,
            "no_summon": ["Game.exe", "obs64.exe"],
            "command_hotkeys": [
              { "hotkey": { "ctrl": true, "alt": true, "shift": false, "win": false, "virtual_key": 76 }, "target": "action|lock" } ],
            "disabled_entries": ["lnk|x"], "verbose_log": false } }"##;
        let p = decode(text).unwrap();
        assert_eq!(p.command_hotkeys.iter().next().map(|c| c.hotkey), Some(CTRL_ALT_L));
        assert_eq!(p.no_summon.iter().count(), 2);
        assert!(p.disabled_entries.contains(&EntryKey::new("lnk|x")));
        assert!(p.crash_notice, "a file from before 意外退出后提示 has it on");
        assert_eq!(decode(&encode(&p)), Ok(p));
    }

    /// Codex 4: `data`, and each place of the file that holds named fields, must be a JSON object. An array would be
    /// read field by field in declaration order (tray off, dark theme); every other type is refused as well.
    #[test]
    fn a_file_whose_fields_are_not_named_is_unreadable() {
        for data in [r#"[false,"dark"]"#, "[]", "null", "true", "0", r#""dark""#] {
            assert_eq!(decode(&with_data(data)), Err(Refused::Unreadable), "data: {data}");
        }
        assert_eq!(decode(r#"[1,{"tray":false}]"#), Err(Refused::Unreadable), "the file itself as an array");
        assert_eq!(decode(r#"{"v":2,"data":[false]}"#), Err(Refused::Version(2)), "a newer file is named as newer");
        let hotkey = r#"{"ctrl":true,"alt":true,"shift":false,"win":false,"virtual_key":76}"#;
        let entry = |e: &str| with_data(&format!(r#"{{"command_hotkeys":[{e}]}}"#));
        assert!(decode(&entry(&format!(r#"{{"hotkey":{hotkey},"target":"item|1"}}"#))).is_ok(), "the named form loads");
        assert_eq!(decode(&entry(&format!(r#"[{hotkey},"item|1"]"#))), Err(Refused::Unreadable), "an entry as an array");
        assert_eq!(decode(&entry(r#"{"hotkey":[true,true,false,false,76],"target":"item|1"}"#)), Err(Refused::Unreadable), "a hotkey as an array");
        assert_eq!(decode(&with_data("{}")), Ok(Prefs::default()));
    }
}
