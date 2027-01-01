//! The backup file (REQ-433, REQ-434) and restore defaults (REQ-435).
//!
//! A backup is one JSON object: `format` and `v`, then each settings group as its own file's object (`{"v":1,
//! "data":{...}}`), the startup entry's state (D2) and the command data. Import reads each group with the decoder the
//! store uses for its file, then applies the rules the settings window applies and the files' decoders do not: a
//! hotkey's form (REQ-414), no two global hotkeys equal (REQ-416 ①), 03's custom command while it is chosen (REQ-333),
//! and the command data's own rules (REQ-426, REQ-427). The first item that breaks a rule is named, and nothing is
//! imported (REQ-434). Import never loosens a rule; export runs the same check over what it writes, so a value that
//! breaks a rule is warned about before it is written (PR 1's Q2).
//!
//! A backup holds no clipboard history, recents, usage history, remembered position or log (REQ-433, SAFE-406), and of the
//! screenshots and recordings only 15's settings, whose paths are the folders the person added (15's SAFE-1505).

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

use ft_actions_core::registry::{Builtin, ContentKind, Named};
use ft_actions_core::search::{EngineError, TemplateError};
use ft_actions_core::settings::{self as actions, ActionSettings, TerminalSetting};
use ft_actions_core::terminal::{CommandError, Terminal};
use ft_clip_core::settings::{self as clip, ClipSettings};
use ft_common::summon::Hotkey;
use ft_launcher_core::catalog::EntryKey;
use ft_launcher_core::settings::Settings;
use ft_launcher_core::user::{alias_key, UserData, UserItem};
use serde::{Deserialize, Serialize};

use crate::groups::{self, Field, Group, Refused, Value};
use crate::hotkey::{form, FormError};
use crate::keyname::{self, OemNames};
use crate::prefs::Prefs;

/// The value of `format`.
pub const FORMAT: &str = "finaltools-backup";
/// The format version this build writes and reads.
pub const VERSION: u32 = 1;
/// The largest file import reads. A backup with 100 command hotkeys, a thousand user items and their aliases is far
/// below it.
pub const SIZE_CAP: u64 = 4 * 1024 * 1024;

/// 自添条目, 别名, 固定 and its order: the command data a backup carries besides the settings (REQ-433). The disabled
/// set, command hotkeys, engines and the do-not-summon list travel in their groups.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommandData {
    pub user_items: Vec<UserItem>,
    pub aliases: BTreeMap<EntryKey, Vec<String>>,
    pub pinned: Vec<EntryKey>,
}

impl CommandData {
    pub fn of(u: &UserData) -> CommandData {
        CommandData { user_items: u.user_items.clone(), aliases: u.aliases.clone(), pinned: u.pinned.clone() }
    }

    /// `live` with its command data replaced (REQ-434: replaced, not merged). Recents, usage history and the
    /// remembered position stay as they are; a dropped user item keeps its usage history (D3).
    pub fn apply_to(&self, live: &UserData) -> UserData {
        UserData { user_items: self.user_items.clone(), aliases: self.aliases.clone(), pinned: self.pinned.clone(), ..live.clone() }
    }
}

/// Everything a backup holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Backup {
    pub launcher: Settings,
    pub clipboard: ClipSettings,
    pub actions: ActionSettings,
    pub prefs: Prefs,
    /// 开机启动 as it really was at export (D2, REQ-410).
    pub autostart: bool,
    pub commands: CommandData,
}

/// A part of the file, in the order the file writes them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    Launcher,
    Clipboard,
    Actions,
    Preferences,
    Autostart,
    Commands,
}

impl Section {
    pub const ALL: [Section; 6] =
        [Section::Launcher, Section::Clipboard, Section::Actions, Section::Preferences, Section::Autostart, Section::Commands];

    /// The key in the file.
    pub fn key(self) -> &'static str {
        match self {
            Section::Launcher => "launcher",
            Section::Clipboard => "clipboard",
            Section::Actions => "actions",
            Section::Preferences => "preferences",
            Section::Autostart => "autostart",
            Section::Commands => "commands",
        }
    }

    fn group(self) -> Option<Group> {
        match self {
            Section::Launcher => Some(Group::Launcher),
            Section::Clipboard => Some(Group::Clipboard),
            Section::Actions => Some(Group::Actions),
            Section::Preferences => Some(Group::Preferences),
            Section::Autostart | Section::Commands => None,
        }
    }
}

/// The item import names when it refuses one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Item {
    /// A whole part of the file.
    Section(Section),
    SummonHotkey,
    HistoryHotkey,
    PinnedLimit,
    RecentsLimit,
    InputRetention,
    Clipboard(clip::Setting),
    BringIn,
    /// The engine at `index`, named as the file names it.
    Engine { index: usize, name: String },
    CustomCommand,
    Accent,
    Skin,
    CommandHotkeys,
    CommandHotkey { index: usize },
    CommandTarget { index: usize },
    NoSummon { index: usize },
    DisabledEntry { index: usize },
    UserItem { index: usize },
    /// The alias at `position` of the entry at `entry` in the file's alias list (in key order).
    Alias { entry: usize, position: usize, alias: String },
    /// The aliases of the entry at `entry` in the file's alias list, as a whole.
    AliasEntry { entry: usize },
    Pinned { index: usize },
    /// An id in 03's list of switched-off actions, at `index`.
    ActionDisabled { index: usize },
    /// 15's 识别语言.
    ShotLanguage,
    /// 15's 另外搜索的文件夹.
    ShotFolders,
    ShotFolder { index: usize },
    /// A member of an object in the file, by its name.
    Member(String),
}

/// Why an item is refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Why {
    Missing,
    /// Not the shape this format gives it.
    Malformed,
    OutOfRange,
    Form(Hotkey, FormError),
    /// Equal to another global hotkey of the backup.
    SameAs(Hotkey, Box<Item>),
    Engine(EngineError),
    Command(CommandError),
    /// Empty, or only white space.
    Blank,
    /// A second one of something there may be one of.
    Duplicate,
    /// A content action, which cannot be a target or pinned (REQ-417, REQ-425).
    ContentAction,
    /// More than the list may hold, which is this many.
    TooMany(usize),
    /// 设置, which nothing switches off (SAFE-401).
    Settings,
    /// A named action, which has no aliases (REQ-425: aliases are for entries).
    ActionAlias,
}

/// Why a file was not imported; nothing changed (REQ-434).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ImportError {
    /// The file could not be read; the text names the system's reason.
    Unread(String),
    TooLarge,
    /// Not UTF-8 or not JSON, a file cut short among them.
    Unreadable,
    NotABackup,
    /// A newer format version, of the file or of one of its groups.
    Newer(u32),
    Invalid { item: Item, why: Why },
}

fn invalid(item: Item, why: Why) -> ImportError {
    ImportError::Invalid { item, why }
}

#[derive(Serialize)]
struct Out<'a> {
    format: &'a str,
    v: u32,
    launcher: serde_json::Value,
    clipboard: serde_json::Value,
    actions: serde_json::Value,
    preferences: serde_json::Value,
    autostart: bool,
    commands: &'a CommandData,
}

fn as_json(v: Value) -> serde_json::Value {
    serde_json::from_str(&v.encode()).expect("each module's encoder writes JSON")
}

/// The file's text: readable in a text editor (REQ-433).
pub fn encode(b: &Backup) -> String {
    let out = Out {
        format: FORMAT,
        v: VERSION,
        launcher: as_json(Value::Launcher(b.launcher.clone())),
        clipboard: as_json(Value::Clipboard(b.clipboard)),
        actions: as_json(Value::Actions(b.actions.clone())),
        preferences: as_json(Value::Preferences(b.prefs.clone())),
        autostart: b.autostart,
        commands: &b.commands,
    };
    serde_json::to_string_pretty(&out).expect("plain data serializes")
}

/// The file's text, unless it is larger than import takes ([`SIZE_CAP`]): an export never writes a file the same
/// program refuses (finding 10).
pub fn export_text(b: &Backup) -> Option<String> {
    Some(encode(b)).filter(|t| t.len() as u64 <= SIZE_CAP)
}

/// Add the effective screenshot values before checking the combined size.
pub fn export_with_screenshot(b: &Backup, screenshot: &str) -> Option<String> {
    let mut doc: serde_json::Value = serde_json::from_str(&encode(b)).ok()?;
    doc["screenshot"] = serde_json::from_str(screenshot).ok()?;
    let text = serde_json::to_string_pretty(&doc).ok()?;
    (text.len() as u64 <= SIZE_CAP).then_some(text)
}

pub fn decode_with_screenshot(bytes: &[u8]) -> Result<(Backup, Option<String>), ImportError> {
    let doc = parse_document(bytes)?;
    let backup = decode_document(&doc)?;
    Ok((backup, doc.get("screenshot").map(ToString::to_string)))
}

/// A backup from a file's bytes: every rule checked, the first broken one named.
pub fn decode(bytes: &[u8]) -> Result<Backup, ImportError> {
    decode_document(&parse_document(bytes)?)
}

fn parse_document(bytes: &[u8]) -> Result<serde_json::Value, ImportError> {
    if bytes.len() as u64 > SIZE_CAP {
        return Err(ImportError::TooLarge);
    }
    let text = std::str::from_utf8(bytes).map_err(|_| ImportError::Unreadable)?;
    // Members repeated in one object are refused before anything else reads the text: a reader that keeps one of
    // them would let a valid value hide an invalid one (finding 8).
    let repeated = RefCell::new(None);
    if serde::de::DeserializeSeed::deserialize(NoRepeats(&repeated), &mut serde_json::Deserializer::from_str(text)).is_err() {
        return Err(match repeated.into_inner() {
            Some(name) => invalid(Item::Member(name), Why::Duplicate),
            None => ImportError::Unreadable,
        });
    }
    serde_json::from_str(text).map_err(|_| ImportError::Unreadable)
}

fn decode_document(doc: &serde_json::Value) -> Result<Backup, ImportError> {
    let Some(top) = doc.as_object() else { return Err(ImportError::NotABackup) };
    if top.get("format").and_then(serde_json::Value::as_str) != Some(FORMAT) {
        return Err(ImportError::NotABackup);
    }
    match top.get("v").and_then(serde_json::Value::as_u64) {
        Some(v) if v == u64::from(VERSION) => {}
        Some(v) if v > u64::from(VERSION) => return Err(ImportError::Newer(u32::try_from(v).unwrap_or(u32::MAX))),
        _ => return Err(ImportError::NotABackup),
    }
    let section = |s: Section| top.get(s.key()).ok_or_else(|| invalid(Item::Section(s), Why::Missing));
    let mut values = Vec::new();
    for s in [Section::Launcher, Section::Clipboard, Section::Actions, Section::Preferences] {
        values.push(group(s, section(s)?)?);
    }
    let autostart = section(Section::Autostart)?.as_bool().ok_or_else(|| invalid(Item::Section(Section::Autostart), Why::Malformed))?;
    let commands = commands(section(Section::Commands)?)?;
    let [Value::Launcher(launcher), Value::Clipboard(clipboard), Value::Actions(actions), Value::Preferences(prefs)] =
        <[Value; 4]>::try_from(values).map_err(|_| ImportError::NotABackup)?
    else {
        return Err(ImportError::NotABackup);
    };
    let b = Backup { launcher, clipboard, actions, prefs, autostart, commands };
    check(&b)?;
    Ok(b)
}

/// Walks JSON text and fails at the first object that repeats a member, whose name it keeps.
struct NoRepeats<'a>(&'a RefCell<Option<String>>);

