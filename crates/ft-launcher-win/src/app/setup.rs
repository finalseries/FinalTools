//! What the person chose in the installer, taken over at the next start, and what the installer asks of the program.
//!
//! The installer writes [`FILE`] into the data folder (`installer/FinalTools.iss`), one choice per line, a tab between
//! its parts; a combination is the number [`crate::takeback::pack`] makes:
//!
//! ```text
//! language <zh-CN|en>        the language the person changed the installer to (04's REQ-442)
//! summon   <combination>     the summon hotkey
//! capture  <combination>     the capture's hotkey
//! take_back                  抢回呼出快捷键 on
//! files    <range> <tier>    搜索文件, as chosen in the installer (14's REQ-1408); the names are those of [`RANGES`]
//!                            and [`TIERS`]. Taken only while nothing was chosen in FinalTools itself
//! pins                       a first install: the first plug-ins of 快速设置 are pinned; an earlier one is offered
//!                            them once at its next start, without this line
//! plugin   <id>              a plug-in to install from the store; [`PREVIEW`] is chosen with the file search (14's
//!                            REQ-1443)
//! no_preview                 文件预览 was offered and left out: 预览文件 is turned off, under the same condition as `files`
//! starts   <n>               written by this module: the starts at which the plug-ins could not be had
//! ```
//!
//! The language and the hotkeys are saved as an edit on their pages would be, before the first text and the first
//! registration, so a start with a choice says nothing about the combination it replaced; one that could not be saved stays in the file, and one that something
//! else of FinalTools has is dropped. The plug-ins go through the store's own checked path
//! ([`super::plugins`]); one that could not be had stays in the file for the next start, at most [`STARTS`] times. 文件预览 is
//! tried at every start and nothing is said of a failure, until it was here once or 预览文件 is off.

use std::os::windows::fs::MetadataExt;
use std::path::Path;
use std::time::Duration;

use ft_common::lang::{self, Lang};
use ft_common::summon::Hotkey;
use ft_files_core::tier::Tier;
use ft_files_core::wire::Computer;
use ft_launcher_core::catalog::EntryKey;
use ft_launcher_core::persist::{decode_user_data, USER_DATA_FILE};
use ft_launcher_core::session::{PIN_PLACE, PLUGIN_PREFIX};
use ft_launcher_core::settings::{FileRange, FileSearch, Settings};
use ft_launcher_core::user::UserData;
use ft_prefs_core::groups::{self, Group, Value};
use ft_prefs_core::prefs::{Prefs, UiLanguage};
use ft_prefs_core::startup::Approval;

use super::shot_settings;
use crate::centre::{files, guide};
use crate::startup::StartupEntry;
use crate::storage::Store;
use crate::takeback::{pack, unpack};
use crate::util::log;

/// The installer's name for it.
pub(super) const FILE: &str = "setup-choices.txt";
const STARTS: u32 = 5;
/// The plug-in 文件预览, by its id in the store.
pub(super) const PREVIEW: &str = super::preview::ID;
/// How long a start waits for the hotkeys to be on disk; only one that brings any does.
const WRITTEN_WITHIN: Duration = Duration::from_secs(2);
/// Far above what the installer writes.
const MAX_BYTES: u64 = 4096;
const MAX_PLUGINS: usize = 16;
/// There once a start has looked whether FinalTools had only Chinese here before: what the person chooses since holds.
/// The script knows this name and the two numbers below as well.
const LANGUAGE_KEPT: &str = "language-kept";
/// 0.12 was the first to have a language to choose.
const FIRST_WITH_LANGUAGES: u32 = 12;
/// The upper half of a FILETIME, in steps of seven minutes: 2026-12-27 19:10 UTC, just before 0.12.0 was published.
const LANGUAGES_SINCE: u64 = 31_299_126;

/// There once 开机启动 has been switched on by itself: what the person chooses since holds. The uninstaller takes it away
/// together with the startup entry, and knows it by this name.
const STARTUP_SET: &str = "startup-set";

/// The languages by their names in the file, which are those of the setting.
const LANGUAGES: [(&str, UiLanguage); 2] = [("zh-CN", UiLanguage::Chinese), ("en", UiLanguage::English)];

/// The ranges and the tiers by their names in the file, in the order the settings page has them.
const RANGES: [(&str, FileRange); 4] = [("all", FileRange::All), ("usual", FileRange::Usual), ("personal", FileRange::Personal), ("off", FileRange::Off)];
const TIERS: [(&str, Tier); 3] = [("plain", Tier::Plain), ("packed", Tier::Packed), ("drive", Tier::Drive)];
/// How long the installer waits for what the computer has: longer than it takes, unless a drive sleeps.
pub(super) const LOOK: Duration = Duration::from_secs(3);

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Choices {
    /// Never 跟随系统: whoever left the installer's language alone chose none.
    pub(super) language: Option<UiLanguage>,
    pub(super) summon: Option<Hotkey>,
    pub(super) capture: Option<Hotkey>,
    pub(super) take_back: bool,
    pub(super) files: Option<(FileRange, Tier)>,
    pub(super) pins: bool,
    pub(super) plugins: Vec<String>,
    pub(super) no_preview: bool,
    pub(super) starts: u32,
}

impl Choices {
    pub(super) fn has_preview(&self) -> bool {
        self.plugins.iter().any(|id| id == PREVIEW)
    }

    /// Those to fetch at this start.
    fn to_fetch(&self) -> Vec<String> {
        self.plugins.iter().filter(|id| self.starts < STARTS || *id == PREVIEW).cloned().collect()
    }

    /// A line that is not understood is left out: the file is a wish, and the settings say what holds.
    fn parse(text: &str) -> Choices {
        let mut c = Choices::default();
        let hotkey = |v: &str| v.parse().ok().map(unpack).filter(|hk| ft_prefs_core::hotkey::form(*hk).is_ok());
        let files = |v: &str| {
            let (range, tier) = v.split_once('\t')?;
            Some((RANGES.iter().find(|(name, _)| *name == range)?.1, TIERS.iter().find(|(name, _)| *name == tier)?.1))
        };
        for line in text.trim_start_matches('\u{feff}').lines().map(str::trim) {
            match line.split_once('\t').unwrap_or((line, "")) {
                ("language", v) => c.language = LANGUAGES.iter().find(|(name, _)| *name == v).map(|(_, l)| *l).or(c.language),
                ("summon", v) => c.summon = hotkey(v),
                ("capture", v) => c.capture = hotkey(v),
                ("take_back", _) => c.take_back = true,
                ("files", v) => c.files = files(v),
                ("pins", _) => c.pins = true,
                ("plugin", id) if ft_plugin_core::manifest::is_id(id) && c.plugins.len() < MAX_PLUGINS && !c.plugins.iter().any(|p| p == id) => {
                    c.plugins.push(id.to_string());
                }
                ("no_preview", _) => c.no_preview = true,
                ("starts", n) => c.starts = n.parse().unwrap_or(STARTS),
                _ => {}
            }
        }
        c
    }