impl<'de> serde::de::DeserializeSeed<'de> for NoRepeats<'_> {
    type Value = ();

    fn deserialize<D: serde::Deserializer<'de>>(self, d: D) -> Result<(), D::Error> {
        d.deserialize_any(self)
    }
}

impl<'de> serde::de::Visitor<'de> for NoRepeats<'_> {
    type Value = ();

    fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("JSON text")
    }

    fn visit_bool<E>(self, _: bool) -> Result<(), E> {
        Ok(())
    }

    fn visit_i64<E>(self, _: i64) -> Result<(), E> {
        Ok(())
    }

    fn visit_u64<E>(self, _: u64) -> Result<(), E> {
        Ok(())
    }

    fn visit_f64<E>(self, _: f64) -> Result<(), E> {
        Ok(())
    }

    fn visit_str<E>(self, _: &str) -> Result<(), E> {
        Ok(())
    }

    fn visit_unit<E>(self) -> Result<(), E> {
        Ok(())
    }

    fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut seq: A) -> Result<(), A::Error> {
        while seq.next_element_seed(NoRepeats(self.0))?.is_some() {}
        Ok(())
    }

    fn visit_map<A: serde::de::MapAccess<'de>>(self, mut map: A) -> Result<(), A::Error> {
        let mut seen = BTreeSet::new();
        while let Some(name) = map.next_key::<String>()? {
            if !seen.insert(name.clone()) {
                *self.0.borrow_mut() = Some(name);
                return Err(serde::de::Error::custom("a repeated member"));
            }
            map.next_value_seed(NoRepeats(self.0))?;
        }
        Ok(())
    }
}

/// One group's section through the decoder the store uses for its file. The section and its `data` must be objects:
/// 01's and 03's own decoders would read an array field by field, which a backup never writes.
fn group(s: Section, json: &serde_json::Value) -> Result<Value, ImportError> {
    let g = s.group().expect("a group section");
    let malformed = || invalid(Item::Section(s), Why::Malformed);
    let obj = json.as_object().ok_or_else(malformed)?;
    if let Some(v) = obj.get("v").and_then(serde_json::Value::as_u64) {
        if v > u64::from(VERSION) {
            return Err(ImportError::Newer(u32::try_from(v).unwrap_or(u32::MAX)));
        }
    }
    if !obj.get("data").is_some_and(serde_json::Value::is_object) {
        return Err(malformed());
    }
    let text = json.to_string();
    if g == Group::Actions {
        // 03's decoder leaves 设置 out of the switched-off actions without a word: refused here, before it can.
        if let Some(list) = obj["data"].get("disabled").and_then(serde_json::Value::as_array) {
            let settings = Builtin::Named(Named::Settings).id();
            if let Some(index) = list.iter().position(|id| id.as_str() == Some(settings)) {
                return Err(invalid(Item::ActionDisabled { index }, Why::Settings));
            }
        }
        // 03's own error names the engine.
        return match actions::decode(&text) {
            Ok(a) => Ok(Value::Actions(a)),
            Err(actions::LoadError::BringIn(_)) => Err(invalid(Item::BringIn, Why::OutOfRange)),
            Err(actions::LoadError::Engine { index, error }) => {
                let name = obj["data"]["engines"][index]["name"].as_str().unwrap_or_default().to_string();
                Err(invalid(Item::Engine { index, name }, Why::Engine(error)))
            }
            Err(actions::LoadError::Version(v)) if v > VERSION => Err(ImportError::Newer(v)),
            Err(_) => Err(malformed()),
        };
    }
    groups::decode(g, &text).map_err(|e| match e {
        Refused::Unreadable => malformed(),
        Refused::Version(v) if v > VERSION => ImportError::Newer(v),
        Refused::Version(_) => malformed(),
        Refused::Invalid(field) => {
            let (item, why) = match field {
                Field::PinnedLimit => (Item::PinnedLimit, Why::OutOfRange),
                Field::RecentsLimit => (Item::RecentsLimit, Why::OutOfRange),
                Field::InputRetention => (Item::InputRetention, Why::OutOfRange),
                Field::Clipboard(c) => (Item::Clipboard(c), Why::OutOfRange),
                Field::Actions => (Item::Section(Section::Actions), Why::Malformed),
                Field::Accent => (Item::Accent, Why::Malformed),
                Field::Skin => (Item::Skin, Why::Malformed),
                Field::ShotLanguage => (Item::ShotLanguage, Why::Malformed),
                Field::ShotFoldersFull => (Item::ShotFolders, Why::TooMany(groups::SHOT_FOLDERS)),
                Field::ShotFolder { index } => (Item::ShotFolder { index }, Why::Malformed),
                Field::CommandHotkeysFull => (Item::CommandHotkeys, Why::TooMany(crate::prefs::COMMAND_HOTKEY_CAP)),
                Field::CommandTarget { index } => {
                    let raw = obj["data"]["command_hotkeys"][index]["target"].as_str().unwrap_or_default();
                    (Item::CommandTarget { index }, if raw.is_empty() { Why::Blank } else { Why::ContentAction })
                }
                Field::NoSummon { index } => (Item::NoSummon { index }, Why::Malformed),
                Field::DisabledEntry { index } => (Item::DisabledEntry { index }, Why::Malformed),
            };
            invalid(item, why)
        }
    })
}

fn commands(json: &serde_json::Value) -> Result<CommandData, ImportError> {
    let malformed = || invalid(Item::Section(Section::Commands), Why::Malformed);
    let obj = json.as_object().ok_or_else(malformed)?;
    for key in ["user_items", "aliases", "pinned"] {
        if !obj.contains_key(key) {
            return Err(malformed());
        }
    }
    let items_are_objects = obj["user_items"].as_array().is_some_and(|a| a.iter().all(serde_json::Value::is_object));
    if !items_are_objects || !obj["aliases"].is_object() {
        return Err(malformed());
    }
    let mut c = CommandData::deserialize(json).map_err(|_| malformed())?;
    // Aliases are stored trimmed, as 01 stores them.
    for list in c.aliases.values_mut() {
        for a in list.iter_mut() {
            *a = a.trim().to_string();
        }
    }
    Ok(c)
}

/// The rules the settings window applies that the files' decoders do not. Export runs it over what it would write.
pub fn check(b: &Backup) -> Result<(), ImportError> {
    // Each group as its file's decoder reads it, in the order import reads them, so export warns of exactly what
    // import would refuse.
    let parts = [
        (Section::Launcher, Value::Launcher(b.launcher.clone())),
        (Section::Clipboard, Value::Clipboard(b.clipboard)),
        (Section::Actions, Value::Actions(b.actions.clone())),
        (Section::Preferences, Value::Preferences(b.prefs.clone())),
    ];
    for (s, v) in parts {
        group(s, &as_json(v))?;
    }
    // Hotkeys: each one's form, then no two equal (REQ-414, REQ-416 ①).
    let mut global: Vec<(Item, Hotkey)> = vec![(Item::SummonHotkey, b.launcher.hotkey), (Item::HistoryHotkey, b.clipboard.hotkey)];
    global.extend(b.prefs.command_hotkeys.iter().enumerate().map(|(index, c)| (Item::CommandHotkey { index }, c.hotkey)));
    for (i, (item, hk)) in global.iter().enumerate() {
        if let Err(e) = form(*hk) {
            return Err(invalid(item.clone(), Why::Form(*hk, e)));
        }
        if let Some((other, _)) = global[..i].iter().find(|(_, h)| h == hk) {
            return Err(invalid(item.clone(), Why::SameAs(*hk, Box::new(other.clone()))));
        }
    }
    // 03's custom command, while it is the chosen terminal (REQ-333, D7).
    if b.actions.terminal.choice() == Terminal::Custom {
        if let Err(e) = TerminalSetting::new(Terminal::Custom, b.actions.terminal.custom_command()) {
            return Err(invalid(Item::CustomCommand, Why::Command(e)));
        }
    }
    // User items (REQ-426: one entry per path).
    let mut paths = BTreeSet::new();
    for (index, u) in b.commands.user_items.iter().enumerate() {
        if u.path.trim().is_empty() {
            return Err(invalid(Item::UserItem { index }, Why::Blank));
        }
        if !paths.insert(EntryKey::for_user_item(&u.path)) {
            return Err(invalid(Item::UserItem { index }, Why::Duplicate));
        }
    }
    // Aliases (REQ-425, REQ-427, D4): on entries only, not on actions, named or content (G1-9; an id no action of this
    // build has stays as it is); not blank; no two of one entry equal after 01's REQ-41 folding, compared through
    // 01's own key, one set per entry (finding 9).
    for (entry, (key, list)) in b.commands.aliases.iter().enumerate() {
        if key.as_str().strip_prefix("action|").and_then(Builtin::from_id).is_some() {
            return Err(invalid(Item::AliasEntry { entry }, Why::ActionAlias));
        }
        let mut seen = BTreeSet::new();
        for (position, alias) in list.iter().enumerate() {
            let item = || Item::Alias { entry, position, alias: alias.clone() };
            let Some(k) = alias_key(alias) else { return Err(invalid(item(), Why::Blank)) };
            if !seen.insert(k) {
                return Err(invalid(item(), Why::Duplicate));
            }
        }
    }
    // Pinned: once each, never a content action (REQ-425).
    let mut pinned = BTreeSet::new();
    for (index, key) in b.commands.pinned.iter().enumerate() {
        if key.as_str().strip_prefix("action|").is_some_and(|id| ContentKind::from_id(id).is_some()) {
            return Err(invalid(Item::Pinned { index }, Why::ContentAction));
        }
        if !pinned.insert(key) {
            return Err(invalid(Item::Pinned { index }, Why::Duplicate));
        }
    }
    Ok(())
}

/// What restore defaults gives (REQ-435): every setting at its default, the startup entry on (D2). Kept (D11): the
/// disabled set (disabled entries and 03's switched-off actions), command hotkeys, search engines and the
/// do-not-summon list. The command data, recents, usage history and clipboard history are not settings and are not
/// touched.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Restored {
    pub launcher: Settings,
    pub clipboard: ClipSettings,
    pub actions: ActionSettings,
    pub prefs: Prefs,
    pub autostart: bool,
}

/// `summon` and `history` are the hotkeys 恢复默认 gives on the 快捷键 page (`settings::hotkeys::default_of`), so a
/// test build restores its own odd chords.
pub fn restore_defaults(now_actions: &ActionSettings, now_prefs: &Prefs, summon: Hotkey, history: Hotkey) -> Restored {
    Restored {
        launcher: Settings { hotkey: summon, ..Settings::default() },
        clipboard: ClipSettings { hotkey: history, ..ClipSettings::default() },
        actions: ActionSettings { engines: now_actions.engines.clone(), disabled: now_actions.disabled.clone(), ..ActionSettings::default() },
        prefs: Prefs {
            no_summon: now_prefs.no_summon.clone(),
            command_hotkeys: now_prefs.command_hotkeys.clone(),
            disabled_entries: now_prefs.disabled_entries.clone(),
            ..Prefs::default()
        },
        autostart: true,
    }
}

/// How a replace's summon and history hotkeys reach the program. The apply path refuses a summon hotkey equal to the
/// history hotkey in effect, and the other way round (02's REQ-249), so the order matters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HotkeyOrder {
    SummonFirst,
    /// The new summon hotkey is the history hotkey in effect: the history's changes first.
    HistoryFirst,
    /// The two are exchanged: neither order works. Both keep the values in effect, written so too, so the files and
    /// the program agree; the notice names both ([`text::swapped`]).
    Swapped,
}