    fn text(&self) -> String {
        let hotkey = |name: &str, hk: Option<Hotkey>| hk.map(|hk| format!("{name}\t{}\n", pack(hk))).unwrap_or_default();
        let language = LANGUAGES.iter().find(|(_, l)| Some(*l) == self.language).map(|(name, _)| format!("language\t{name}\n"));
        let mut text = language.unwrap_or_default() + &hotkey("summon", self.summon) + &hotkey("capture", self.capture);
        if self.take_back {
            text.push_str("take_back\n");
        }
        if let Some((range, tier)) = self.files {
            let name = |of: Option<&'static str>| of.expect("every choice has a name");
            let range = name(RANGES.iter().find(|(_, r)| *r == range).map(|(name, _)| *name));
            let tier = name(TIERS.iter().find(|(_, t)| *t == tier).map(|(name, _)| *name));
            text.push_str(&format!("files\t{range}\t{tier}\n"));
        }
        if self.pins {
            text.push_str("pins\n");
        }
        for id in &self.plugins {
            text.push_str(&format!("plugin\t{id}\n"));
        }
        if self.no_preview {
            text.push_str("no_preview\n");
        }
        if self.starts > 0 {
            text.push_str(&format!("starts\t{}\n", self.starts));
        }
        text
    }
}

/// Nothing chosen when there is no file; `None`, logged, for one that is not known now, which is then left as it is.
fn read(dir: &Path) -> Option<Choices> {
    let path = dir.join(FILE);
    let bytes = std::fs::metadata(&path).and_then(|m| if m.len() > MAX_BYTES { Err(std::io::Error::other("too long for the installer's")) } else { std::fs::read(&path) });
    match bytes {
        Ok(bytes) => Some(Choices::parse(&String::from_utf8_lossy(&bytes))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(Choices::default()),
        Err(e) => {
            log(&format!("setup: {FILE} could not be read ({e}); left alone"));
            None
        }
    }
}

/// What is still to come, or no file at all.
pub(super) fn save(dir: &Path, c: &Choices) -> std::io::Result<()> {
    let path = dir.join(FILE);
    if *c == (Choices { starts: c.starts, ..Choices::default() }) {
        return std::fs::remove_file(&path).or_else(|e| if e.kind() == std::io::ErrorKind::NotFound { Ok(()) } else { Err(e) });
    }
    std::fs::create_dir_all(dir)?;
    ft_win_common::files::write_replace(&path, &c.text())
}

fn write(dir: &Path, c: &Choices) -> bool {
    let saved = save(dir, c);
    if let Err(e) = &saved {
        log(&format!("setup: {FILE} could not be updated ({e})"));
    }
    saved.is_ok()
}

/// The language, the hotkeys and the file search the person chose, saved, and in `settings` and `prefs` as this start uses them. Before
/// the first text is made, the hotkeys are registered and screenshot.json is read. What could not be saved is tried
/// again at the next start.
pub(super) fn take_settings(store: &Store, settings: &mut Settings, prefs: &mut Prefs) {
    let Some(mut chosen) = read(store.dir()) else { return };
    // Whoever has turned 预览文件 off since does not want what shows it either.
    if (chosen.no_preview || !settings.preview_files) && chosen.has_preview() {
        chosen.plugins.retain(|id| id != PREVIEW);
        write(store.dir(), &chosen);
    }
    if chosen.language.is_none() && chosen.summon.is_none() && chosen.capture.is_none() && !chosen.take_back && chosen.files.is_none() && !chosen.no_preview {
        return;
    }
    // What was chosen in FinalTools itself since holds.
    let unasked = settings.files.range == FileRange::Unasked;
    let (files, no_preview) = (chosen.files.filter(|_| unasked), chosen.no_preview && unasked);
    if files.is_some() || no_preview {
        let (range, tier) = files.unwrap_or((settings.files.range, settings.files.tier));
        let next = Settings { files: FileSearch { range, tier, ..settings.files.clone() }, preview_files: settings.preview_files && !no_preview, ..settings.clone() };
        // Refused is only what could not be read back. A write that fails is no error here: this start uses the choice,
        // and it waits in the file (see the flush below).
        if store.save(Value::Launcher(next.clone())).is_ok() {
            *settings = next;
        }
    }
    let others = others(store.dir());
    let summon = chosen.summon.filter(|hk| !others.contains(hk) && chosen.capture != Some(*hk));
    let capture = chosen.capture.filter(|hk| !others.contains(hk) && *hk != summon.unwrap_or(settings.hotkey));
    let mut left = Choices { summon, capture, files, no_preview, ..chosen.clone() };
    // The summon may get the combination that the capture gives up. Then the capture's goes first, and while that one
    // waits, so does the summon's: only one of the two would get it.
    let given_up = summon.is_some_and(|hk| [false, true].iter().any(|by_default| shot_settings::capture_of(store.dir(), *by_default) == Some(hk)));
    if let Some(hk) = capture.filter(|_| given_up) {
        left.capture = left.capture.filter(|_| !shot_settings::choose_capture(store, hk));
    }
    let held = given_up && left.capture.is_some();
    let before = settings.clone();
    if let Some(hotkey) = left.summon.filter(|_| !held) {
        let next = Settings { hotkey, ..settings.clone() };
        if store.save(Value::Launcher(next.clone())).is_ok() {
            *settings = next;
        }
    }
    if chosen.take_back || chosen.language.is_some() {
        let next = Prefs { take_back_summon: chosen.take_back || prefs.take_back_summon, language: chosen.language.unwrap_or(prefs.language), ..prefs.clone() };
        if store.save(Value::Preferences(next.clone())).is_ok() {
            *prefs = next;
        }
    }
    // A save is only queued: what was chosen goes from the file once it is on disk.
    if store.flush(WRITTEN_WITHIN) {
        left.summon = left.summon.filter(|hk| *hk != settings.hotkey);
        left.take_back = left.take_back && !prefs.take_back_summon;
        left.language = left.language.filter(|l| *l != prefs.language);
        left.files = left.files.filter(|f| *f != (settings.files.range, settings.files.tier));
        left.no_preview = left.no_preview && settings.preview_files;
    }
    // Each gets the other's, and only the capture's is on disk: both would have one combination there. The capture's goes
    // back, and both wait.
    let in_file = |hk: Hotkey| matches!(group(store.dir(), Group::Launcher), Value::Launcher(s) if s.hotkey == hk);
    if let Some(hk) = left.summon.filter(|hk| given_up && !held && capture == Some(before.hotkey) && !in_file(*hk)) {
        if shot_settings::choose_capture(store, hk) {
            let _ = store.save(Value::Launcher(before.clone()));
            (*settings, left.capture) = (before, capture);
            write(store.dir(), &left);
            return;
        }
    }
    // While the summon chosen with it was refused, the capture's may still be the summon's.
    if left.summon.is_none_or(|hk| hk == settings.hotkey) && left.capture.is_some_and(|hk| shot_settings::choose_capture(store, hk)) {
        left.capture = None;
    }
    let waits = left.language.is_some() || left.summon.is_some() || left.capture.is_some() || left.take_back || left.files.is_some() || left.no_preview;
    log(if waits { "setup: settings chosen in the installer could not all be saved; they wait for the next start" } else { "setup: the settings chosen in the installer are taken over" });
    write(store.dir(), &left);
}

/// Once, for whoever had a FinalTools that spoke only Chinese (04's REQ-442): it goes on in Chinese, also where an update
/// has turned it English since. A language the person chose, here or in the installer, is left as it is. What could not
/// be saved is tried again at the next start. `fresh`: a data folder nothing was in.
pub(super) fn keep_language(store: &Store, prefs: &mut Prefs, fresh: bool) {
    let dir = store.dir();
    // One that waits could not be saved just now; it decides at the next start.
    if dir.join(LANGUAGE_KEPT).exists() || language_waits(dir).is_some() {
        return;
    }
    if !fresh && prefs.language == UiLanguage::System && only_chinese_before(dir) {
        let next = Prefs { language: UiLanguage::Chinese, ..prefs.clone() };
        if store.save(Value::Preferences(next.clone())).is_err() {
            log("setup: the language of an earlier version could not be kept; tried again at the next start");
            return;
        }
        *prefs = next;
        log("setup: an earlier version had only Chinese here; the interface stays Chinese");
        if !store.flush(WRITTEN_WITHIN) {
            return;
        }
    }
    if let Err(e) = ft_win_common::files::write_replace(&dir.join(LANGUAGE_KEPT), "1") {
        log(&format!("setup: {LANGUAGE_KEPT} could not be written ({e})"));
    }
}

/// Whether a version before 0.12 ran on this data folder: the folder is older than 0.12.0, or the log names one. False
/// where neither can be told.
fn only_chinese_before(dir: &Path) -> bool {
    let named = |log: &str| {
        let text = std::fs::read(dir.join(log)).unwrap_or_default();
        let text = String::from_utf8_lossy(&text);
        (0..FIRST_WITH_LANGUAGES).any(|minor| text.contains(&format!("update: version 0.{minor}.")))
    };
    std::fs::metadata(dir).is_ok_and(|m| m.creation_time() >> 32 < LANGUAGES_SINCE) || named("launcher.log") || named("launcher.log.1")
}

/// The language as the next start will have it: chosen at an earlier install, set, or kept from a version that had only
/// Chinese.
pub(super) fn language_to_come(dir: &Path) -> UiLanguage {
    let set = match group(dir, Group::Preferences) {
        Value::Preferences(p) => p.language,
        _ => UiLanguage::default(),
    };
    match language_waits(dir).unwrap_or(set) {
        UiLanguage::System if !dir.join(LANGUAGE_KEPT).exists() && only_chinese_before(dir) => UiLanguage::Chinese,
        language => language,
    }
}

/// Once, for everyone: 开机启动 is on by default (04's REQ-410), and an earlier version, whose default was off, is
/// switched on too. An entry the system switched off is left, and so is one that starts another copy still there. What
/// could not be read or written is tried again at the next start.
pub(super) fn start_with_windows(dir: &Path, startup: &dyn StartupEntry, exe: &Path) {
    if dir.join(STARTUP_SET).exists() {
        return;
    }
    let entry = match startup.read() {
        Ok(raw) => ft_prefs_core::startup::classify(&raw, exe).entry,
        Err(e) => return log(&format!("setup: 开机启动 could not be read ({e:?}); tried again at the next start")),
    };
    match entry {
        Some(e) if e.approval == Approval::Disabled => log("setup: 开机启动 is switched off by the system; left alone"),
        Some(e) if e.matches_this => {}
        Some(e) if e.exe.exists() => log("setup: 开机启动 starts another copy; left alone"),
        _ => {
            let Ok(command) = ft_prefs_core::startup::command_line(exe) else {
                return log("setup: the program's path is too long for 开机启动");
            };
            if let Err(e) = startup.write(&command) {
                return log(&format!("setup: 开机启动 could not be switched on ({e:?}); tried again at the next start"));
            }
            log("setup: 开机启动 is switched on, as it is by default");
        }
    }
    if let Err(e) = ft_win_common::files::write_replace(&dir.join(STARTUP_SET), "1") {
        log(&format!("setup: {STARTUP_SET} could not be written ({e})"));
    }
}

/// The pins of a first install, in `user` and saved; [`offer_pins`] where the person's own data is there already, from an
/// install before it. `fresh`: a data folder nothing was in. One the installer did not make gets none.
pub(super) fn take_pins(store: &Store, user: &mut UserData, limit: u16, fresh: bool) {
    let dir = store.dir();
    let Some(chosen) = read(dir) else { return };
    if !chosen.pins {
        if fresh {
            // On disk too: the next start does not see that the folder was new.
            user.offered_pins = true;
            store.save_user_data(user);
        } else {
            offer_pins(store, user, limit);
        }
        return;
    }
    if dir.join(USER_DATA_FILE).exists() || *user != UserData::default() {
        offer_pins(store, user, limit);
    } else {
        guide::PLUGINS[..guide::PINNED].iter().for_each(|(id, ..)| user.pin(&super::plugins::place_key(id)));
        user.pin(&EntryKey::new(PIN_PLACE));
        user.offered_pins = true;
        store.save_user_data(user);
        // Not on disk yet: the next start does it again.
        if !store.flush(WRITTEN_WITHIN) || !dir.join(USER_DATA_FILE).exists() {
            return;
        }
    }
    write(dir, &Choices { pins: false, ..chosen });
}

/// Once, for whoever had FinalTools before a first install pinned anything: the same pins, after their own and as far as
/// `limit` shows them. A plug-in they pinned already is not pinned twice, and the empty place is for whoever has pinned
/// nothing. Data that could not be read is left as it is.
fn offer_pins(store: &Store, user: &mut UserData, limit: u16) {
    if user.offered_pins || !user_data_reads(store.dir()) {
        return;
    }
    let none = user.pinned.is_empty();
    let own = |id: &str| EntryKey::new(format!("{PLUGIN_PREFIX}{id}"));
    for (id, ..) in &guide::PLUGINS[..guide::PINNED] {
        if user.pinned.len() < usize::from(limit) && !user.pinned.contains(&own(id)) {
            user.pin(&super::plugins::place_key(id));
        }
    }
    if none && user.pinned.len() < usize::from(limit) {
        user.pin(&EntryKey::new(PIN_PLACE));
    }
    user.offered_pins = true;
    store.save_user_data(user);
    log("setup: the pins of a first install are offered to an earlier one");
}

/// Whether the file of the person's data can be read, or is not there at all.
fn user_data_reads(dir: &Path) -> bool {
    match std::fs::read(dir.join(USER_DATA_FILE)) {
        Ok(bytes) => std::str::from_utf8(&bytes).is_ok_and(|t| decode_user_data(t).is_ok()),
        Err(e) => e.kind() == std::io::ErrorKind::NotFound,
    }
}

/// The plug-ins the person chose and does not have yet; none that was tried as often as it is.
pub(super) fn plugins(dir: &Path) -> Vec<String> {
    read(dir).map(|c| c.to_fetch()).unwrap_or_default()
}

/// The same, for this start to fetch, which is counted first. Where it cannot be, none: without a count that is kept
/// they would be tried for ever. [`settled`] says what came of them. 文件预览 is none of them unless 预览文件 is on
/// (`previews`), also where [`take_settings`] could not take it out of the file.
pub(super) fn begin(dir: &Path, previews: bool) -> Vec<String> {
    let Some(mut was) = read(dir) else { return Vec::new() };
    if !previews && was.has_preview() {
        was.plugins.retain(|id| id != PREVIEW);
        write(dir, &was);
    }
    let ids = was.to_fetch();
    if !ids.is_empty() && write(dir, &Choices { starts: was.starts.saturating_add(1).min(STARTS), ..was }) { ids } else { Vec::new() }
}

/// 文件预览 is here, or the person does not want it: it is not fetched for the installer's sake again.
pub(super) fn forget_preview(dir: &Path) {
    if let Some(mut c) = read(dir).filter(Choices::has_preview) {
        c.plugins.retain(|id| id != PREVIEW);
        write(dir, &c);
    }
}

pub(super) fn plugin_name(id: &str) -> &str {
    if id == PREVIEW { super::setup_texts::PREVIEW.s() } else { guide::plugin_name(id) }
}

/// What came of a plug-in that could not be had.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Left {
    /// It is tried again at the next start; `told` when an earlier start said so.
    Waits { told: bool },
    GivenUp,
}