pub fn hotkey_order(summon_now: Hotkey, history_now: Hotkey, summon_new: Hotkey, history_new: Hotkey) -> HotkeyOrder {
    if summon_new != summon_now && summon_new == history_now && history_new == summon_now {
        HotkeyOrder::Swapped
    } else if summon_new != summon_now && summon_new == history_now {
        HotkeyOrder::HistoryFirst
    } else {
        HotkeyOrder::SummonFirst
    }
}

/// D11 after a restore, from the table itself (review 13): each command row the summon or the history took its value
/// from, in list order, as `(index, of_history)`. The row stays in the list and is unavailable; the notice names it.
/// A row that waits on an earlier command row is not one of them.
pub fn taken_by_globals(table: &crate::table::HotkeyTable) -> Vec<(usize, bool)> {
    use crate::table::{Slot, Status, Why};
    table
        .commands()
        .iter()
        .enumerate()
        .filter_map(|(i, c)| match c.row.status {
            Status::Unavailable(Why::SameAs(Slot::Summon)) => Some((i, false)),
            Status::Unavailable(Why::SameAs(Slot::History)) => Some((i, true)),
            _ => None,
        })
        .collect()
}

/// The startup entry as an import or a restore reaches it (J5a): the raw Run value and its approval twin, read
/// together, written and removed. The approval value is never written (D6).
pub trait StartupIo {
    fn read(&self) -> Result<crate::startup::RawEntry, String>;
    fn write(&self, command: &str) -> Result<(), String>;
    fn remove(&self) -> Result<(), String>;
}

/// Why the startup entry an import or a restore asked for was not applied (J5b).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartupNotApplied {
    /// The system switched the entry off: the 常规 page does not switch it on either (Q6 a).
    Disabled,
    /// Not read, not written, or not read back in the requested state.
    Failed,
}

/// Applies the startup entry once for an import or a restore (J5a, D2), by the 常规 page's rule. On writes the entry
/// for `this_exe` and is refused when the system switched the entry off; off removes the Run value, whichever program
/// it names. The raw value, the executable it names and the approval are told apart: on is in place when an entry for
/// this executable runs (no approval value, or an enabled one); off is in place when there is no Run value at all,
/// whatever it holds. An entry already in place is left; applied means the requested state was read back. `this_exe`
/// is `None` when the program's own path is unknown.
pub fn apply_startup(io: &dyn StartupIo, this_exe: Option<&std::path::Path>, on: bool, log: &mut dyn FnMut(String)) -> Result<(), StartupNotApplied> {
    use crate::startup::{classify, command_line, Approval, RawEntry};
    let Some(exe) = this_exe else {
        log("startup (import or restore): the program's own path is unknown; not applied".into());
        return Err(StartupNotApplied::Failed);
    };
    let in_place = |raw: &RawEntry| {
        if on {
            matches!(classify(raw, exe).entry, Some(e) if e.matches_this && matches!(e.approval, Approval::Absent | Approval::Enabled))
        } else {
            raw.command.is_none()
        }
    };
    let read = |what: &str, log: &mut dyn FnMut(String)| {
        io.read().map_err(|e| {
            log(format!("startup (import or restore): not read {what} ({e}); not applied"));
            StartupNotApplied::Failed
        })
    };
    let now = read("before", log)?;
    if in_place(&now) {
        return Ok(());
    }
    if on && matches!(classify(&now, exe).entry, Some(e) if e.approval == Approval::Disabled) {
        log("startup (import or restore): switched off by the system; not switched on from here".into());
        return Err(StartupNotApplied::Disabled);
    }
    let result = if on {
        match command_line(exe) {
            Ok(command) => io.write(&command),
            Err(_) => Err("the program's path is too long".to_string()),
        }
    } else {
        io.remove()
    };
    log(format!("startup (import or restore): {} -> {result:?}", if on { "write" } else { "remove" }));
    result.map_err(|_| StartupNotApplied::Failed)?;
    let back = read("back", log)?;
    if in_place(&back) {
        Ok(())
    } else {
        log("startup (import or restore): not read back in the requested state; not applied".into());
        Err(StartupNotApplied::Failed)
    }
}

/// The user-visible texts (REQ-433 to REQ-435, SAFE-404).
pub mod text {
    use ft_common::lang::Text;
    use ft_common::{tr, trf};

    use super::*;

    pub const EXPORT: Text = Text::new("导出备份…", "Export Backup…");
    pub const IMPORT: Text = Text::new("导入备份…", "Import Backup…");
    pub const RESTORE: Text = Text::new("恢复默认设置…", "Restore Default Settings…");
    /// The import's confirm step; its default button is 取消.
    pub const IMPORT_ASK: Text = Text::new("导入这份备份将替换当前的全部设置项，以及应用与动作的数据（自添条目、别名、固定、停用清单、快捷键、搜索引擎、不呼出名单），不是合并。剪贴板历史与使用历史不受影响。", "Importing this backup replaces all your current settings and the data of your apps and actions (items you added, aliases, pins, turned-off items, their shortcuts, search engines, and the Do-Not-Summon List). It doesn’t merge them. Your clipboard history and usage history aren’t affected.");
    /// [`IMPORT_ASK`] when the confirm step also says how many items of the clipboard history go (fix round 3, G2 2):
    /// the clipboard history is not said to be unaffected; the usage history still is.
    pub const IMPORT_ASK_REMOVING: Text = Text::new("导入这份备份将替换当前的全部设置项，以及应用与动作的数据（自添条目、别名、固定、停用清单、快捷键、搜索引擎、不呼出名单），不是合并。使用历史不受影响。", "Importing this backup replaces all your current settings and the data of your apps and actions (items you added, aliases, pins, turned-off items, their shortcuts, search engines, and the Do-Not-Summon List). It doesn’t merge them. Your usage history isn’t affected.");
    pub const IMPORT_YES: Text = Text::new("导入", "Import");
    /// The restore's confirm step; its default button is 取消.
    pub const RESTORE_ASK: Text = Text::new("全部设置项将回到默认值，开机启动将开启。自添条目、别名、固定、停用清单、应用与动作的快捷键、搜索引擎、不呼出名单、使用历史与剪贴板历史不受影响。", "All settings will be restored to their defaults, and FinalTools will start with Windows. Items you added, aliases, pins, turned-off items, app and action shortcuts, search engines, the Do-Not-Summon List, usage history, and clipboard history aren’t affected.");
    /// [`RESTORE_ASK`] when the confirm step also says how many items of the clipboard history go (G2 2).
    pub const RESTORE_ASK_REMOVING: Text = Text::new("全部设置项将回到默认值，开机启动将开启。自添条目、别名、固定、停用清单、应用与动作的快捷键、搜索引擎、不呼出名单与使用历史不受影响。", "All settings will be restored to their defaults, and FinalTools will start with Windows. Items you added, aliases, pins, turned-off items, app and action shortcuts, search engines, the Do-Not-Summon List, and usage history aren’t affected.");
    pub const RESTORE_YES: Text = Text::new("恢复默认", "Restore Defaults");
    pub const CANCEL: Text = Text::new("取消", "Cancel");
    /// The confirm step's added line when the clipboard limits change and the count cannot be had now, a raise too
    /// (04's integration with PR 9, fix round 3 L3): the limits stay, the rest is changed.
    pub const LIMITS_UNKNOWN: Text = Text::new("现在无法得知会移除多少条剪贴板历史，所以剪贴板历史的最大条数、保留天数和图片总量上限将保持原样，其他设置照常更改。", "FinalTools can’t tell right now how many clipboard history items this would remove, so the maximum number of items, days to keep, and total image limit for the clipboard history won’t change. Other settings will change as usual.");
    /// The result's line for [`LIMITS_UNKNOWN`].
    pub const LIMITS_UNKNOWN_KEPT: Text = Text::new("无法得知会移除多少条剪贴板历史，剪贴板历史的最大条数、保留天数和图片总量上限保持原样。", "FinalTools can’t tell how many clipboard history items this would remove, so the maximum number of items, days to keep, and total image limit for the clipboard history weren’t changed.");
    /// The result's line when the clipboard limits were not applied after the files (declined on a recount, or the
    /// engine's step not done; its own reason comes first).
    pub const LIMITS_KEPT: Text = Text::new("剪贴板历史的最大条数、保留天数和图片总量上限保持原样。", "The maximum number of items, days to keep, and total image limit for the clipboard history weren’t changed.");
    pub const IMPORTED: Text = Text::new("已导入备份。", "Backup imported.");
    pub const RESTORED: Text = Text::new("已恢复默认设置。", "Default settings restored.");
    /// Shown when the files could not be written: nothing changed.
    pub const NOT_WRITTEN: Text = Text::new("未能写入设置文件，什么都没有改变。", "The settings files couldn’t be written. No changes were made.");
    pub const EXPORT_STARTUP_UNREAD: Text = Text::new("无法读取开机启动状态，未导出备份。", "FinalTools can’t tell whether it starts with Windows, so the backup wasn’t exported.");
    pub const EXPORT_TOO_LARGE: Text = Text::new("这份备份超过 4 MiB，导入时会被拒绝，未导出。", "This backup is larger than 4 MiB, so it couldn’t be imported later. It wasn’t exported.");
    pub const EXPORT_IN_DATA_FOLDER: Text = Text::new("不能把备份保存在数据文件夹里，请选择其他位置。", "You can’t save a backup in the data folder. Choose another location.");
    pub const EXPORT_PLACE_UNKNOWN: Text = Text::new("无法确认所选位置不在数据文件夹里，未导出备份；请选择其他位置。", "FinalTools couldn’t confirm that this location is outside the data folder, so the backup wasn’t exported. Choose another location.");
    pub const STALE: Text = Text::new("设置刚刚被其他方式更改，没有恢复默认设置；请再试一次。", "The settings were just changed elsewhere, so the defaults weren’t restored. Try again.");
    /// An import whose clipboard settings were accepted from outside after it read them (fix round 4, M1).
    pub const IMPORT_STALE: Text = Text::new("设置刚刚被其他方式更改，没有导入备份；请再试一次。", "The settings were just changed elsewhere, so the backup wasn’t imported. Try again.");
    pub const UNFINISHED: Text = Text::new("设置文件只替换了一部分，下次启动时会完成替换；在此之前不保存任何设置更改。", "Only some of the settings files were replaced. The rest will be replaced the next time FinalTools starts. Until then, changes to settings aren’t saved.");
    pub const PENDING: Text = Text::new("上次的导入或恢复默认设置还没有完成，下次启动时会完成；在此之前不能导入或恢复默认设置。", "The last import or restore isn’t finished yet. It will finish the next time FinalTools starts. Until then, you can’t import a backup or restore the defaults.");

    pub fn export_failed(why: &str) -> String {
        trf!("未能导出备份：{why}", "The backup couldn’t be exported: {why}")
    }

    /// Something of a journal's is in the data folder, by its file name.
    pub fn in_the_way(name: &str) -> String {
        trf!("数据文件夹里有 {name}，可能是没有完成的导入留下的；什么都没有改变。", "The data folder contains {name}, which may be left over from an unfinished import. No changes were made.")
    }

    /// `已导出备份：<file name>`
    pub fn exported(file_name: &str) -> String {
        trf!("已导出备份：{file_name}", "Backup exported: {file_name}")
    }