/// The plug-ins of the installer were gone through, after [`begin`]; `failed` could not be had. Hotkeys still waiting
/// stay. A file that cannot be read now is left as it is: the count in it ends the tries. What is said is of the others
/// than 文件预览, which waits as long as it is in the file.
pub(super) fn settled(dir: &Path, failed: &[String]) -> Left {
    let Some(was) = read(dir) else { return Left::Waits { told: false } };
    let starts = was.starts;
    let left: Vec<String> = failed.iter().filter(|id| if *id == PREVIEW { was.has_preview() } else { starts < STARTS }).cloned().collect();
    let gone = left.iter().all(|id| id == PREVIEW);
    write(dir, &Choices { plugins: left, starts: if gone { 0 } else { starts }, ..was });
    if gone { Left::GivenUp } else { Left::Waits { told: starts > 1 } }
}

/// The language chosen at an earlier install and not taken over yet.
fn language_waits(dir: &Path) -> Option<UiLanguage> {
    read(dir)?.language
}

/// The combinations in force, as the settings files say; one that is not set is `None`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Keys {
    pub(super) summon: Option<Hotkey>,
    /// While another program takes Windows' screenshots, and while FinalTools does.
    pub(super) capture: Option<Hotkey>,
    pub(super) capture_default: Option<Hotkey>,
    pub(super) take_back: bool,
    /// What else of FinalTools has a combination. Closed, it holds none of them, so they look free.
    pub(super) others: Vec<Hotkey>,
    /// Chosen at an earlier install, and not taken over yet.
    pub(super) waits: Choices,
}

/// The combinations of FinalTools besides the summon's and the capture's: the history's, the commands' and those of the
/// other screenshot actions.
fn others(dir: &Path) -> Vec<Hotkey> {
    let mut all = shot_settings::others_of(dir);
    if let Value::Clipboard(c) = group(dir, Group::Clipboard) {
        all.push(c.hotkey);
    }
    if let Value::Preferences(p) = group(dir, Group::Preferences) {
        all.extend(p.command_hotkeys.iter().map(|c| c.hotkey));
    }
    all
}

/// A group's settings of a data folder no copy has open; the defaults for a file that is not there or not readable.
pub(super) fn group(dir: &Path, g: Group) -> Value {
    std::fs::read(dir.join(g.file())).ok().and_then(|b| groups::decode_bytes(g, &b).ok()).unwrap_or_else(|| Value::default_for(g))
}

pub(super) fn keys(dir: &Path) -> Keys {
    Keys {
        summon: if let Value::Launcher(s) = group(dir, Group::Launcher) { Some(s.hotkey) } else { None },
        capture: shot_settings::capture_of(dir, false),
        capture_default: shot_settings::capture_of(dir, true),
        take_back: matches!(group(dir, Group::Preferences), Value::Preferences(p) if p.take_back_summon),
        others: others(dir),
        waits: read(dir).unwrap_or_default(),
    }
}

/// `finaltools.exe --setup-keys <file>`: the combinations in force, for the installer to check whether they are free.
/// Reads the settings and writes `out`, nothing else; no window, no log, no running copy is asked.
///
/// One line each: `summon`, `capture` (while another program takes Windows' screenshots) and `capture_default` (while
/// FinalTools does), with the combination as a number and as text; one that is not set is left out. `take_back` when it
/// is on. `other` for each that something else of FinalTools has. `next_summon`, `next_capture` and `next_take_back` are
/// the same as chosen at an earlier install and not taken over yet.
pub fn setup_keys(dir: &Path, out: &Path) -> std::io::Result<()> {
    let keys = keys(dir);
    let mut text = String::new();
    let named = [
        ("summon", keys.summon),
        ("capture", keys.capture),
        ("capture_default", keys.capture_default),
        ("next_summon", keys.waits.summon),
        ("next_capture", keys.waits.capture),
    ];
    for (name, hk) in named.into_iter().chain(keys.others.iter().map(|hk| ("other", Some(*hk)))) {
        if let Some(hk) = hk {
            text.push_str(&format!("{name}\t{}\t{}\n", pack(hk), crate::hotkeys::text(hk)));
        }
    }
    for (name, on) in [("take_back", keys.take_back), ("next_take_back", keys.waits.take_back)] {
        if on {
            text.push_str(&format!("{name}\n"));
        }
    }
    std::fs::write(out, text)
}

/// Whether the installer asks what of the files is to be searched (14's REQ-1408): nothing was chosen in FinalTools or at an
/// earlier install. `app` has the program that searches, once the files are in place.
pub(super) fn asks_files(dir: &Path) -> bool {
    let unasked = matches!(group(dir, Group::Launcher), Value::Launcher(s) if s.files.range == FileRange::Unasked);
    unasked && read(dir).is_some_and(|c| c.files.is_none())
}

/// What the computer has, as the search program in `app` says; one of which nothing is known where it says nothing.
pub(super) fn look(app: &Path) -> Computer {
    crate::files::look_with(&app.join(crate::files::PROGRAM), LOOK).unwrap_or_else(|_| files::unknown())
}

/// `finaltools.exe --setup-files <file> <zh-CN|en>`: what the installer's own pages show of 搜索文件, in that language. Writes `out`,
/// nothing else; an empty one where there is nothing to ask.
///
/// One line each: `range` with its name for [`FILE`], the name to show and what it means; `tier` with the range it goes with
/// and then the same; `best` with the range and the tier that are recommended; `note`.
pub fn setup_files(dir: &Path, out: &Path, language: &str) -> std::io::Result<()> {
    let program = std::env::current_exe()?;
    let app = program.parent().unwrap_or(Path::new(""));
    let text = if asks_files(dir) && app.join(crate::files::PROGRAM).is_file() { files_lines(&look(app), language) } else { String::new() };
    // Setup knows by the mark that it is UTF-8.
    std::fs::write(out, format!("\u{feff}{text}"))
}

fn files_lines(computer: &Computer, language: &str) -> String {
    use super::setup_texts as said;
    let language = if language == "en" { Lang::En } else { Lang::Zh };
    lang::with(language, || {
        let best = computer.recommended();
        let mut text = String::new();
        for (name, range) in RANGES {
            text.push_str(&format!("range\t{name}\t{}\t{}\n", said::range(range), said::range_note(range)));
            for (tier_name, tier) in TIERS.iter().filter(|_| range != FileRange::Off) {
                text.push_str(&format!("tier\t{name}\t{tier_name}\t{}\t{}\n", said::tier(*tier, *tier == best), said::tier_note(*tier, range, computer)));
            }
        }
        let best = TIERS.iter().find(|(_, t)| *t == best).map_or("", |(name, _)| *name);
        text + &format!("best\tall\t{best}\nnote\t{}\nlater\t{}\n", said::why(computer), said::LATER.s())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const K: Hotkey = Hotkey { ctrl: true, alt: true, shift: false, win: false, virtual_key: 0x20 };
    const SHOT: Hotkey = Hotkey { virtual_key: b'S' as u16, ..K };
    const THIRD: Hotkey = Hotkey { virtual_key: b'T' as u16, ..K };

    fn history() -> Hotkey {
        let Value::Clipboard(c) = Value::default_for(Group::Clipboard) else { unreachable!() };
        c.hotkey
    }

    fn folder(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("ft-setup-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn the_installers_lines_are_read_and_others_left_out() {
        let text = format!("\u{feff}summon\t{}\r\ncapture\t7\r\ntake_back\r\nplugin\ttinyimg\r\nplugin\t../x\r\nplugin\ttinyimg\r\nwhat\t1\r\n", pack(K));
        let c = Choices::parse(&text);
        assert_eq!(c, Choices { summon: Some(K), capture: None, take_back: true, plugins: vec!["tinyimg".into()], ..Choices::default() });
        assert_eq!(Choices::parse("summon\tx\nsummon\n"), Choices::default());
    }

    #[test]
    fn the_file_search_of_the_installer_is_taken_once_and_never_over_a_choice() {
        let dir = folder("files");
        let file = dir.join(FILE);
        assert!(asks_files(&dir));
        std::fs::write(&file, "files\tall\tplain\nplugin\tvolume\n").unwrap();
        assert!(!asks_files(&dir), "it was asked");
        let store = Store::open(&dir).unwrap();
        let (mut settings, mut prefs) = (Settings { hotkey: K, ..Settings::default() }, Prefs::default());
        take_settings(&store, &mut settings, &mut prefs);
        let all = FileSearch { range: FileRange::All, tier: Tier::Plain, ..FileSearch::default() };
        assert_eq!((settings.files.clone(), settings.hotkey), (all.clone(), K));
        assert!(matches!(group(&dir, Group::Launcher), Value::Launcher(s) if s.files == all), "on disk");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "plugin\tvolume\n");
        assert!(!asks_files(&dir), "it was chosen");

        // Chosen in FinalTools since: that holds, and the line goes.
        std::fs::write(&file, "files\toff\tpacked\n").unwrap();
        take_settings(&store, &mut settings, &mut prefs);
        assert!(settings.files == all && !file.exists());
        drop(store);
        for wrong in ["files\tall\n", "files\tunasked\tplain\n", "files\tall\tfast\n", "files\n"] {
            assert_eq!(Choices::parse(wrong), Choices::default(), "{wrong}");
        }
        for (_, range) in RANGES {
            for (_, tier) in TIERS {
                let c = Choices { files: Some((range, tier)), ..Choices::default() };
                assert_eq!(Choices::parse(&c.text()), c);
            }
        }
        assert_eq!(RANGES.map(|r| r.1), files::RANGES);
        assert_eq!(TIERS.map(|t| t.1), Tier::ALL);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_file_search_that_could_not_be_saved_waits_for_the_next_start() {
        let dir = folder("files-unsaved");
        let blocked = dir.join(Group::Launcher.file());
        block(&blocked);
        std::fs::write(dir.join(FILE), "files\tpersonal\tdrive\n").unwrap();
        let store = Store::open(&dir).unwrap();
        let (mut settings, mut prefs) = (Settings::default(), Prefs::default());
        take_settings(&store, &mut settings, &mut prefs);
        assert_eq!(settings.files.range, FileRange::Personal, "this start has it");
        assert_eq!(read(&dir).unwrap().files, Some((FileRange::Personal, Tier::Drive)));
        unblock(&blocked);
        settings = Settings::default();
        take_settings(&store, &mut settings, &mut prefs);
        assert!(!dir.join(FILE).exists());
        assert!(matches!(group(&dir, Group::Launcher), Value::Launcher(s) if (s.files.range, s.files.tier) == (FileRange::Personal, Tier::Drive)));
        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// One start on `dir`: what the settings hold on disk after it.
    fn settings_after_a_start(dir: &Path) -> Settings {
        let store = Store::open(dir).unwrap();
        let Value::Launcher(mut settings) = group(dir, Group::Launcher) else { unreachable!() };
        take_settings(&store, &mut settings, &mut Prefs::default());
        assert!(store.flush(WRITTEN_WITHIN));
        assert_eq!(group(dir, Group::Launcher), Value::Launcher(settings.clone()));
        settings
    }

    #[test]
    fn a_preview_left_out_in_the_installer_is_turned_off_once() {
        let dir = folder("no-preview");
        let file = dir.join(FILE);
        for (range, is) in [("all", FileRange::All), ("off", FileRange::Off)] {
            let _ = std::fs::remove_file(dir.join(Group::Launcher.file()));
            std::fs::write(&file, format!("files\t{range}\tplain\nplugin\tvolume\nno_preview\n")).unwrap();
            let s = settings_after_a_start(&dir);
            assert_eq!((s.files.range, s.preview_files), (is, false));
            assert_eq!(std::fs::read_to_string(&file).unwrap(), "plugin\tvolume\n");
        }
        // Turned on since, and an old line: what was chosen in FinalTools holds.
        std::fs::write(dir.join(Group::Launcher.file()), Value::Launcher(Settings { files: FileSearch { range: FileRange::All, ..FileSearch::default() }, ..Settings::default() }).encode()).unwrap();
        std::fs::write(&file, "no_preview\n").unwrap();
        assert!(settings_after_a_start(&dir).preview_files && !file.exists());

        // It waits where it cannot be saved, as the range does.
        std::fs::remove_file(dir.join(Group::Launcher.file())).unwrap();
        let blocked = dir.join(Group::Launcher.file());
        block(&blocked);
        std::fs::write(&file, "files\toff\tplain\nno_preview\n").unwrap();
        let store = Store::open(&dir).unwrap();
        let mut settings = Settings::default();
        take_settings(&store, &mut settings, &mut Prefs::default());
        assert!(!settings.preview_files, "this start has it");
        assert!(read(&dir).unwrap().no_preview && read(&dir).unwrap().files.is_some());
        unblock(&blocked);
        drop(store);
        assert!(!settings_after_a_start(&dir).preview_files && !file.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// An update, a silent installation, a window closed at that step, and an installer that did not ask yet: none of
    /// them says anything of the preview.
    #[test]
    fn without_a_choice_the_preview_is_neither_fetched_nor_turned_off() {
        let dir = folder("preview-unasked");
        let file = dir.join(FILE);
        for text in ["", "files\toff\tpacked\n", "files\tall\tplain\nplugin\tvolume\n", "pins\nplugin\tvolume\npreview\nno_previews\nplugin\tpreview x\n"] {
            let _ = std::fs::remove_file(dir.join(Group::Launcher.file()));
            std::fs::write(&file, text).unwrap();
            assert!(settings_after_a_start(&dir).preview_files, "{text:?}");
            assert!(!begin(&dir, true).iter().any(|id| id == PREVIEW), "{text:?}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_chosen_preview_is_tried_at_every_start_until_it_is_here_or_not_wanted() {
        let dir = folder("preview");
        let file = dir.join(FILE);
        std::fs::write(&file, "files\tall\tplain\nplugin\ttinyimg\nplugin\tpreview\n").unwrap();
        assert!(settings_after_a_start(&dir).preview_files);
        let both = ["tinyimg", PREVIEW].map(String::from);
        for start in 1..=STARTS {
            assert_eq!(begin(&dir, true), both);
            assert_eq!(settled(&dir, &both), if start < STARTS { Left::Waits { told: start > 1 } } else { Left::GivenUp });
        }
        // The other one was given up; this one goes on, and nothing is ever said to wait.
        for _ in 0..2 * STARTS {
            assert!(settings_after_a_start(&dir).preview_files);
            assert_eq!(begin(&dir, true), [PREVIEW]);
            assert_eq!(settled(&dir, &both[1..]), Left::GivenUp);
        }
        // Not wanted any more while it was on its way.
        assert_eq!(begin(&dir, true), [PREVIEW]);
        forget_preview(&dir);
        assert_eq!(settled(&dir, &both[1..]), Left::GivenUp);
        assert!(!file.exists());

        // Here once: removed later, there is nothing to bring it back.
        std::fs::write(&file, "plugin\tpreview\n").unwrap();
        assert_eq!(begin(&dir, true), [PREVIEW]);
        assert_eq!(settled(&dir, &[]), Left::GivenUp);
        assert!(!file.exists() && begin(&dir, true).is_empty());

        // 预览文件 turned off before it could be had: turned on again it is not fetched either.
        std::fs::write(&file, "plugin\ttinyimg\nplugin\tpreview\n").unwrap();
        let off = Settings { files: FileSearch { range: FileRange::All, ..FileSearch::default() }, preview_files: false, ..Settings::default() };
        std::fs::write(dir.join(Group::Launcher.file()), Value::Launcher(off).encode()).unwrap();
        assert!(!settings_after_a_start(&dir).preview_files);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "plugin\ttinyimg\n");

        // Nor where the file could not be written then, and can be a moment later.
        std::fs::write(&file, "plugin\ttinyimg\nplugin\tpreview\n").unwrap();
        block(&file);
        assert!(!settings_after_a_start(&dir).preview_files && read(&dir).unwrap().has_preview());
        unblock(&file);
        assert_eq!(begin(&dir, false), ["tinyimg"]);
        assert!(!read(&dir).unwrap().has_preview());
        std::fs::write(&file, "plugin\tpreview\n").unwrap();
        assert!(begin(&dir, false).is_empty() && !file.exists(), "turned on again, it is not fetched");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// What the installer's own pages read: each line has all its parts, in either language, and a tier for each range.
    #[test]
    fn the_installers_pages_are_told_every_choice() {
        let computer = Computer { memory: 16 << 30, names: Some(16_200_000), hard_disk: false, searched: Vec::new(), left_out: Vec::new() };
        for (language, all) in [("zh-CN", "所有文件（推荐）"), ("en", "All files (recommended)")] {
            let text = files_lines(&computer, language);
            let lines: Vec<Vec<&str>> = text.lines().map(|l| l.split('\t').collect()).collect();
            assert_eq!(lines[0][..3], ["range", "all", all]);
            let of = |kind: &str, parts: usize| lines.iter().filter(|l| l[0] == kind && l.len() == parts && l.iter().all(|p| !p.is_empty())).count();
            assert_eq!((of("range", 4), of("tier", 5), of("best", 3), of("note", 2), of("later", 2)), (4, 9, 1, 1, 1));
            assert_eq!(lines.len(), 16);
            assert!(text.contains("best\tall\tpacked\n"));
        }
    }

    #[test]
    fn a_first_install_pins_once_and_never_over_what_the_person_has() {
        let dir = folder("pins");
        let file = dir.join(FILE);
        std::fs::write(&file, "pins\nplugin\tvolume\n").unwrap();
        let store = Store::open(&dir).unwrap();
        let mut user = store.load_user_data();
        take_pins(&store, &mut user, 8, true);
        let keys = ["plugin|+volume", "plugin|+display", "plugin|+localsend", PIN_PLACE];
        assert_eq!(user.pinned.iter().map(|k| k.as_str()).collect::<Vec<_>>(), keys);
        assert_eq!(store.load_user_data(), user, "on disk");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "plugin\tvolume\n", "the plug-in still waits");

        // Unpinned since, and installed anew over the same data.
        user.unpin(&user.pinned[0].clone());
        store.save_user_data(&user);
        assert!(store.flush(WRITTEN_WITHIN));
        std::fs::write(&file, "pins\n").unwrap();
        let mut again = store.load_user_data();
        take_pins(&store, &mut again, 8, false);
        assert_eq!(again, user);
        assert!(!file.exists());
        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_earlier_install_is_offered_the_pins_once() {
        let dir = folder("offered");
        let store = Store::open(&dir).unwrap();
        let shown = |u: &UserData| u.pinned.iter().map(|k| k.as_str().to_string()).collect::<Vec<_>>();
        // Their own stay first, and one pinned already is not pinned again.
        let mut user = UserData::default();
        user.pin(&EntryKey::new("lnk|A"));
        user.pin(&EntryKey::new("plugin|display"));
        store.save_user_data(&user);
        assert!(store.flush(WRITTEN_WITHIN));
        take_pins(&store, &mut user, 8, false);
        assert_eq!(shown(&user), ["lnk|A", "plugin|display", "plugin|+volume", "plugin|+localsend"]);
        assert!(store.flush(WRITTEN_WITHIN));
        assert_eq!(store.load_user_data(), user, "on disk");
        user.unpin(&EntryKey::new("plugin|+volume"));
        let left = user.clone();
        take_pins(&store, &mut user, 8, false);
        assert_eq!(user, left, "once");

        // Whoever pinned nothing gets the empty place too; nothing goes past what is shown.
        let mut none = UserData::default();
        take_pins(&store, &mut none, 8, false);
        assert_eq!(shown(&none), ["plugin|+volume", "plugin|+display", "plugin|+localsend", PIN_PLACE]);
        let mut full = UserData::default();
        full.pin(&EntryKey::new("lnk|A"));
        take_pins(&store, &mut full, 2, false);
        assert_eq!(shown(&full), ["lnk|A", "plugin|+volume"]);

        // A new folder the installer did not make; data that cannot be read.
        let mut new = UserData::default();
        take_pins(&store, &mut new, 8, true);
        assert_eq!(new, UserData { offered_pins: true, ..UserData::default() });
        assert!(store.flush(WRITTEN_WITHIN));
        let mut next = store.load_user_data();
        take_pins(&store, &mut next, 8, false);
        assert_eq!(next, new, "nor at its next start");
        std::fs::write(dir.join(USER_DATA_FILE), "{broken").unwrap();
        let mut lost = UserData::default();
        take_pins(&store, &mut lost, 8, false);
        assert_eq!(lost, UserData::default());
        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_chosen_language_is_saved_once() {
        let dir = folder("language");
        let file = dir.join(FILE);
        for (name, chosen) in LANGUAGES {
            std::fs::write(&file, format!("language\t{name}\nplugin\ttinyimg\n")).unwrap();
            assert_eq!(language_waits(&dir), Some(chosen));
            let store = Store::open(&dir).unwrap();
            let (mut settings, mut prefs) = (Settings::default(), Prefs { take_back_summon: true, ..Prefs::default() });
            take_settings(&store, &mut settings, &mut prefs);
            assert_eq!(prefs, Prefs { take_back_summon: true, language: chosen, ..Prefs::default() });
            assert_eq!(group(&dir, Group::Preferences), Value::Preferences(prefs), "on disk");
            assert_eq!(std::fs::read_to_string(&file).unwrap(), "plugin\ttinyimg\n");
        }
        assert_eq!(Choices::parse("language\tsystem\nlanguage\n"), Choices::default());
        assert_eq!(Choices::parse("language\ten\nlanguage\tsystem\n").language, Some(UiLanguage::English));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The folder as one made at that FILETIME.
    fn made_at(dir: &Path, filetime: u64) {
        use std::os::windows::fs::{FileTimesExt, OpenOptionsExt};
        // FILE_WRITE_ATTRIBUTES, and FILE_FLAG_BACKUP_SEMANTICS, which opens a folder.
        let folder = std::fs::OpenOptions::new().access_mode(0x100).custom_flags(0x0200_0000).open(dir).unwrap();
        let since_1601 = Duration::from_nanos(100) * u32::try_from(filetime >> 32).unwrap();
        let time = std::time::UNIX_EPOCH - Duration::from_secs(11_644_473_600) + since_1601 * 0x1_0000 * 0x1_0000 + Duration::from_nanos((filetime & 0xffff_ffff) * 100);
        folder.set_times(std::fs::FileTimes::new().set_created(time)).unwrap();
        assert_eq!(std::fs::metadata(dir).unwrap().creation_time(), filetime);
    }

    /// One start of the program on `dir`: the language it has then.
    fn started(dir: &Path, fresh: bool) -> UiLanguage {
        let store = Store::open(dir).unwrap();
        let Value::Preferences(mut prefs) = group(dir, Group::Preferences) else { unreachable!() };
        take_settings(&store, &mut Settings::default(), &mut prefs);
        keep_language(&store, &mut prefs, fresh);
        prefs.language
    }

    fn set_language(dir: &Path, language: UiLanguage) {
        std::fs::write(dir.join(Group::Preferences.file()), ft_prefs_core::prefs::encode(&Prefs { language, ..Prefs::default() })).unwrap();
    }

    #[test]
    fn a_version_with_only_chinese_is_known_by_the_folders_age_or_by_the_log() {
        let dir = folder("before");
        assert!(!only_chinese_before(&dir), "a new folder without a log");
        for (log, line, before) in [
            ("launcher.log", "1.0 update: version 0.11.0, an installed copy", true),
            ("launcher.log.1", "1.0 x\n1.0 update: version 0.1.0, an installed copy\n2.0 update: version 0.16.0, an installed copy", true),
            ("launcher.log", "1.0 update: version 0.12.0, an installed copy\n2.0 update: version 1.1.0, an installed copy", false),
        ] {
            std::fs::write(dir.join(log), line).unwrap();
            assert_eq!((only_chinese_before(&dir), language_to_come(&dir) == UiLanguage::Chinese), (before, before), "{line}");
            std::fs::remove_file(dir.join(log)).unwrap();
        }
        made_at(&dir, LANGUAGES_SINCE << 32);
        assert!(!only_chinese_before(&dir));
        made_at(&dir, (LANGUAGES_SINCE << 32) - 1);
        assert!(only_chinese_before(&dir));
        assert!(!only_chinese_before(&dir.join("none")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn whoever_had_only_chinese_keeps_it_once() {
        const OLD: &str = "1.0 update: version 0.11.0, an installed copy\n";
        let dir = folder("kept");
        std::fs::write(dir.join("launcher.log"), OLD).unwrap();
        // From 0.11, which had no such setting, and on what 0.12 to 0.16 made of it.
        for already in [false, true] {
            let _ = std::fs::remove_file(dir.join(LANGUAGE_KEPT));
            let _ = std::fs::remove_file(dir.join(Group::Preferences.file()));
            if already {
                set_language(&dir, UiLanguage::System);
            }
            assert_eq!(language_to_come(&dir), UiLanguage::Chinese);
            assert_eq!(started(&dir, false), UiLanguage::Chinese);
            assert!(matches!(group(&dir, Group::Preferences), Value::Preferences(p) if p.language == UiLanguage::Chinese), "on disk");
            // 跟随系统 chosen since holds, the log as it was.
            set_language(&dir, UiLanguage::System);
            assert_eq!((language_to_come(&dir), started(&dir, false)), (UiLanguage::System, UiLanguage::System));
        }

        // English chosen before is left, and so is what is chosen after it.
        std::fs::remove_file(dir.join(LANGUAGE_KEPT)).unwrap();
        set_language(&dir, UiLanguage::English);
        assert_eq!((language_to_come(&dir), started(&dir, false)), (UiLanguage::English, UiLanguage::English));
        set_language(&dir, UiLanguage::System);
        assert_eq!(started(&dir, false), UiLanguage::System);

        // So is one chosen in the installer.
        std::fs::remove_file(dir.join(LANGUAGE_KEPT)).unwrap();
        std::fs::write(dir.join(FILE), "language\ten\n").unwrap();
        assert_eq!((language_to_come(&dir), started(&dir, false)), (UiLanguage::English, UiLanguage::English));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn whoever_never_had_only_chinese_goes_on_as_windows() {
        let dir = folder("never");
        assert_eq!(started(&dir, true), UiLanguage::System);
        assert!(dir.join(LANGUAGE_KEPT).exists() && !dir.join(Group::Preferences.file()).exists());
        std::fs::remove_file(dir.join(LANGUAGE_KEPT)).unwrap();
        std::fs::write(dir.join("launcher.log"), "1.0 update: version 0.16.0, an installed copy\n").unwrap();
        assert_eq!((language_to_come(&dir), started(&dir, false)), (UiLanguage::System, UiLanguage::System));
        // A clock that is years behind makes no first install an old one.
        std::fs::remove_file(dir.join(LANGUAGE_KEPT)).unwrap();
        made_at(&dir, 1 << 32);
        assert_eq!(started(&dir, true), UiLanguage::System);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn it_starts_with_windows_once_by_itself() {
        use crate::startup::{FileEntry, RawEntry, FAKE_FILE};
        let dir = folder("startup");
        let exe = dir.join("finaltools.exe");
        let other = dir.join("other.exe");
        let command = |exe: &Path| ft_prefs_core::startup::command_line(exe).unwrap();
        let entry = FileEntry::in_dir(&dir);
        let start = || start_with_windows(&dir, &entry, &exe);
        let now = || entry.read().unwrap().command;
        // A first install, and an earlier version where it was off: there is no entry in either.
        start();
        assert_eq!((now(), dir.join(STARTUP_SET).exists()), (Some(command(&exe)), true));
        // Switched off since: it stays off.
        entry.remove().unwrap();
        start();
        assert_eq!(now(), None);

        let mut disabled = vec![0; ft_prefs_core::startup::APPROVAL_LEN];
        disabled[0] = ft_prefs_core::startup::DISABLED_TAG;
        let from = |exe: &Path, approved: Option<&Vec<u8>>| {
            let _ = std::fs::remove_file(dir.join(STARTUP_SET));
            let raw = RawEntry { command: Some(command(exe)), approved: approved.cloned() };
            std::fs::write(dir.join(FAKE_FILE), ft_prefs_core::startup::encode_fake(&raw)).unwrap();
            start();
            assert!(dir.join(STARTUP_SET).exists());
            assert_eq!(entry.read().unwrap().approved, raw.approved);
            now().unwrap()
        };
        // One that is not there any more starts nothing; one that is there is left, and so is what the system switched off.
        assert_eq!(from(&other, None), command(&exe));
        assert_eq!(from(&other, Some(&disabled)), command(&other));
        std::fs::write(&other, "").unwrap();
        assert_eq!(from(&other, None), command(&other));
        assert_eq!(from(&exe, Some(&disabled)), command(&exe));

        // What cannot be read waits for the next start.
        std::fs::remove_file(dir.join(STARTUP_SET)).unwrap();
        std::fs::write(dir.join(FAKE_FILE), "not json").unwrap();
        start();
        assert!(!dir.join(STARTUP_SET).exists());
        std::fs::remove_file(dir.join(FAKE_FILE)).unwrap();
        start();
        assert_eq!((now(), dir.join(STARTUP_SET).exists()), (Some(command(&exe)), true));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn chosen_hotkeys_are_saved_once_and_the_plugins_stay() {
        let dir = folder("hotkeys");
        std::fs::write(dir.join(FILE), format!("summon\t{}\ncapture\t{}\ntake_back\nplugin\ttinyimg\n", pack(K), pack(SHOT))).unwrap();
        let waiting = keys(&dir).waits;
        assert_eq!((waiting.summon, waiting.capture, waiting.take_back), (Some(K), Some(SHOT), true));
        let (mut settings, mut prefs) = (Settings::default(), Prefs::default());
        {
            let store = Store::open(&dir).unwrap();
            take_settings(&store, &mut settings, &mut prefs);
        }
        assert!(settings.hotkey == K && prefs.take_back_summon);
        assert_eq!(shot_settings::capture_of(&dir, false), Some(SHOT));
        let out = dir.join("keys.txt");
        setup_keys(&dir, &out).unwrap();
        let line = |name: &str, hk| format!("{name}\t{}\t{}\n", pack(hk), crate::hotkeys::text(hk));
        let said = line("summon", K) + &line("capture", SHOT) + &line("capture_default", SHOT) + &line("other", history()) + "take_back\n";
        assert_eq!(std::fs::read_to_string(&out).unwrap(), said);
        assert_eq!(read(&dir), Some(Choices { plugins: vec!["tinyimg".into()], ..Choices::default() }));

        // A combination the history has is not taken, nor one for both.
        let store = Store::open(&dir).unwrap();
        for (summon, capture) in [(history(), history()), (THIRD, THIRD), (history(), K)] {
            std::fs::write(dir.join(FILE), format!("summon\t{}\ncapture\t{}\n", pack(summon), pack(capture))).unwrap();
            let before = settings.clone();
            take_settings(&store, &mut settings, &mut prefs);
            assert_eq!(settings, before);
            assert!(!dir.join(FILE).exists());
        }
        assert_eq!(shot_settings::capture_of(&dir, false), Some(THIRD), "the capture has the one meant for both");
        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Until [`unblock`] `file` cannot be written.
    fn block(file: &Path) {
        ft_win_common::files::temps(file).for_each(|t| std::fs::create_dir(t).unwrap());
    }

    fn unblock(file: &Path) {
        ft_win_common::files::temps(file).for_each(|t| std::fs::remove_dir(t).unwrap());
    }

    /// A settings file that cannot be written (folders have the names it is written under first): the choice stays for
    /// the next start, past what becomes of the plug-ins, and holds for this one.
    #[test]
    fn a_hotkey_that_could_not_be_saved_waits_for_the_next_start() {
        let dir = folder("unsaved");
        for file in [Group::Launcher.file(), "screenshot.json"] {
            block(&dir.join(file));
        }
        let text = format!("summon\t{}\ncapture\t{}\ntake_back\nplugin\ttinyimg\n", pack(K), pack(SHOT));
        std::fs::write(dir.join(FILE), &text).unwrap();
        let (mut settings, mut prefs) = (Settings::default(), Prefs::default());
        let store = Store::open(&dir).unwrap();
        take_settings(&store, &mut settings, &mut prefs);
        assert_eq!(settings.hotkey, K);
        assert_eq!(std::fs::read_to_string(dir.join(FILE)).unwrap(), text);
        assert_eq!(begin(&dir, true), ["tinyimg"]);
        assert_eq!(settled(&dir, &["tinyimg".into()]), Left::Waits { told: false });
        assert_eq!(settled(&dir, &[]), Left::GivenUp);
        assert_eq!(read(&dir), Some(Choices { summon: Some(K), capture: Some(SHOT), take_back: true, ..Choices::default() }));

        // Only what is saved goes.
        unblock(&dir.join(Group::Launcher.file()));
        take_settings(&store, &mut settings, &mut prefs);
        assert_eq!(read(&dir), Some(Choices { capture: Some(SHOT), ..Choices::default() }));
        assert!(matches!(group(&dir, Group::Launcher), Value::Launcher(s) if s.hotkey == K));
        unblock(&dir.join("screenshot.json"));
        take_settings(&store, &mut settings, &mut prefs);
        assert!(!dir.join(FILE).exists() && keys(&dir).take_back);
        assert_eq!(shot_settings::capture_of(&dir, false), Some(SHOT));
        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_plugin_that_cannot_be_had_is_tried_at_a_few_starts() {
        let dir = folder("starts");
        std::fs::write(dir.join(FILE), "plugin\ttinyimg\nplugin\timagegen\n").unwrap();
        assert_eq!(plugins(&dir), ["tinyimg", "imagegen"]);
        let failed = ["imagegen".to_string()];
        assert_eq!(begin(&dir, true), ["tinyimg", "imagegen"]);
        assert_eq!(settled(&dir, &failed), Left::Waits { told: false });
        assert_eq!(plugins(&dir), ["imagegen"]);
        for _ in 2..STARTS {
            assert_eq!(begin(&dir, true), ["imagegen"]);
            assert_eq!(settled(&dir, &failed), Left::Waits { told: true });
        }
        assert_eq!(begin(&dir, true), ["imagegen"]);
        // The last try, and what is left of it after an end that came before it was settled.
        assert!(plugins(&dir).is_empty() && begin(&dir, true).is_empty());
        assert_eq!(settled(&dir, &failed), Left::GivenUp);
        assert!(!dir.join(FILE).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_try_that_cannot_be_counted_is_none() {
        let dir = folder("uncounted");
        let text = "plugin\ttinyimg\nstarts\t3\n";
        std::fs::write(dir.join(FILE), text).unwrap();
        let blocked = dir.join(FILE);
        block(&blocked);
        assert!(begin(&dir, true).is_empty());
        assert_eq!(std::fs::read_to_string(dir.join(FILE)).unwrap(), text);
        unblock(&blocked);
        assert_eq!(begin(&dir, true), ["tinyimg"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_file_that_cannot_be_read_is_left_as_it_is() {
        let dir = folder("unread");
        std::fs::write(dir.join(FILE), "plugin\ttinyimg\n").unwrap();
        assert_eq!(begin(&dir, true), ["tinyimg"]);
        let long = format!("summon\t{}\n{}", pack(K), "#".repeat(MAX_BYTES as usize));
        std::fs::write(dir.join(FILE), &long).unwrap();
        assert_eq!(settled(&dir, &[]), Left::Waits { told: false });
        assert_eq!(std::fs::read_to_string(dir.join(FILE)).unwrap(), long);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The summon and the capture each get the other's, and the second of the two cannot be saved.
    #[test]
    fn two_combinations_change_places_together_or_not_at_all() {
        let dir = folder("swapped");
        let store = Store::open(&dir).unwrap();
        assert!(shot_settings::choose_capture(&store, K));
        let own = Settings::default().hotkey;
        let blocked = dir.join(Group::Launcher.file());
        block(&blocked);
        let text = format!("summon\t{}\ncapture\t{}\n", pack(K), pack(own));
        std::fs::write(dir.join(FILE), &text).unwrap();
        let (mut settings, mut prefs) = (Settings::default(), Prefs::default());
        take_settings(&store, &mut settings, &mut prefs);
        assert_eq!((settings.hotkey, shot_settings::capture_of(&dir, false)), (own, Some(K)));
        assert_eq!(std::fs::read_to_string(dir.join(FILE)).unwrap(), text);

        unblock(&blocked);
        take_settings(&store, &mut settings, &mut prefs);
        assert_eq!((settings.hotkey, shot_settings::capture_of(&dir, false)), (K, Some(own)));
        assert!(!dir.join(FILE).exists());
        drop(store);
        assert!(matches!(group(&dir, Group::Launcher), Value::Launcher(s) if s.hotkey == K));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The summon gets the combination that the capture gives up, so neither changes without the other.
    #[test]
    fn a_combination_passes_from_the_capture_to_the_summon_only_once_it_is_given_up() {
        let dir = folder("passed");
        let store = Store::open(&dir).unwrap();
        assert!(shot_settings::choose_capture(&store, K));
        let blocked = dir.join("screenshot.json");
        block(&blocked);
        let text = format!("summon\t{}\ncapture\t{}\n", pack(K), pack(SHOT));
        std::fs::write(dir.join(FILE), &text).unwrap();
        let (mut settings, mut prefs) = (Settings::default(), Prefs::default());
        take_settings(&store, &mut settings, &mut prefs);
        assert_eq!(settings, Settings::default());
        assert_eq!(std::fs::read_to_string(dir.join(FILE)).unwrap(), text);

        unblock(&blocked);
        take_settings(&store, &mut settings, &mut prefs);
        assert!(settings.hotkey == K && !dir.join(FILE).exists());
        assert_eq!(shot_settings::capture_of(&dir, false), Some(SHOT));
        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