    /// The export's warning when what it would write breaks a rule; its default button is 取消.
    pub fn export_warning(e: &ImportError, oem: &OemNames) -> String {
        trf!("这份备份导入时会被拒绝：{}。仍要导出吗？", "This backup couldn’t be imported later: {}. Export it anyway?", reason(e, oem))
    }
    pub const EXPORT_ANYWAY: Text = Text::new("仍要导出", "Export Anyway");

    /// The refusal, ending in 什么都没有改变 (REQ-434).
    pub fn refused(e: &ImportError, oem: &OemNames) -> String {
        trf!("无法导入：{}。什么都没有改变。", "The backup couldn’t be imported: {}. No changes were made.", reason(e, oem))
    }

    /// The summon and history hotkeys of a backup or of the defaults exchange the two in effect: both stay.
    pub fn swapped(summon_new: &str, history_new: &str) -> String {
        trf!("呼出快捷键 {summon_new} 与剪贴板历史快捷键 {history_new} 正好与现在的互换，两者都没有更改，仍使用原来的快捷键。", "The launcher shortcut {summon_new} and the clipboard history shortcut {history_new} are your current two swapped. Neither was changed, and your current shortcuts still work.")
    }

    /// D11: a kept command hotkey equal to the restored summon or history hotkey, as the table holds it after the
    /// restore ([`super::taken_by_globals`]). It stays in the list, unregistered, and its row shows it unavailable;
    /// `target` is its command's name.
    pub fn restore_clash(hotkey: &str, target: &str, of_history: bool) -> String {
        let other = if of_history { Text::new("剪贴板历史快捷键", "the clipboard history shortcut") } else { Text::new("呼出快捷键", "the launcher shortcut") };
        trf!("「{}」的快捷键 {hotkey} 与恢复默认后的{other}相同，现在不可用；请在管理中心的「应用与动作」页更换。", "{hotkey}, the shortcut for “{}”, is the same as {other} after the restore, so it doesn’t work right now. Change it in Apps & Actions in the Management Center.", short(target))
    }

    /// J5b: the startup entry an import or a restore asked for was not applied, and nothing tries it again; the rest
    /// stands. `disabled`: the system switched the entry off.
    pub fn autostart_not_applied(on: bool, disabled: bool) -> String {
        if disabled {
            tr!("开机启动已被系统禁用，没有改为开启；其余设置已生效。请在任务管理器的「启动应用」中启用。", "Windows has turned off starting FinalTools at sign-in, so it wasn’t turned on. All other settings are in effect. To turn it on, go to Startup apps in Task Manager.").to_string()
        } else {
            trf!("开机启动没有改为{}；其余设置已生效。请在设置的「常规」页设置开机启动。", "“Start with Windows” couldn’t be turned {}. All other settings are in effect. You can change it in Settings › General.", if on { tr!("开启", "on") } else { tr!("关闭", "off") })
        }
    }

    /// J5c: an earlier import or restore is finished, and its startup entry may not have been applied; this time
    /// nothing was changed.
    pub fn earlier_startup(on: bool) -> String {
        trf!("上次导入备份或恢复默认设置时的开机启动（{}）可能没有应用，请在设置的「常规」页确认。这次没有进行任何更改，请再试一次。", "“Start with Windows” ({}) may not have been applied during the last import or restore. Check it in Settings › General. No changes were made this time. Try again.", if on { tr!("开启", "on") } else { tr!("关闭", "off") })
    }

    fn reason(e: &ImportError, oem: &OemNames) -> String {
        match e {
            ImportError::Unread(why) => trf!("文件读不出（{why}）", "the file couldn’t be read ({why})"),
            ImportError::TooLarge => tr!("文件太大，不是 FinalTools 的备份文件", "the file is too large to be a FinalTools backup").to_string(),
            ImportError::Unreadable => tr!("文件内容不完整或不是 JSON 文本", "the file is incomplete or isn’t JSON text").to_string(),
            ImportError::NotABackup => tr!("这不是 FinalTools 的备份文件", "this isn’t a FinalTools backup").to_string(),
            ImportError::Newer(v) => trf!("备份的格式版本（{v}）比本程序新", "the backup’s format version ({v}) is newer than this version of FinalTools supports"),
            ImportError::Invalid { item, why } => format!("{}{}", label(item), why_text(why, oem)),
        }
    }

    /// The item's name.
    pub fn label(item: &Item) -> String {
        match item {
            Item::Section(s) => match s {
                Section::Launcher => tr!("「输入窗」设置", "The “Launcher” settings section").to_string(),
                Section::Clipboard => tr!("「剪贴板历史」设置", "The “Clipboard History” settings section").to_string(),
                Section::Actions => tr!("「动作」设置", "The “Actions” settings section").to_string(),
                Section::Preferences => tr!("「个性化」设置", "The “Personalization” settings section").to_string(),
                Section::Autostart => tr!("「开机启动」", "“Start with Windows”").to_string(),
                Section::Commands => tr!("应用与动作的数据", "The data of apps and actions").to_string(),
            },
            Item::SummonHotkey => tr!("呼出快捷键", "The launcher shortcut").to_string(),
            Item::HistoryHotkey => tr!("剪贴板历史快捷键", "The clipboard history shortcut").to_string(),
            Item::PinnedLimit => tr!("固定区显示数量", "The number of pinned items shown").to_string(),
            Item::RecentsLimit => tr!("最近区显示数量", "The number of recent items shown").to_string(),
            Item::InputRetention => tr!("输入保留时间", "The time to keep typed text").to_string(),
            Item::Clipboard(c) => match c {
                clip::Setting::MaxItems => tr!("最大条数", "The maximum number of items"),
                clip::Setting::RetentionDays => tr!("保留天数", "The number of days to keep"),
                clip::Setting::TextLimit => tr!("单条文本上限", "The size limit for a single text item"),
                clip::Setting::ImageLimit => tr!("单张图片上限", "The size limit for a single image"),
                clip::Setting::ImageTotal => tr!("图片总量上限", "The total image limit"),
                clip::Setting::FileListLimit => tr!("文件列表项数上限", "The limit for items in a file list"),
            }
            .to_string(),
            Item::BringIn => tr!("带入时限", "The time limit for attaching copied content").to_string(),
            Item::Engine { index, name } if name.trim().is_empty() => trf!("第 {} 个搜索引擎", "Search engine {}", index + 1),
            Item::Engine { index, name } => trf!("第 {} 个搜索引擎「{}」", "Search engine {} (“{}”)", index + 1, short(name)),
            Item::CustomCommand => tr!("自定义终端命令", "The custom terminal command").to_string(),
            Item::Accent => tr!("主题色", "The accent color").to_string(),
            Item::Skin => tr!("外观主题", "The theme").to_string(),
            Item::CommandHotkeys => tr!("应用与动作的快捷键列表", "The list of app and action shortcuts").to_string(),
            Item::CommandHotkey { index } => trf!("第 {} 个应用与动作的快捷键", "App or action shortcut {}", index + 1),
            Item::CommandTarget { index } => trf!("第 {} 个应用与动作的快捷键的目标", "The target of app or action shortcut {}", index + 1),
            Item::NoSummon { index } => trf!("不呼出名单第 {} 项", "Item {} of the Do-Not-Summon List", index + 1),
            Item::DisabledEntry { index } => trf!("停用清单第 {} 项", "Item {} of the turned-off items", index + 1),
            Item::UserItem { index } => trf!("第 {} 个自添条目", "Added item {}", index + 1),
            Item::Alias { entry, position, alias } if alias.trim().is_empty() => trf!("第 {} 个有别名的条目的第 {} 个别名", "In entry {} of the aliases, alias {}", entry + 1, position + 1),
            Item::Alias { alias, .. } => trf!("别名「{}」", "The alias “{}”", short(alias)),
            Item::AliasEntry { entry } => trf!("第 {} 个有别名的条目", "Entry {} of the aliases", entry + 1),
            Item::Pinned { index } => trf!("固定区第 {} 项", "Pinned item {}", index + 1),
            Item::ActionDisabled { index } => trf!("「动作」设置里停用的第 {} 项", "Item {} of the turned-off actions", index + 1),
            Item::ShotLanguage => tr!("「搜索截图与录屏」的识别语言", "The recognition language of “Screenshot Search”").to_string(),
            Item::ShotFolders => tr!("「搜索截图与录屏」里另外搜索的文件夹", "The list of folders to search as well in “Screenshot Search”").to_string(),
            Item::ShotFolder { index } => trf!("「搜索截图与录屏」里另外搜索的第 {} 个文件夹", "Folder {} to search as well in “Screenshot Search”", index + 1),
            Item::Member(name) => trf!("文件里的「{}」", "“{}” in the file", short(name)),
        }
    }

    /// At most 20 characters of a name from the file, then `…`; line breaks and tabs shown as spaces.
    fn short(s: &str) -> String {
        let clean: String = s.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
        if clean.chars().count() > 20 {
            format!("{}…", clean.chars().take(20).collect::<String>())
        } else {
            clean
        }
    }

    fn why_text(why: &Why, oem: &OemNames) -> String {
        match why {
            Why::Missing => tr!("缺失", " is missing").to_string(),
            Why::Malformed => tr!("格式不对", " has the wrong format").to_string(),
            Why::OutOfRange => tr!("超出范围", " is out of range").to_string(),
            Why::Form(hk, e) => {
                let k = keyname::text(*hk, oem);
                match e {
                    FormError::NotAKey => trf!("（{k}）不能用作快捷键", " ({k}) can’t be used as a shortcut"),
                    FormError::ModifierAsMainKey => trf!("（{k}）只有修饰键", " ({k}) has only modifier keys"),
                    FormError::NoModifier => trf!("（{k}）需要配合 Ctrl、Alt、Shift 或 Win 使用", " ({k}) must be used with Ctrl, Alt, Shift, or Win"),
                    FormError::F12Alone => tr!("（F12）保留给调试器，不能单独使用", " (F12) is reserved for debuggers and can’t be used by itself").to_string(),
                }
            }
            Why::SameAs(hk, other) => trf!("（{}）与{}相同", " ({}) is the same as another shortcut: {}", keyname::text(*hk, oem), label(other)),
            Why::Engine(EngineError::EmptyName) => tr!("的名称为空", " has no name").to_string(),
            Why::Engine(EngineError::Template(t)) => match t {
                TemplateError::Scheme => tr!("的地址不是以 http:// 或 https:// 开头", " has an address that doesn’t start with http:// or https://").to_string(),
                TemplateError::NoPlaceholder => tr!("的地址模板不含 {q}", " has an address template without {q}").to_string(),
                TemplateError::ManyPlaceholders => tr!("的地址模板含有多个 {q}", " has an address template with more than one {q}").to_string(),
                TemplateError::PlaceholderInAuthority => tr!("的地址模板把 {q} 放在了网址的主机部分", " has an address template with {q} in the host part").to_string(),
            },
            Why::Command(c) => match c {
                CommandError::LineBreak => tr!("含有换行", " contains a line break").to_string(),
                CommandError::Empty => tr!("没有程序", " has no program").to_string(),
                CommandError::NoPlaceholder => tr!("不含 {path}", " doesn’t contain {path}").to_string(),
                CommandError::PlaceholderInProgram => tr!("把 {path} 放在了程序名里", " has {path} in the program name").to_string(),
                CommandError::PathGivenToShell { .. } => tr!("会把 {path} 交给命令解释器当作命令执行", " would pass {path} to a command interpreter, which would run it as a command").to_string(),
            },
            Why::Blank => tr!("为空", " is empty").to_string(),
            Why::Duplicate => tr!("重复", " is a duplicate").to_string(),
            Why::ContentAction => tr!("是内容动作，不能这样使用", " is a content action and can’t be used this way").to_string(),
            Why::TooMany(most) => trf!("超过 {most} 个", " has more than {most} entries"),
            Why::Settings => tr!("是「设置」，「设置」不能停用", " is “Settings”, which can’t be turned off").to_string(),
            Why::ActionAlias => tr!("是动作，只有条目可以有别名", " is an action; only items can have aliases").to_string(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ft_common::lang::{with, Lang};
    use crate::prefs::{CommandHotkey, CommandHotkeys, CommandTarget, ThemeMode};
    use ft_launcher_core::user::{History, QueryUse};

    const CTRL_ALT_K: Hotkey = Hotkey { ctrl: true, alt: true, shift: false, win: false, virtual_key: 0x4B };
    const CTRL_ALT_X: Hotkey = Hotkey { ctrl: true, alt: true, shift: false, win: false, virtual_key: 0x58 };
    const BARE_K: Hotkey = Hotkey { ctrl: false, alt: false, shift: false, win: false, virtual_key: 0x4B };

    fn command(hotkey: Hotkey, target: &str) -> CommandHotkey {
        CommandHotkey { hotkey, target: CommandTarget::new(EntryKey::new(target)).unwrap() }
    }

    fn sample() -> Backup {
        let mut prefs = crate::prefs::tests::every_field_changed();
        prefs.command_hotkeys = CommandHotkeys::new(vec![command(CTRL_ALT_X, "item|c:\\tools\\a.exe")]).unwrap();
        let item = UserItem { path: "C:\\Tools\\A.exe".to_string(), is_dir: false };
        let key = EntryKey::for_user_item(&item.path);
        Backup {
            launcher: Settings { hotkey: CTRL_ALT_K, pinned_limit: 7, ..Settings::default() },
            clipboard: ClipSettings { max_items: 30, ..ClipSettings::default() },
            actions: ActionSettings::default(),
            prefs,
            autostart: true,
            commands: CommandData {
                user_items: vec![item],
                aliases: BTreeMap::from([(key.clone(), vec!["zb".to_string()])]),
                pinned: vec![key, EntryKey::new("action|lock")],
            },
        }
    }

    fn live_user() -> UserData {
        let mut u = UserData::default();
        u.add_user_item("C:\\Old\\B.exe", false);
        let b = EntryKey::for_user_item("C:\\Old\\B.exe");
        u.record_open(Some("b"), &b);
        u.record_open(Some("b"), &b);
        u.set_aliases(&b, vec!["bb".to_string()]);
        u.pin(&b);
        u
    }

    fn refusal(text: &str) -> ImportError {
        let error = decode(text.as_bytes()).expect_err(text);
        assert_eq!(decode_with_screenshot(text.as_bytes()).expect_err(text), error);
        error
    }

    /// The text of `sample()` with one change made to its JSON.
    fn edited(f: impl FnOnce(&mut serde_json::Value)) -> String {
        let mut doc: serde_json::Value = serde_json::from_str(&encode(&sample())).unwrap();
        f(&mut doc);
        doc.to_string()
    }

    #[test]
    fn export_imports_back_equal() {
        let b = sample();
        assert_eq!(decode(encode(&b).as_bytes()), Ok(b));
        let defaults = Backup {
            launcher: Settings::default(),
            clipboard: ClipSettings::default(),
            actions: ActionSettings::default(),
            prefs: Prefs::default(),
            autostart: false,
            commands: CommandData::default(),
        };
        assert_eq!(decode(encode(&defaults).as_bytes()), Ok(defaults));
    }

    #[test]
    fn only_the_top_level_screenshot_is_returned_as_compact_json() {
        let nested = edited(|d| d["unknown"] = serde_json::json!({"screenshot": true}));
        assert_eq!(decode_with_screenshot(nested.as_bytes()), Ok((sample(), None)));
        for section in ["null", r#"{"keys":[true,null,"截图"]}"#] {
            let text = export_with_screenshot(&sample(), section).unwrap();
            assert_eq!(decode_with_screenshot(text.as_bytes()), Ok((sample(), Some(section.to_string()))));
            assert_eq!(decode(text.as_bytes()), Ok(sample()));
        }
    }

    /// K-468: 预览文件 is in the backup and comes back from it, 恢复默认 switches it on, and a file from before it has it on. 信息
    /// beside it (14's REQ-1447) is remembered the same way and is folded by default.
    #[test]
    fn the_preview_of_files_is_restored_and_reset() {
        let mut b = sample();
        b.launcher.preview_files = false;
        b.launcher.preview_info = true;
        let text = encode(&b);
        let back = decode(text.as_bytes()).unwrap().launcher;
        assert!(!back.preview_files && back.preview_info);
        let reset = restore_defaults(&b.actions, &b.prefs, b.launcher.hotkey, b.clipboard.hotkey);
        assert!(reset.launcher.preview_files && !reset.launcher.preview_info);
        let mut doc: serde_json::Value = serde_json::from_str(&text).unwrap();
        fn drop_it(v: &mut serde_json::Value) -> usize {
            let serde_json::Value::Object(m) = v else { return 0 };
            usize::from(m.remove("preview_files").is_some()) + usize::from(m.remove("preview_info").is_some()) + m.values_mut().map(drop_it).sum::<usize>()
        }
        assert_eq!(drop_it(&mut doc), 2);
        let before = decode(doc.to_string().as_bytes()).unwrap().launcher;
        assert!(before.preview_files && !before.preview_info);
    }

    /// A property test over many generated values: whatever passes the export's check imports back equal.
    #[test]
    fn every_export_that_passes_its_check_imports() {
        let mut seed: u64 = 0x2545_F491_4F6C_DD1D;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        let mut imported = 0;
        for _ in 0..400 {
            let mut b = sample();
            let r = next();
            b.launcher.pinned_limit = (r % 60) as u16;
            b.launcher.hotkey.virtual_key = 0x41 + (r >> 8) as u16 % 26;
            b.launcher.hotkey.ctrl = r & (1 << 20) != 0;
            b.clipboard.max_items = (r >> 24) as u32 % 12_000;
            b.autostart = r & (1 << 40) != 0;
            b.prefs.theme = [ThemeMode::System, ThemeMode::Light, ThemeMode::Dark][(r >> 41) as usize % 3];
            let n = (r >> 44) as usize % 4;
            b.commands.user_items = (0..n).map(|i| UserItem { path: format!("C:\\x\\{}.exe", (r >> (i * 3)) % 5), is_dir: i % 2 == 0 }).collect();
            let text = encode(&b);
            // What export writes, import reads back as a value the store would save.
            match (check(&b), decode(text.as_bytes())) {
                (Ok(()), Ok(back)) => {
                    assert_eq!(back, b);
                    imported += 1;
                }
                (Ok(()), Err(e)) => panic!("passed its check but refused: {e:?}"),
                (Err(warned), Err(refused)) => assert_eq!(warned, refused, "export warns of exactly what import refuses"),
                (Err(warned), Ok(_)) => panic!("warned of {warned:?} but imported"),
            }
        }
        assert!(imported > 50, "{imported}");
    }

    #[test]
    fn no_clipboard_history_usage_history_or_position() {
        let mut live = live_user();
        live.remembered_position = Some(ft_launcher_core::placement::PointPx { x: 11, y: 12 });
        live.history.by_query.entry("secret-示例".to_string()).or_default().insert(EntryKey::new("item|q"), QueryUse { count: 3, last: 9 });
        let b = Backup { commands: CommandData::of(&live), ..sample() };
        let text = encode(&b);
        for absent in ["secret-示例", "\"recents\"", "\"history\"", "remembered_position", "by_query", "totals"] {
            assert!(!text.contains(absent), "{absent} in the backup");
        }
        let top: serde_json::Value = serde_json::from_str(&text).unwrap();
        let keys: Vec<&str> = top.as_object().unwrap().keys().map(String::as_str).collect();
        let mut want = vec!["format", "v"];
        want.extend(Section::ALL.map(Section::key));
        assert_eq!(keys.len(), want.len());
        for k in want {
            assert!(keys.contains(&k), "{k}");
        }
    }

    #[test]
    fn import_replaces_command_data_and_keeps_history() {
        let live = live_user();
        let b = sample();
        let after = b.commands.apply_to(&live);
        assert_eq!(after.user_items, b.commands.user_items);
        assert_eq!(after.aliases, b.commands.aliases);
        assert_eq!(after.pinned, b.commands.pinned);
        // D3: the dropped item's usage history and recents stay.
        assert_eq!(after.history, live.history);
        assert_eq!(after.recents, live.recents);
        assert_ne!(after.history, History::default());
    }

    #[test]
    fn the_file_and_its_version() {
        assert_eq!(refusal(""), ImportError::Unreadable);
        let whole = encode(&sample());
        let half = &whole.as_bytes()[..whole.len() / 2];
        assert_eq!(decode(half), Err(ImportError::Unreadable), "K-427: a file cut short");
        assert_eq!(decode(&[0xFF, 0xFE, 0x00]), Err(ImportError::Unreadable));
        assert_eq!(refusal("[]"), ImportError::NotABackup);
        assert_eq!(refusal(r#"{"v":1}"#), ImportError::NotABackup);
        assert_eq!(refusal(r#"{"format":"something-else","v":1}"#), ImportError::NotABackup);
        assert_eq!(refusal(&edited(|d| d["v"] = 2.into())), ImportError::Newer(2));
        assert_eq!(refusal(&edited(|d| d["v"] = 0.into())), ImportError::NotABackup);
        assert_eq!(refusal(&edited(|d| d["v"] = "1".into())), ImportError::NotABackup);
        assert_eq!(refusal(&edited(|d| d["clipboard"]["v"] = 3.into())), ImportError::Newer(3), "a newer group");
        let big = vec![b' '; SIZE_CAP as usize + 1];
        assert_eq!(decode(&big), Err(ImportError::TooLarge));
    }

    #[test]
    fn each_section_is_required_and_an_object() {
        for s in Section::ALL {
            let e = refusal(&edited(|d| {
                d.as_object_mut().unwrap().remove(s.key());
            }));
            assert_eq!(e, invalid(Item::Section(s), Why::Missing), "{s:?}");
        }
        for s in [Section::Launcher, Section::Clipboard, Section::Actions, Section::Preferences] {
            let arr = refusal(&edited(|d| d[s.key()]["data"] = serde_json::json!([false, "dark"])));
            assert_eq!(arr, invalid(Item::Section(s), Why::Malformed), "{s:?} data as an array");
            let whole = refusal(&edited(|d| d[s.key()] = serde_json::json!([1, {}])));
            assert_eq!(whole, invalid(Item::Section(s), Why::Malformed), "{s:?} as an array");
        }
        assert_eq!(refusal(&edited(|d| d["autostart"] = "yes".into())), invalid(Item::Section(Section::Autostart), Why::Malformed));
        assert_eq!(refusal(&edited(|d| d["commands"]["user_items"] = serde_json::json!([["C:\\a", false]]))), invalid(Item::Section(Section::Commands), Why::Malformed));
        assert_eq!(refusal(&edited(|d| d["commands"]["aliases"] = serde_json::json!([]))), invalid(Item::Section(Section::Commands), Why::Malformed));
    }

    /// Import is as strict as the settings window: each rule's refusal names its item (REQ-434).
    #[test]
    fn each_rule_names_its_item() {
        let cases: Vec<(&str, String, ImportError)> = vec![
            ("pinned limit 51", edited(|d| d["launcher"]["data"]["pinned_limit"] = 51.into()), invalid(Item::PinnedLimit, Why::OutOfRange)),
            ("retention 120", edited(|d| d["launcher"]["data"]["input_retention"] = serde_json::json!({"After": {"seconds": 120}})), invalid(Item::InputRetention, Why::OutOfRange)),
            ("max items 0", edited(|d| d["clipboard"]["data"]["max_items"] = 0.into()), invalid(Item::Clipboard(clip::Setting::MaxItems), Why::OutOfRange)),
            ("bring-in 7", edited(|d| d["actions"]["data"]["bring_in_seconds"] = 7.into()), invalid(Item::BringIn, Why::OutOfRange)),
            (
                "K-427: an engine without {q}",
                edited(|d| d["actions"]["data"]["engines"][1]["template"] = "https://example.com/".into()),
                invalid(Item::Engine { index: 1, name: ActionSettings::default().engines[1].name().to_string() }, Why::Engine(EngineError::Template(TemplateError::NoPlaceholder))),
            ),
            (
                "a refused custom command while chosen",
                edited(|d| {
                    d["actions"]["data"]["terminal"] = "custom".into();
                    d["actions"]["data"]["custom_command"] = "cmd /k cd {path}".into();
                }),
                invalid(Item::CustomCommand, Why::Command(CommandError::PathGivenToShell { preset: Terminal::CommandPrompt })),
            ),
            ("a recognition language that is none", edited(|d| d["launcher"]["data"]["shots"]["language"] = "中文".into()), invalid(Item::ShotLanguage, Why::Malformed)),
            ("a searched folder that is no full path", edited(|d| d["launcher"]["data"]["shots"]["added"] = serde_json::json!([r"C:\a", "a"])), invalid(Item::ShotFolder { index: 1 }, Why::Malformed)),
            (
                "too many searched folders",
                edited(|d| d["launcher"]["data"]["shots"]["added"] = serde_json::json!(vec![r"C:\a"; groups::SHOT_FOLDERS + 1])),
                invalid(Item::ShotFolders, Why::TooMany(groups::SHOT_FOLDERS)),
            ),
            ("an accent", edited(|d| d["preferences"]["data"]["accent"] = serde_json::json!({"preset": "mauve"})), invalid(Item::Accent, Why::Malformed)),
            ("a theme that is no folder name", edited(|d| d["preferences"]["data"]["skin"] = serde_json::json!({"installed": "../x"})), invalid(Item::Skin, Why::Malformed)),
            ("our own exe", edited(|d| d["preferences"]["data"]["no_summon"] = serde_json::json!(["finaltools.exe"])), invalid(Item::NoSummon { index: 0 }, Why::Malformed)),
            ("a bad-form summon hotkey", edited(|d| d["launcher"]["data"]["hotkey"] = serde_json::to_value(BARE_K).unwrap()), invalid(Item::SummonHotkey, Why::Form(BARE_K, FormError::NoModifier))),
            (
                "F12 alone as the history hotkey",
                edited(|d| d["clipboard"]["data"]["hotkey"] = serde_json::json!({"ctrl": false, "alt": false, "shift": false, "win": false, "virtual_key": 0x7B})),
                invalid(Item::HistoryHotkey, Why::Form(Hotkey { ctrl: false, alt: false, shift: false, win: false, virtual_key: 0x7B }, FormError::F12Alone)),
            ),
            ("history equal to summon", edited(|d| d["clipboard"]["data"]["hotkey"] = serde_json::to_value(CTRL_ALT_K).unwrap()), invalid(Item::HistoryHotkey, Why::SameAs(CTRL_ALT_K, Box::new(Item::SummonHotkey)))),
            (
                "a command hotkey equal to summon",
                edited(|d| d["preferences"]["data"]["command_hotkeys"][0]["hotkey"] = serde_json::to_value(CTRL_ALT_K).unwrap()),
                invalid(Item::CommandHotkey { index: 0 }, Why::SameAs(CTRL_ALT_K, Box::new(Item::SummonHotkey))),
            ),
            (
                "a bad-form command hotkey",
                edited(|d| d["preferences"]["data"]["command_hotkeys"][0]["hotkey"] = serde_json::to_value(BARE_K).unwrap()),
                invalid(Item::CommandHotkey { index: 0 }, Why::Form(BARE_K, FormError::NoModifier)),
            ),
            (
                "a content action as a target",
                edited(|d| d["preferences"]["data"]["command_hotkeys"][0]["target"] = "action|web-search".into()),
                invalid(Item::CommandTarget { index: 0 }, Why::ContentAction),
            ),
            ("a blank user item", edited(|d| d["commands"]["user_items"][0]["path"] = "  ".into()), invalid(Item::UserItem { index: 0 }, Why::Blank)),
            (
                "the same path twice",
                edited(|d| d["commands"]["user_items"] = serde_json::json!([{"path": "C:\\A.exe", "is_dir": false}, {"path": "c:\\a.EXE", "is_dir": false}])),
                invalid(Item::UserItem { index: 1 }, Why::Duplicate),
            ),
            (
                "two aliases equal after folding",
                edited(|d| d["commands"]["aliases"] = serde_json::json!({"item|x": ["ZB", " ｚｂ "]})),
                invalid(Item::Alias { entry: 0, position: 1, alias: "ｚｂ".to_string() }, Why::Duplicate),
            ),
            ("a blank alias", edited(|d| d["commands"]["aliases"] = serde_json::json!({"item|x": ["  "]})), invalid(Item::Alias { entry: 0, position: 0, alias: String::new() }, Why::Blank)),
            ("pinned twice", edited(|d| d["commands"]["pinned"] = serde_json::json!(["action|lock", "action|lock"])), invalid(Item::Pinned { index: 1 }, Why::Duplicate)),
            ("a pinned content action", edited(|d| d["commands"]["pinned"] = serde_json::json!(["action|web-search"])), invalid(Item::Pinned { index: 0 }, Why::ContentAction)),
        ];
        for (what, text, want) in cases {
            assert_eq!(decode(text.as_bytes()), Err(want), "{what}");
        }
        // The same alias on two entries is allowed (REQ-427).
        let shared = edited(|d| d["commands"]["aliases"] = serde_json::json!({"item|x": ["zb"], "item|y": ["ZB"]}));
        assert!(decode(shared.as_bytes()).is_ok());
        // A user item missing on this machine is imported (REQ-434, 01's REQ-32): nothing checks the disk.
        let missing = edited(|d| d["commands"]["user_items"][0]["path"] = "Z:\\nowhere\\gone.exe".into());
        assert!(decode(missing.as_bytes()).is_ok());
    }

    #[test]
    fn export_warns_of_a_bad_form_hotkey() {
        let mut b = sample();
        b.launcher.hotkey = BARE_K;
        let e = check(&b).unwrap_err();
        assert_eq!(e, invalid(Item::SummonHotkey, Why::Form(BARE_K, FormError::NoModifier)));
        assert_eq!(text::export_warning(&e, &OemNames::NONE), "这份备份导入时会被拒绝：呼出快捷键（K）需要配合 Ctrl、Alt、Shift 或 Win 使用。仍要导出吗？");
        assert_eq!(decode(encode(&b).as_bytes()), Err(e));
    }

    #[test]
    fn refusal_texts() {
        let oem = OemNames::NONE;
        let engine = invalid(Item::Engine { index: 1, name: "Bing".to_string() }, Why::Engine(EngineError::Template(TemplateError::NoPlaceholder)));
        assert_eq!(text::refused(&engine, &oem), "无法导入：第 2 个搜索引擎「Bing」的地址模板不含 {q}。什么都没有改变。");
        assert_eq!(text::refused(&ImportError::Unreadable, &oem), "无法导入：文件内容不完整或不是 JSON 文本。什么都没有改变。");
        assert_eq!(text::refused(&ImportError::NotABackup, &oem), "无法导入：这不是 FinalTools 的备份文件。什么都没有改变。");
        assert_eq!(text::refused(&ImportError::Newer(2), &oem), "无法导入：备份的格式版本（2）比本程序新。什么都没有改变。");
        let same = invalid(Item::CommandHotkey { index: 0 }, Why::SameAs(CTRL_ALT_K, Box::new(Item::SummonHotkey)));
        assert_eq!(text::refused(&same, &oem), "无法导入：第 1 个应用与动作的快捷键（Ctrl+Alt+K）与呼出快捷键相同。什么都没有改变。");
        let long = invalid(Item::Alias { entry: 0, position: 0, alias: "一二三四五六七八九十一二三四五六七八九十多".to_string() }, Why::Duplicate);
        assert_eq!(text::refused(&long, &oem), "无法导入：别名「一二三四五六七八九十一二三四五六七八九十…」重复。什么都没有改变。");
        let english = |e: &ImportError| ft_common::lang::with(ft_common::lang::Lang::En, || text::refused(e, &oem));
        assert_eq!(english(&ImportError::Newer(2)), "The backup couldn’t be imported: the backup’s format version (2) is newer than this version of FinalTools supports. No changes were made.");
        assert_eq!(english(&same), "The backup couldn’t be imported: App or action shortcut 1 (Ctrl+Alt+K) is the same as another shortcut: The launcher shortcut. No changes were made.");
        let blank = invalid(Item::NoSummon { index: 1 }, Why::Blank);
        assert_eq!(english(&blank), "The backup couldn’t be imported: Item 2 of the Do-Not-Summon List is empty. No changes were made.");
        let launcher = |why| english(&invalid(Item::Section(Section::Launcher), why));
        assert_eq!(launcher(Why::Missing), "The backup couldn’t be imported: The “Launcher” settings section is missing. No changes were made.");
        assert_eq!(launcher(Why::Malformed), "The backup couldn’t be imported: The “Launcher” settings section has the wrong format. No changes were made.");
        for t in [text::IMPORT_ASK.s(), text::RESTORE_ASK.s(), &text::refused(&engine, &oem)] {
            assert!(!t.contains(['\n', '\r', '\t']), "{t}");
        }
    }

    #[test]
    fn restore_defaults_keeps_what_d11_keeps() {
        let mut actions = ActionSettings::default();
        actions.engines.truncate(1);
        actions.disabled.insert(ft_actions_core::registry::Builtin::Named(ft_actions_core::registry::Named::ShutDown));
        actions.bring_in = ft_actions_core::settings::BringIn::Off;
        let prefs = crate::prefs::tests::every_field_changed();
        let summon = Hotkey { ctrl: true, alt: true, shift: true, win: false, virtual_key: 0x7F };
        let history = Hotkey { virtual_key: 0x80, ..summon };
        let r = restore_defaults(&actions, &prefs, summon, history);
        assert_eq!(r.launcher, Settings { hotkey: summon, ..Settings::default() });
        assert_eq!(r.clipboard, ClipSettings { hotkey: history, ..ClipSettings::default() });
        assert_eq!(r.actions.engines, actions.engines, "engines kept");
        assert_eq!(r.actions.disabled, actions.disabled, "switched-off actions kept");
        assert_eq!(r.actions.bring_in, ActionSettings::default().bring_in);
        assert_eq!(r.prefs.no_summon, prefs.no_summon);
        assert_eq!(r.prefs.command_hotkeys, prefs.command_hotkeys);
        assert_eq!(r.prefs.disabled_entries, prefs.disabled_entries);
        let d = Prefs::default();
        assert_eq!((r.prefs.tray, r.prefs.theme, r.prefs.accent, r.prefs.fullscreen_dnd, r.prefs.verbose_log), (d.tray, d.theme, d.accent, d.fullscreen_dnd, d.verbose_log));
        assert!(r.autostart, "on by default (REQ-410)");
        // Every restored group is a value its file may hold.
        for v in [Value::Launcher(r.launcher.clone()), Value::Clipboard(r.clipboard), Value::Actions(r.actions.clone()), Value::Preferences(r.prefs.clone())] {
            assert_eq!(groups::decode(v.group(), &v.encode()), Ok(v));
        }
    }

    /// K-469 and K-1520: the settings of the screenshot search are in a backup and come back from it, and a restore puts them
    /// back to how they are at first. Nothing else of the screenshots is in the file.
    #[test]
    fn the_shot_search_is_backed_up_and_restored() {
        use ft_launcher_core::settings::{ReadPictures, ShotSearch};
        let shots = ShotSearch { on: false, read: ReadPictures::On, language: Some("zh-Hant-TW".into()), added: vec![r"D:\素材".into()] };
        let b = Backup { launcher: Settings { shots: shots.clone(), ..sample().launcher }, ..sample() };
        let text = encode(&b);
        assert_eq!(decode(text.as_bytes()).unwrap().launcher.shots, shots);
        let doc: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(doc["launcher"]["data"]["shots"], serde_json::json!({ "on": false, "read": "on", "language": "zh-Hant-TW", "added": [r"D:\素材"] }));

        let r = restore_defaults(&b.actions, &b.prefs, CTRL_ALT_K, CTRL_ALT_X);
        assert_eq!(r.launcher.shots, ShotSearch { on: true, read: ReadPictures::Unasked, language: None, added: vec![] });
        // A backup from before there were these settings replaces them too (REQ-434).
        let old = edited(|d| drop(d["launcher"]["data"].as_object_mut().unwrap().remove("shots")));
        assert_eq!(decode(old.as_bytes()).unwrap().launcher.shots, ShotSearch::default());
    }

    #[test]
    fn the_d11_clash_seam() {
        let mut prefs = Prefs::default();
        let summon = Hotkey::DEFAULT;
        let history = ClipSettings::HOTKEY;
        prefs.command_hotkeys = CommandHotkeys::new(vec![command(CTRL_ALT_X, "action|lock"), command(summon, "action|sleep"), command(history, "item|a"), command(CTRL_ALT_K, "item|b")]).unwrap();
        let r = restore_defaults(&ActionSettings::default(), &prefs, summon, history);
        // PR 8's check, over what the restore keeps: the clashing command hotkeys stay in the list.
        let found = crate::bindings::clashes(&r.prefs.command_hotkeys, r.launcher.hotkey, r.clipboard.hotkey);
        let at: Vec<(usize, crate::table::Slot)> = found.iter().map(|c| (c.index, c.with)).collect();
        assert_eq!(at, vec![(1, crate::table::Slot::Summon), (2, crate::table::Slot::History)]);
        assert_eq!(r.prefs.command_hotkeys.iter().count(), 4, "none is dropped");
        assert_eq!(
            text::restore_clash("Alt+Space", "睡眠", false),
            "「睡眠」的快捷键 Alt+Space 与恢复默认后的呼出快捷键相同，现在不可用；请在管理中心的「应用与动作」页更换。"
        );
        assert_eq!(
            text::restore_clash("Alt+V", "a", true),
            "「a」的快捷键 Alt+V 与恢复默认后的剪贴板历史快捷键相同，现在不可用；请在管理中心的「应用与动作」页更换。"
        );
    }

    /// The system as these tests see it: one holder per combination, a row of ours by its id or another program
    /// (`None`). RegisterHotKey fails for a combination anyone holds; UnregisterHotKey for an id it does not know.
    #[derive(Default)]
    struct System {
        held: Vec<(Option<crate::table::HotkeyId>, Hotkey)>,
    }

    impl System {
        fn holder(&self, hk: Hotkey) -> Option<Option<crate::table::HotkeyId>> {
            self.held.iter().find(|(_, h)| *h == hk).map(|(id, _)| *id)
        }
    }

    impl crate::table::Registrar for System {
        fn register(&mut self, id: crate::table::HotkeyId, hk: Hotkey) -> Result<(), crate::table::RegisterError> {
            if self.holder(hk).is_some() {
                return Err(crate::table::RegisterError { code: 1409 });
            }
            self.held.push((Some(id), hk));
            Ok(())
        }

        fn unregister(&mut self, id: crate::table::HotkeyId) -> Result<(), crate::table::RegisterError> {
            let before = self.held.len();
            self.held.retain(|(i, _)| *i != Some(id));
            if self.held.len() == before {
                return Err(crate::table::RegisterError { code: 1419 });
            }
            Ok(())
        }
    }

    /// Review 13: a restore applies the summon, then the history, then the command list, as the app's drain does. The
    /// restored summon and history take their values from the command rows that held them; those rows stay in the
    /// list, unavailable, and the system holds each value for its fixed slot. A restart reads the files the restore
    /// wrote into a new table in the start's order and comes to the same table. The notice is read from the table.
    #[test]
    fn the_restored_globals_take_their_values_from_the_command_rows() {
        use crate::table::{HotkeyTable, Slot, Status, Why};
        let (summon, history) = (Hotkey::DEFAULT, ClipSettings::HOTKEY);
        let (own_summon, own_history) = (Hotkey { virtual_key: 0x59, ..CTRL_ALT_K }, Hotkey { virtual_key: 0x5A, ..CTRL_ALT_K });
        let prefs = Prefs { command_hotkeys: CommandHotkeys::new(vec![command(CTRL_ALT_X, "action|lock"), command(summon, "action|sleep"), command(history, "item|a")]).unwrap(), ..Prefs::default() };
        // Before: the person's own summon and history, every command row held.
        let mut sys = System::default();
        let mut table = HotkeyTable::start(own_summon, own_history, &mut sys);
        table.adopt_commands(&prefs.command_hotkeys, &mut sys);
        assert!(table.commands().iter().all(|c| matches!(c.row.status, Status::Registered(_))), "{:?}", table.commands());
        assert_eq!(sys.held.len(), 5);
        let r = restore_defaults(&ActionSettings::default(), &prefs, summon, history);
        assert_eq!(hotkey_order(own_summon, own_history, r.launcher.hotkey, r.clipboard.hotkey), HotkeyOrder::SummonFirst);
        let _ = table.adopt(Slot::Summon, r.launcher.hotkey, &mut sys);
        let _ = table.adopt(Slot::History, r.clipboard.hotkey, &mut sys);
        table.adopt_commands(&r.prefs.command_hotkeys, &mut sys);
        let check = |table: &HotkeyTable, sys: &System, when: &str| {
            let status: Vec<Status> = table.commands().iter().map(|c| c.row.status).collect();
            assert!(matches!(status[0], Status::Registered(_)), "{when}: {status:?}");
            assert_eq!(status[1], Status::Unavailable(Why::SameAs(Slot::Summon)), "{when}");
            assert_eq!(status[2], Status::Unavailable(Why::SameAs(Slot::History)), "{when}");
            assert_eq!(table.command_list(), r.prefs.command_hotkeys, "{when}: every command hotkey kept, in order");
            for (slot, hk) in [(Slot::Summon, summon), (Slot::History, history)] {
                let Status::Registered(id) = table.row(slot).status else { panic!("{when}: {slot:?} {:?}", table.row(slot)) };
                assert_eq!(table.row(slot).stored, hk, "{when}");
                assert_eq!(sys.holder(hk), Some(Some(id)), "{when}: the system holds {slot:?}'s value for it");
            }
            assert_eq!(sys.held.len(), 3, "{when}: the summon, the history and the one free command row, nothing else");
            assert_eq!(taken_by_globals(table), vec![(1, false), (2, true)], "{when}");
        };
        check(&table, &sys, "after the restore");
        let mut sys = System::default();
        let mut table = HotkeyTable::start(r.launcher.hotkey, r.clipboard.hotkey, &mut sys);
        table.adopt_commands(&r.prefs.command_hotkeys, &mut sys);
        check(&table, &sys, "after a restart");
    }

    /// Review 13: a pair the restore exchanges keeps the values in effect (`HotkeyOrder::Swapped`), so no command
    /// row equal to a wanted value is taken and the notice, read from the table, names none.
    #[test]
    fn a_swapped_pair_takes_no_command_row() {
        use crate::table::{HotkeyTable, Slot, Status};
        let (summon, history) = (Hotkey::DEFAULT, ClipSettings::HOTKEY);
        let prefs = Prefs { command_hotkeys: CommandHotkeys::new(vec![command(CTRL_ALT_X, "action|lock")]).unwrap(), ..Prefs::default() };
        let mut sys = System::default();
        // In effect: the summon at the history's default and the other way round.
        let mut table = HotkeyTable::start(history, summon, &mut sys);
        table.adopt_commands(&prefs.command_hotkeys, &mut sys);
        assert_eq!(hotkey_order(history, summon, summon, history), HotkeyOrder::Swapped);
        // The values in effect stay: adopting them again changes nothing.
        let _ = table.adopt(Slot::Summon, history, &mut sys);
        let _ = table.adopt(Slot::History, summon, &mut sys);
        assert!(matches!(table.commands()[0].row.status, Status::Registered(_)));
        assert_eq!(taken_by_globals(&table), Vec::new());
    }

    /// Review 13: a default another program held at start is unavailable; a restore to the same value is `Same` and
    /// registers nothing, so the app tries the unavailable rows again after the replacement (`retry_unavailable`).
    /// Once the other program has let it go, that retry holds it.
    #[test]
    fn an_unchanged_unavailable_default_is_held_by_the_retry() {
        use crate::table::{Adopted, HotkeyTable, Slot, Status, Why};
        let mut sys = System::default();
        sys.held.push((None, Hotkey::DEFAULT));
        let mut table = HotkeyTable::start(Hotkey::DEFAULT, ClipSettings::HOTKEY, &mut sys);
        assert_eq!(table.row(Slot::Summon).status, Status::Unavailable(Why::Taken));
        sys.held.retain(|(id, _)| id.is_some());
        assert_eq!(table.adopt(Slot::Summon, Hotkey::DEFAULT, &mut sys), Adopted::Same, "the same value: nothing registered");
        assert_eq!(table.row(Slot::Summon).status, Status::Unavailable(Why::Taken));
        let Some(Status::Registered(id)) = table.retry(Slot::Summon, &mut sys) else { panic!("{:?}", table.row(Slot::Summon)) };
        assert_eq!(sys.holder(Hotkey::DEFAULT), Some(Some(id)));
    }

    #[test]
    fn the_order_of_the_two_hotkeys() {
        let (a, b, c) = (CTRL_ALT_K, CTRL_ALT_X, Hotkey { virtual_key: 0x59, ..CTRL_ALT_K });
        assert_eq!(hotkey_order(a, b, a, b), HotkeyOrder::SummonFirst, "unchanged");
        assert_eq!(hotkey_order(a, b, c, b), HotkeyOrder::SummonFirst);
        assert_eq!(hotkey_order(a, b, b, c), HotkeyOrder::HistoryFirst, "the summon takes the history's");
        assert_eq!(hotkey_order(a, b, c, a), HotkeyOrder::SummonFirst, "the history takes the summon's: summon first frees it");
        assert_eq!(hotkey_order(a, b, b, a), HotkeyOrder::Swapped);
        assert_eq!(text::swapped("Ctrl+Alt+X", "Ctrl+Alt+K"), "呼出快捷键 Ctrl+Alt+X 与剪贴板历史快捷键 Ctrl+Alt+K 正好与现在的互换，两者都没有更改，仍使用原来的快捷键。");
    }

    #[test]
    fn inner_white_space_makes_another_alias() {
        let b = edited(|d| d["commands"]["aliases"] = serde_json::json!({"item|x": ["foo bar", "foobar"]}));
        assert!(decode(b.as_bytes()).is_ok(), "01's rule: inner white space is kept");
    }

    /// Finding 8: a member repeated in one object is refused by its name, wherever it is, before anything reads the
    /// text; so an invalid value cannot hide behind a valid one, nor a newer version behind `v` 1.
    #[test]
    fn a_repeated_member_is_refused() {
        let good = encode(&sample());
        let doubled = good.replacen("\"pinned_limit\": 7", "\"pinned_limit\": 999,\n      \"pinned_limit\": 7", 1);
        assert_ne!(doubled, good);
        assert_eq!(refusal(&doubled), invalid(Item::Member("pinned_limit".into()), Why::Duplicate));
        let newer = good.replacen("\"v\": 1,", "\"v\": 2,\n  \"v\": 1,", 1);
        assert_eq!(refusal(&newer), invalid(Item::Member("v".into()), Why::Duplicate));
        let repeated = r#"{"format":"finaltools-backup","v":2,"screenshot":{"quality":0,"quality":85}}"#;
        assert_eq!(refusal(repeated), invalid(Item::Member("quality".into()), Why::Duplicate));
        assert_eq!(text::refused(&refusal(&newer), &OemNames::NONE), "无法导入：文件里的「v」重复。什么都没有改变。");
        // The same name in two objects is no repeat.
        assert!(decode(good.as_bytes()).is_ok());
    }

    /// Finding 8: what 03's decoder would drop or the session would take silently is refused by its item.
    #[test]
    fn what_a_decoder_would_drop_is_refused() {
        let settings = Builtin::Named(Named::Settings).id();
        let off = edited(|d| d["actions"]["data"]["disabled"] = serde_json::json!(["lock", settings]));
        assert_eq!(refusal(&off), invalid(Item::ActionDisabled { index: 1 }, Why::Settings));
        assert_eq!(text::refused(&refusal(&off), &OemNames::NONE), "无法导入：「动作」设置里停用的第 2 项是「设置」，「设置」不能停用。什么都没有改变。");
        // An unknown id is skipped as before (the approved handling).
        assert!(decode(edited(|d| d["actions"]["data"]["disabled"] = serde_json::json!(["from-a-newer-build"])).as_bytes()).is_ok());
        let lock = EntryKey::for_named(Named::Lock);
        let aliased = edited(|d| d["commands"]["aliases"] = serde_json::json!({ lock.as_str(): ["sp"] }));
        assert_eq!(refusal(&aliased), invalid(Item::AliasEntry { entry: 0 }, Why::ActionAlias));
        // G1-9: a content action has no aliases either; an id no action of this build has keeps the approved handling.
        let content_alias = edited(|d| d["commands"]["aliases"] = serde_json::json!({ "action|web-search": ["ws"] }));
        assert_eq!(refusal(&content_alias), invalid(Item::AliasEntry { entry: 0 }, Why::ActionAlias));
        assert!(decode(edited(|d| d["commands"]["aliases"] = serde_json::json!({ "action|from-a-newer-build": ["nb"] })).as_bytes()).is_ok());
        // G2-1: an empty command target is named as empty, not as a content action.
        let empty = edited(|d| d["preferences"]["data"]["command_hotkeys"][0]["target"] = serde_json::json!(""));
        assert_eq!(refusal(&empty), invalid(Item::CommandTarget { index: 0 }, Why::Blank));
        let content = edited(|d| d["preferences"]["data"]["command_hotkeys"][0]["target"] = serde_json::json!("action|web-search"));
        assert_eq!(refusal(&content), invalid(Item::CommandTarget { index: 0 }, Why::ContentAction));
        // G2-1: a blank alias is named by its entry and place.
        let blank = edited(|d| d["commands"]["aliases"] = serde_json::json!({"item|x": ["a", " "]}));
        assert_eq!(text::refused(&refusal(&blank), &OemNames::NONE), "无法导入：第 1 个有别名的条目的第 2 个别名为空。什么都没有改变。");
    }

    /// Finding 9: a long list of aliases is checked in one pass per entry, a folded repeat at its end found.
    #[test]
    fn a_long_alias_list_is_checked_quickly() {
        let mut list: Vec<String> = (0..100_000).map(|n| format!("a{n}")).collect();
        list.push("Ａ99999".to_string());
        let mut b = sample();
        b.commands.aliases = BTreeMap::from([(EntryKey::for_user_item(r"C:\Tools\A.exe"), list)]);
        let started = std::time::Instant::now();
        assert_eq!(check(&b), Err(invalid(Item::Alias { entry: 0, position: 100_000, alias: "Ａ99999".into() }, Why::Duplicate)));
        assert!(started.elapsed() < std::time::Duration::from_secs(20), "{:?}", started.elapsed());
    }

    /// Finding 10: a file of exactly the cap is read, one byte more is not; an export larger than the cap is not
    /// written, even when the file it came from was compact enough to import.
    #[test]
    fn the_size_cap_on_both_sides() {
        let text = encode(&sample());
        let at_cap = format!("{text}{}", " ".repeat(SIZE_CAP as usize - text.len()));
        assert!(decode(at_cap.as_bytes()).is_ok());
        assert_eq!(refusal(&format!("{at_cap} ")), ImportError::TooLarge);
        // A backup whose compact text fits and whose readable text does not.
        let mut b = sample();
        let key = EntryKey::for_user_item(r"C:\Tools\A.exe");
        b.commands.aliases = BTreeMap::from([(key, (0..330_000).map(|n| format!("{n:x}")).collect())]);
        let compact = serde_json::to_string(&serde_json::from_str::<serde_json::Value>(&encode(&b)).unwrap()).unwrap();
        assert!(compact.len() as u64 <= SIZE_CAP, "{}", compact.len());
        assert_eq!(decode(compact.as_bytes()).map(|d| d.commands), Ok(b.commands.clone()), "imported from its compact text");
        assert!(encode(&b).len() as u64 > SIZE_CAP);
        assert_eq!(export_text(&b), None, "not exported: the same program would refuse it");
        assert_eq!(export_text(&sample()), Some(encode(&sample())));
    }

    /// The startup entry in memory: reads can be made to fail from a given read on, and writes to be ignored.
    struct FakeEntry {
        raw: RefCell<crate::startup::RawEntry>,
        reads: RefCell<u32>,
        fail_reads_from: u32,
        ignore_writes: bool,
        written: RefCell<Vec<String>>,
    }

    impl FakeEntry {
        fn holding(command: Option<&str>, approved: Option<u8>) -> FakeEntry {
            let approved = approved.map(|tag| {
                let mut b = vec![0u8; crate::startup::APPROVAL_LEN];
                b[0] = tag;
                b
            });
            FakeEntry {
                raw: RefCell::new(crate::startup::RawEntry { command: command.map(str::to_string), approved }),
                reads: RefCell::new(0),
                fail_reads_from: u32::MAX,
                ignore_writes: false,
                written: RefCell::new(Vec::new()),
            }
        }
    }

    impl StartupIo for FakeEntry {
        fn read(&self) -> Result<crate::startup::RawEntry, String> {
            *self.reads.borrow_mut() += 1;
            if *self.reads.borrow() >= self.fail_reads_from {
                return Err("read failed".into());
            }
            Ok(self.raw.borrow().clone())
        }
        fn write(&self, command: &str) -> Result<(), String> {
            self.written.borrow_mut().push(format!("write {command}"));
            if !self.ignore_writes {
                self.raw.borrow_mut().command = Some(command.to_string());
            }
            Ok(())
        }
        fn remove(&self) -> Result<(), String> {
            self.written.borrow_mut().push("remove".into());
            if !self.ignore_writes {
                self.raw.borrow_mut().command = None;
            }
            Ok(())
        }
    }

    /// J5a by the 常规 page's rule, the raw value told apart from what it names (review 3, G2 1): off removes a
    /// present value even when it names no executable; a system-disabled entry is not switched on; another program's
    /// entry is replaced for this one; an entry in place is left; success is read back, and a failed or ignored write
    /// or a failed read back is not applied.
    #[test]
    fn the_startup_entry_by_the_general_pages_rule() {
        use crate::startup::{DISABLED_TAG, ENABLED_TAG};
        let exe = std::path::Path::new(r"C:\FT\finaltools.exe");
        let ours = r#""C:\FT\finaltools.exe" --autostart"#;
        let other = r#""D:\Old\finaltools.exe" --autostart"#;
        let apply = |f: &FakeEntry, on: bool| apply_startup(f, Some(exe), on, &mut |_| {});
        // Off, a present value naming nothing: removed, and absence read back.
        let f = FakeEntry::holding(Some(""), None);
        assert_eq!(apply(&f, false), Ok(()));
        assert_eq!((f.written.borrow().clone(), f.raw.borrow().command.clone()), (vec!["remove".to_string()], None));
        // Off, a disabled entry of another program: removed.
        let f = FakeEntry::holding(Some(other), Some(DISABLED_TAG));
        assert_eq!(apply(&f, false), Ok(()));
        assert_eq!(f.raw.borrow().command, None);
        // Off, nothing there: nothing written.
        let f = FakeEntry::holding(None, None);
        assert_eq!(apply(&f, false), Ok(()));
        assert!(f.written.borrow().is_empty());
        // On, switched off by the system: refused, nothing written.
        let f = FakeEntry::holding(Some(ours), Some(DISABLED_TAG));
        assert_eq!(apply(&f, true), Err(StartupNotApplied::Disabled));
        assert!(f.written.borrow().is_empty());
        // On, another program's enabled entry: written for this one.
        let f = FakeEntry::holding(Some(other), Some(ENABLED_TAG));
        assert_eq!(apply(&f, true), Ok(()));
        assert_eq!(f.raw.borrow().command.as_deref(), Some(ours));
        // On, in place already: nothing written.
        let f = FakeEntry::holding(Some(ours), None);
        assert_eq!(apply(&f, true), Ok(()));
        assert!(f.written.borrow().is_empty());
        // On, approval bytes off the rule: written, but not confirmed.
        let f = FakeEntry::holding(Some(ours), Some(0x07));
        assert_eq!(apply(&f, true), Err(StartupNotApplied::Failed));
        // A write the system takes but does not keep, and a read back that fails: not applied.
        let mut f = FakeEntry::holding(None, None);
        f.ignore_writes = true;
        assert_eq!(apply(&f, true), Err(StartupNotApplied::Failed));
        let mut f = FakeEntry::holding(Some(""), None);
        f.fail_reads_from = 2;
        assert_eq!(apply(&f, false), Err(StartupNotApplied::Failed));
        assert_eq!(f.written.borrow().clone(), vec!["remove".to_string()]);
        // The program's own path unknown: nothing read or written.
        let f = FakeEntry::holding(None, None);
        assert_eq!(apply_startup(&f, None, true, &mut |_| {}), Err(StartupNotApplied::Failed));
        assert_eq!((*f.reads.borrow(), f.written.borrow().len()), (0, 0));
    }

    #[test]
    fn a_clash_and_the_shortcut_in_it_are_in_one_language() {
        let said = |of_history| text::restore_clash("Ctrl+K", "A", of_history);
        assert!(said(true).contains("恢复默认后的剪贴板历史快捷键相同"));
        assert!(with(Lang::En, || said(true)).contains("is the same as the clipboard history shortcut after"));
        assert!(with(Lang::En, || said(false)).contains("is the same as the launcher shortcut after"));
    }
}
