//! The launcher owns the effective snapshot. Only an explicit edit or a
//! confirmed import writes screenshot.json. Each Run gets a separate copy.
use ft_common::lang::Text;
use ft_common::{tr, trf};
use super::{handles, place_notice, with};
use crate::centre::{
    self,
    screenshot::{Edit, Languages, View, ACTIONS},
};
use ft_common::summon::Hotkey;
use ft_prefs_core::{
    backup::{Backup, ImportError, Item, Why},
    keyname::{self, OemNames},
    table::{Edited, HotkeyTable, Registrar, SaveRefused, Slot, Status},
};
use ft_shot_core::{
    ocr::Recognition,
    record::Switches,
    settings::{Context, Document, Error, Key, Settings},
};
use crate::{
    snip::{self, Standing},
    util::log,
};
use std::{io, path::Path};

const OFF: Text = Text::new("截图与贴图已停用。在「设置 › 截图与贴图」启用后即可截图。", "Screenshots & Pins is turned off. To take screenshots, turn it on in Settings › Screenshots & Pins.");
const UNREADABLE: Text = Text::new("无法读取 screenshot.json，已使用默认值。请修复文件后再修改设置。", "The file screenshot.json couldn’t be read, so the default settings are in use. Repair the file before you change any settings.");

/// Where pictures and films go while the person has chosen no folder.
#[derive(Clone, Default)]
pub(super) struct Folders {
    pictures: String,
    videos: String,
}

impl Folders {
    pub(super) fn known() -> Self {
        use windows::{
            core::GUID,
            Win32::{
                System::Com::CoTaskMemFree,
                UI::Shell::{FOLDERID_Pictures, FOLDERID_Videos, SHGetKnownFolderPath, KF_FLAG_DONT_VERIFY},
            },
        };
        // SAFETY: the shell allocates the returned string with the COM allocator.
        let path = |id: &GUID| unsafe {
            let p = SHGetKnownFolderPath(id, KF_FLAG_DONT_VERIFY, None).ok()?;
            let result = p.to_string().ok();
            CoTaskMemFree(Some(p.0 as *const _));
            result
        };
        Self { pictures: path(&FOLDERID_Pictures).unwrap_or_default(), videos: path(&FOLDERID_Videos).unwrap_or_default() }
    }
}

fn context(folders: &Folders) -> Context<'_> {
    // Only the helper knows what is installed. It checks the language when a
    // recognition starts, so the host never launches it just to validate this.
    Context {
        pictures: &folders.pictures,
        videos: &folders.videos,
        installed: &|code| !code.is_empty(),
    }
}

fn read(dir: &Path) -> io::Result<Option<String>> {
    match std::fs::read_to_string(dir.join("screenshot.json")) {
        Ok(s) => Ok(Some(s)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

fn parse(text: &str) -> Option<Hotkey> {
    // The file uses layout-independent key names. A name such as "Num +"
    // is a single key, so consume only the four possible modifier prefixes.
    let mut rest = text;
    let mut modifier = |name: &str| {
        rest.strip_prefix(name).is_some_and(|tail| {
            rest = tail;
            true
        })
    };
    let hk = Hotkey {
        ctrl: modifier("Ctrl+"),
        alt: modifier("Alt+"),
        shift: modifier("Shift+"),
        win: modifier("Win+"),
        virtual_key: (1..255).find(|&vk| keyname::key_text(vk, &OemNames::NONE) == rest)?,
    };
    ft_prefs_core::hotkey::form(hk).ok().map(|_| hk)
}

/// The capture's combination while the person has set none, by whether FinalTools is the system's screenshot program
/// (the owner's rule). A test build takes no real combination of the person's.
fn default_capture(chosen: bool) -> Option<Hotkey> {
    if cfg!(feature = "desktop-tests") {
        return None;
    }
    Some(if chosen { snip::KEY } else { Hotkey { ctrl: true, alt: false, shift: false, win: false, virtual_key: u16::from(b'1') } })
}

/// What the file holds for a capture key the person cleared: null and no field both stand for the default.
const CLEARED: &str = "";

/// The combination of each action as it is to be registered.
struct Keys {
    hotkeys: [Option<Hotkey>; 6],
    /// The capture's own combination while the person gave it to another action, and which: theirs counts, and the
    /// capture has none until one of the two changes.
    suspended: Option<(Hotkey, usize)>,
}

impl Keys {
    fn of(s: &Settings, chosen: bool) -> Keys {
        let mut hotkeys = stored(s);
        let own = default_capture(chosen).filter(|_| s.capture_key.is_none());
        let suspended = own.and_then(|own| hotkeys.iter().position(|hk| *hk == Some(own)).map(|i| (own, i)));
        if suspended.is_none() {
            hotkeys[0] = hotkeys[0].or(own);
        }
        Keys { hotkeys, suspended }
    }

    fn suspended_text(&self) -> Option<String> {
        self.suspended.map(|(hk, i)| centre::screenshot::suspended(&crate::hotkeys::text(hk), i as u8))
    }
}

/// Action `i`'s combination from `before` to `after`. The capture lets go of its own first when this edit gives it to
/// `i`, and has it back when the edit fails. The second value: it could not be had back as it was.
fn edit_key(
    table: &mut HotkeyTable,
    (before, after): (&Keys, &Keys),
    i: usize,
    reg: &mut impl Registrar,
    save: impl FnOnce() -> Result<(), SaveRefused>,
) -> (Edited, bool) {
    let gives = i != 0 && before.suspended.is_none() && after.suspended.is_some();
    if gives {
        table.edit_plugin(0, None, reg, || Ok(()));
    }
    let result = table.edit_plugin(i as u8, after.hotkeys[i], reg, save);
    let lost = gives && !matches!(result, Edited::Done) && !matches!(table.edit_plugin(0, before.hotkeys[0], reg, || Ok(())), Edited::Done);
    (result, lost)
}

fn stored(s: &Settings) -> [Option<Hotkey>; 6] {
    let mut i = 0..;
    keys(s).map(|key| i.next().and_then(|i| stored_key(i, key).ok()).flatten())
}

/// A stored key of action `i`: none (not set, or the capture's cleared), a combination, or an error for anything else.
fn stored_key(i: usize, key: Option<&str>) -> Result<Option<Hotkey>, ()> {
    match key {
        None => Ok(None),
        Some(CLEARED) if i == 0 => Ok(None),
        Some(s) => parse(s).map(Some).ok_or(()),
    }
}

fn keys(s: &Settings) -> [Option<&str>; 6] {
    [
        s.capture_key.as_deref(),
        s.ocr_key.as_deref(),
        s.clipboard_key.as_deref(),
        s.file_key.as_deref(),
        s.toggle_key.as_deref(),
        s.close_key.as_deref(),
    ]
}

fn set_key(s: &mut Settings, i: u8, hk: Option<Hotkey>) {
    let fields = [
        &mut s.capture_key,
        &mut s.ocr_key,
        &mut s.clipboard_key,
        &mut s.file_key,
        &mut s.toggle_key,
        &mut s.close_key,
    ];
    *fields[i as usize] = hk.map(|k| keyname::text(k, &OemNames::NONE));
}

pub(super) struct FileSettings {
    folders: Folders,
    pub(super) values: Settings,
    enabled: bool,
    /// FinalTools as the system's screenshot program, as last read.
    standing: Standing,
    notice: Option<String>,
    /// Removed languages the user already heard about in this session.
    told: std::collections::HashSet<String>,
}

impl FileSettings {
    pub(super) fn load(dir: &Path) -> Self {
        let standing = snip::standing(dir, Standing::default());
        Self { standing, ..Self::from_file(read(dir), Folders::known()) }
    }

    fn from_file(source: io::Result<Option<String>>, folders: Folders) -> Self {
        let ctx = context(&folders);
        let (values, notice) = match source.as_ref().ok().and_then(|text| Document::read(text.as_deref()).ok()) {
            None => (Settings::defaults(&ctx), Some(UNREADABLE.into())),
            Some(doc) => {
                let (mut values, mut invalid) = doc.effective(&ctx);
                for (i, (key, _)) in ACTIONS.iter().enumerate() {
                    if stored_key(i, keys(&values)[i]).is_err() {
                        invalid.push(*key);
                        set_key(&mut values, i as u8, None);
                    }
                }
                let notice = (!invalid.is_empty()).then(|| {
                    trf!(
                        "以下截图设置无效，已使用默认值：{}",
                        "These screenshot settings aren’t valid, so their defaults are in use: {}",
                        invalid.iter().map(|k| k.label()).collect::<Vec<_>>().join(tr!("、", ", "))
                    )
                });
                (values, notice)
            }
        };
        Self {
            folders,
            values,
            enabled: super::shot::launcher::status().actions_and_hotkeys(),
            standing: Standing::default(),
            notice,
            told: Default::default(),
        }
    }

    pub(super) fn merge(&self, dir: &Path, next: &Settings) -> io::Result<String> {
        let local = read(dir).unwrap_or_default();
        next.merge_into(local.as_deref(), &context(&self.folders))
            .map_err(|_| io::Error::other("invalid screenshot settings"))
    }
}

/// Only the keys the file names have to be free: the capture's own gives way to them ([`Keys::suspended`]). A backup
/// from before there were recordings names no folder for them, and gets the one of `folders`.
pub(super) fn validate_import(b: &Backup, text: &str, folders: &Folders) -> Result<Settings, ImportError> {
    let invalid = |name: &str, why| ImportError::Invalid {
        item: Item::Member(name.into()),
        why,
    };
    let next = Settings::from_backup(text, &context(folders)).map_err(|e| match e {
        Error::Invalid(key) => invalid(key.label(), Why::Malformed),
        Error::Document => invalid("screenshot", Why::Malformed),
    })?;
    let mut taken = vec![b.launcher.hotkey, b.clipboard.hotkey];
    taken.extend(b.prefs.command_hotkeys.iter().map(|c| c.hotkey));
    for (i, ((key, _), stored)) in ACTIONS.iter().zip(keys(&next)).enumerate() {
        if let Some(hk) = stored_key(i, stored).map_err(|()| invalid(key.label(), Why::Malformed))? {
            if taken.contains(&hk) {
                return Err(invalid(key.label(), Why::Duplicate));
            }
            taken.push(hk);
        }
    }
    Ok(next)
}

pub(super) fn imported(next: Settings) {
    // Let the imported host rows settle before registering the new plugin keys.
    with(|a| {
        a.table.load_plugins([], &mut crate::hotkeys::System { hwnd: handles().hwnd });
        a.screenshot.values = next;
        super::shot::update_save_options(&a.screenshot.values);
        super::shot::update_recognition(&a.screenshot.values);
    });
}

pub(super) fn install() {
    with(|a| {
        super::shot::update_save_options(&a.screenshot.values);
        super::shot::update_recognition(&a.screenshot.values);
        super::shot::beside::install(a.store.dir());
    });
    centre::screenshot::install(current, defaults, apply);
    centre::screenshot::install_default(follow_system, choose_default);
    centre::screenshot::install_languages(ask_languages);
    register();
    ASSOCIATIONS.with(|w| w.replace(snip::Watch::start(handles().hwnd)));
    if let Some(text) = with(|a| a.screenshot.notice.take()).flatten() {
        place_notice(&text);
    }
}

/// Before the window goes.
pub(super) fn stop() {
    ASSOCIATIONS.with(|w| w.take());
}

thread_local! {
    static ASSOCIATIONS: std::cell::RefCell<Option<snip::Watch>> = const { std::cell::RefCell::new(None) };
}

fn ask_languages() -> Languages {
    use ft_shot_core::watch::Status;
    match super::shot::launcher::status() {
        Status::Enabled if super::shot::query_languages() => Languages::Reading,
        Status::Enabled => Languages::Failed,
        Status::Paused => Languages::Paused,
        Status::Disabled | Status::Exiting => Languages::Unknown,
    }
}

/// SC-EDGE-806. Every recognition falls back, but one notice per removed
/// language is enough until the host restarts.
pub(super) fn tell_language_invalid() -> bool {
    with(|a| {
        first_time(
            &mut a.screenshot.told,
            a.screenshot.values.language.as_deref(),
        )
    })
    .unwrap_or(false)
}

fn first_time(told: &mut std::collections::HashSet<String>, language: Option<&str>) -> bool {
    language.is_some_and(|tag| told.insert(tag.to_ascii_lowercase()))
}

/// Whether FinalTools is the system's screenshot program, read again: as an association changes, as the page is entered
/// or active again and as the system starts a capture. A capture key the person has not set follows it.
pub(super) fn follow_system() {
    let changed = with(|a| {
        let now = snip::standing(a.store.dir(), a.screenshot.standing);
        let before = std::mem::replace(&mut a.screenshot.standing, now);
        (before != now).then_some(before.chosen != now.chosen && a.screenshot.values.capture_key.is_none())
    })
    .flatten();
    if let Some(key_moves) = changed {
        log(&format!("screenshot: the system's screenshot program: {:?}", with(|a| a.screenshot.standing)));
        if key_moves {
            register();
        } else {
            centre::screenshot::standing_changed();
        }
    }
}

/// The Settings page where the person chooses.
fn choose_default() -> bool {
    snip::open_settings(with(|a| a.screenshot.standing.registered).unwrap_or(false))
}

/// The system started a capture through FinalTools.
pub(super) fn asked_by_system() {
    follow_system();
    if with(|a| a.screenshot.enabled) == Some(true) {
        press(0);
    } else {
        place_notice(OFF.s());
    }
}

pub(super) fn enabled(on: bool) {
    if with(|a| std::mem::replace(&mut a.screenshot.enabled, on)) != Some(on) {
        register();
    }
}

pub(super) fn register() {
    super::cmd_hotkeys_publish();
    let Some((errors, failed)) = with(|a| {
        let keys = Keys::of(&a.screenshot.values, a.screenshot.standing.chosen);
        let saved = keys
            .hotkeys
            .into_iter()
            .enumerate()
            .filter(|_| a.screenshot.enabled)
            .filter_map(|(i, hk)| Some((i as u8, hk?)));
        a.table.load_plugins(saved, &mut crate::hotkeys::System { hwnd: handles().hwnd });
        let mut errors = Vec::new();
        if a.screenshot.enabled {
            errors.extend(keys.suspended_text().map(|t| trf!("{}：{t}", "{}: {t}", ACTIONS[0].0.label())));
        }
        for (i, (key, _)) in ACTIONS.iter().enumerate() {
            let slot = Slot::Plugin(i as u8);
            if a.table.has(slot) {
                let row = a.table.row(slot);
                if let Status::Unavailable(why) = row.status {
                    errors.push(trf!(
                        "{}：{}",
                        "{}: {}",
                        key.label(),
                        centre::hotkeys::text::unavailable(&crate::hotkeys::text(row.stored), why)
                    ));
                }
            }
        }
        (errors, a.table.take_failed())
    }) else {
        return;
    };
    super::log_failed(&failed);
    if !errors.is_empty() {
        place_notice(&errors.join("\n"));
    }
    crate::guard::request();
    centre::screenshot::refresh();
}

fn current() -> Option<View> {
    with(|a| {
        let keys = Keys::of(&a.screenshot.values, a.screenshot.standing.chosen);
        View {
            enabled: a.screenshot.enabled,
            values: a.screenshot.values.clone(),
            names: keys.hotkeys.map(|hk| hk.map(crate::hotkeys::text).unwrap_or_default()),
            standing: a.screenshot.standing,
            suspended: keys.suspended_text(),
            rows: std::array::from_fn(|i| {
                let slot = Slot::Plugin(i as u8);
                a.table.has(slot).then(|| a.table.row(slot))
            }),
        }
    })
}

fn defaults() -> Option<Settings> {
    with(|a| Settings::defaults(&context(&a.screenshot.folders)))
}

fn apply(edit: Edit) -> Result<(), String> {
    super::cmd_hotkeys_publish();
    // The capture's own combination was taken by another action or given back, or it could not be had back.
    let mut again = false;
    let result = with(|a| {
        let file = &mut a.screenshot;
        let not_saved = centre::general::text::NOT_SAVED;
        if !file.enabled {
            return Err(tr!("扩展已停用", "The extension is turned off").into());
        }
        let ctx = context(&file.folders);
        let source = read(a.store.dir()).map_err(|_| UNREADABLE)?;
        let doc = Document::read(source.as_deref()).map_err(|_| UNREADABLE)?;
        let (key, next) = match edit {
            Edit::Reset(key) => (key, Settings::defaults(&ctx)),
            Edit::Value(key, value) => (key, *value),
            Edit::Clear(i) => {
                let mut next = file.values.clone();
                set_key(&mut next, i, None);
                if i == 0 {
                    next.capture_key = Some(CLEARED.into());
                }
                (ACTIONS[i as usize].0, next)
            }
            Edit::Record(i, hk) => {
                let mut next = file.values.clone();
                set_key(&mut next, i, Some(hk));
                (ACTIONS[i as usize].0, next)
            }
        };
        let text = doc.set(key, &next, &ctx).map_err(|_| not_saved)?;
        let save = || a.store.save_shot(&text).map_err(|_| SaveRefused::Refused);
        // Only this field changes, in the running snapshot as on disk.
        let mut after = file.values.clone();
        after.copy_from(key, &next);
        let chosen = file.standing.chosen;
        let (was, keys) = (Keys::of(&file.values, chosen), Keys::of(&after, chosen));
        if let Some(i) = ACTIONS.iter().position(|(k, _)| *k == key) {
            let hk = keys.hotkeys[i];
            let (result, lost) = edit_key(&mut a.table, (&was, &keys), i, &mut crate::hotkeys::System { hwnd: handles().hwnd }, save);
            again = lost;
            super::log_failed(&a.table.take_failed());
            match result {
                Edited::Done => {}
                Edited::Closed => return Err(not_saved.into()),
                Edited::Refused(r) => return Err(centre::hotkeys::refusal_text(r, &hk.map(crate::hotkeys::text).unwrap_or_default())),
            }
        } else {
            save().map_err(|_| not_saved)?;
        }
        file.values = after;
        super::shot::update_save_options(&file.values);
        super::shot::update_recognition(&file.values);
        again = was.suspended != keys.suspended;
        Ok(())
    })
    .unwrap_or_else(|| Err(centre::general::text::NOT_SAVED.into()));
    if again {
        register();
    }
    if let Err(reason) = &result {
        place_notice(reason);
    }
    crate::guard::request();
    result
}

/// The capture's combination as the settings in `dir` have it, by whether FinalTools is the system's screenshot program.
pub(super) fn capture_of(dir: &Path, chosen: bool) -> Option<Hotkey> {
    let file = FileSettings::from_file(read(dir), Folders::default());
    Keys::of(&file.values, chosen).hotkeys[0]
}

/// The combinations of the other actions, as the settings in `dir` have them.
pub(super) fn others_of(dir: &Path) -> Vec<Hotkey> {
    stored(&FileSettings::from_file(read(dir), Folders::default()).values).into_iter().skip(1).flatten().collect()
}

/// The capture's combination as chosen in the installer, written before [`FileSettings::load`]. False, logged, when it
/// could not be.
pub(super) fn choose_capture(store: &crate::storage::Store, hk: Hotkey) -> bool {
    let folders = Folders::default();
    let ctx = context(&folders);
    let mut next = Settings::defaults(&ctx);
    set_key(&mut next, 0, Some(hk));
    let saved = read(store.dir()).ok().and_then(|source| Document::read(source.as_deref()).ok()?.set(ACTIONS[0].0, &next, &ctx).ok());
    let saved = saved.is_some_and(|text| store.save_shot(&text).is_ok());
    if !saved {
        log("screenshot: the hotkey chosen in the installer could not be saved");
    }
    saved
}

/// What a result window changed. The helper hears what is stored then, which is something else if it could not be.
pub(super) fn from_result(prefs: Recognition) {
    from_helper(&Settings::RECOGNITION, |next| next.set_recognition(prefs));
}

/// The switches on the bar of a recording and which keys it shows (SC-REQ-1102, 1154).
pub(super) fn from_bar(switches: Switches) {
    from_helper(&Settings::SWITCHES, |next| next.set_switches(switches));
}

fn from_helper(keys: &[Key], change: impl FnOnce(&mut Settings)) {
    let stored = with(|a| {
        let file = &mut a.screenshot;
        let mut next = file.values.clone();
        change(&mut next);
        let result = read(a.store.dir())
            .map_err(|_| UNREADABLE)
            .and_then(|source| with_changes(source.as_deref(), keys, &file.values, &next, &context(&file.folders)).map_err(|_| UNREADABLE))
            .and_then(|text| text.map_or(Ok(()), |text| a.store.save_shot(&text)).map_err(|_| centre::general::text::NOT_SAVED));
        if result.is_ok() {
            file.values = next;
        }
        super::shot::update_recognition(&file.values);
        result
    });
    if let Some(Err(reason)) = stored {
        place_notice(reason.s());
    }
    // Only the values: what is being recorded or typed on the page stays.
    centre::screenshot::standing_changed();
}

/// The file with those of `keys` that differ, each on its own as an edit on the page would write it; `None` when none
/// does.
fn with_changes(source: Option<&str>, keys: &[Key], old: &Settings, next: &Settings, ctx: &Context<'_>) -> Result<Option<String>, Error> {
    Document::read(source)?;
    let mut text: Option<String> = None;
    for &key in keys {
        let mut one = old.clone();
        one.copy_from(key, next);
        if one != *old {
            text = Some(Document::read(text.as_deref().or(source))?.set(key, next, ctx)?);
        }
    }
    Ok(text)
}

pub(super) fn press(key: u8) {
    use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
    let Some(&(_, action)) = ACTIONS.get(key as usize) else { return };
    // SAFETY: query only. The handle is opaque to the launcher.
    let window = unsafe { GetForegroundWindow() }.0 as u64;
    if let Some(settings) = with(|a| a.screenshot.values.clone()) {
        super::shot::invoke(action, window, settings);
    }
}

/// Exercise our own message handler and the real registration table. This
/// command never sends keystrokes to the desktop or reads another app's UI.
#[cfg(feature = "desktop-tests")]
pub(super) fn test_command(id: usize) -> isize {
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    let row = centre::screenshot::row(0);
    match id {
        500 => {
            super::open_settings_at(|launcher| centre::Entry::Tray { launcher }, Some(centre::PageId::Screenshot));
            isize::from(centre::open_window().is_some())
        }
        501 | 502 => {
            let key = if id == 501 { "Ctrl+Alt+Shift+F9" } else { "Ctrl+Alt+Shift+F11" };
            let Some(hk) = parse(key) else { return 0 };
            centre::screenshot::record(0, hk);
            isize::from(centre::screenshot::row(0).is_some_and(|row| row.holds(hk)))
        }
        503 => match row.map(|r| r.status) {
            Some(Status::Registered(_)) => 1,
            Some(Status::Yielded) => 2,
            Some(Status::Unavailable(_)) => 3,
            None => 0,
        },
        504 => {
            let Some(ft_prefs_core::table::Row {
                status: Status::Registered(id),
                stored,
            }) = row
            else {
                return 0;
            };
            if !stored.ctrl || !stored.alt || !stored.shift || stored.win {
                return 0;
            }
            super::on_hotkey(WPARAM(id.get() as usize), LPARAM(((stored.virtual_key as isize) << 16) | 7));
            1
        }
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ft_shot_core::{record::Shown, settings::Format};

    fn home() -> Folders {
        Folders { pictures: r"C:\Pictures".into(), videos: r"C:\Videos".into() }
    }

    #[test]
    fn one_invalid_value_does_not_rewrite_or_hide_the_other_settings() {
        let source = r#"{"v":1,"data":{"format":"gif", "language":"zh-Hans", "capture_key":"bad", "quality":88, "extra":[  1 ]}}"#;
        let file = FileSettings::from_file(Ok(Some(source.into())), home());
        let notice = file.notice.unwrap();
        assert!(notice.contains(Key::Format.label()) && notice.contains(Key::CaptureKey.label()));
        assert_eq!(file.values.format, Format::Png);
        assert_eq!(file.values.language.as_deref(), Some("zh-Hans"));
        assert_eq!(file.values.quality, 88);
        assert!(file.values.capture_key.is_none());
        let ctx = context(&file.folders);
        let fixed = Document::read(Some(source)).unwrap().reset(Key::Format, &ctx).unwrap();
        assert_eq!(fixed, source.replace("gif", "png"));
        let fixed = Document::read(Some(&fixed)).unwrap().reset(Key::CaptureKey, &ctx).unwrap();
        assert!(FileSettings::from_file(Ok(Some(fixed)), file.folders).notice.is_none());
    }

    #[test]
    fn a_change_in_a_result_window_writes_only_what_it_changed() {
        let source = r#"{"v":1,"data":{"quality":88, "ocr_copy":true, "extra":[  1 ]}}"#;
        let home = home();
        let ctx = context(&home);
        let old = Document::read(Some(source)).unwrap().effective(&ctx).0;
        let mut next = old.clone();
        let keys = &Settings::RECOGNITION;
        assert_eq!(with_changes(Some(source), keys, &old, &next, &ctx).unwrap(), None);
        next.set_recognition(Recognition { language: Some("ja".into()), ..Default::default() });
        let text = with_changes(Some(source), keys, &old, &next, &ctx).unwrap().unwrap();
        assert_eq!(text, r#"{"v":1,"data":{"quality":88, "ocr_copy":false, "extra":[  1 ],"language":"ja"}}"#);
        assert_eq!(Document::read(Some(&text)).unwrap().effective(&ctx), (next.clone(), vec![]));
        assert!(with_changes(Some("{"), keys, &old, &next, &ctx).is_err());
    }

    /// SC-REQ-1102. A switch that was not touched is not written, so it follows its default.
    #[test]
    fn the_switches_of_a_recording_are_stored_one_by_one() {
        let source = r#"{"v":1,"data":{"quality":88}}"#;
        let home = home();
        let ctx = context(&home);
        let old = Document::read(Some(source)).unwrap().effective(&ctx).0;
        let defaults = Switches { system: true, microphone: false, keys: true, shown: Shown::Shortcuts, pointer: true };
        assert_eq!(old.switches(), defaults);
        let mut next = old.clone();
        next.set_switches(Switches { microphone: true, shown: Shown::All, pointer: false, ..defaults });
        let text = with_changes(Some(source), &Settings::SWITCHES, &old, &next, &ctx).unwrap().unwrap();
        assert_eq!(text, r#"{"v":1,"data":{"quality":88,"record_microphone":true,"record_shown":"all","record_pointer":false}}"#);
    }

    #[test]
    fn a_backup_requires_all_keys_and_rejects_conflicts_before_install() {
        let b = Backup {
            launcher: Default::default(),
            clipboard: Default::default(),
            actions: Default::default(),
            prefs: Default::default(),
            commands: Default::default(),
            autostart: false,
        };
        let home = home();
        let ctx = context(&home);
        let mut values = Settings::defaults(&ctx);
        values.capture_key = Some("Ctrl+Alt+Shift+F9".into());
        let text = values.backup().unwrap();
        let exported = ft_prefs_core::backup::export_with_screenshot(&b, &text).unwrap();
        let (host, section) = ft_prefs_core::backup::decode_with_screenshot(exported.as_bytes()).unwrap();
        assert_eq!(validate_import(&host, &section.unwrap(), &home).unwrap(), values);
        assert_eq!(
            ft_prefs_core::backup::decode_with_screenshot(ft_prefs_core::backup::encode(&b).as_bytes())
                .unwrap()
                .1,
            None
        );
        assert!(validate_import(&b, &text.replace("\"ocr_key\":null,", ""), &home).is_err());
        // Older than recordings: they go to the folder for videos here.
        let older = text.replace(r#","record_system":true,"record_microphone":false,"record_keys":true,"record_shown":"shortcuts","record_pointer":true,"record_rate":"thirty","record_folder":"C:\\Videos""#, "");
        assert!(older.len() < text.len(), "{text}");
        assert_eq!(validate_import(&b, &older, &home).unwrap(), values);
        assert!(validate_import(&b, &text.replace("\"quality\":85", "\"quality\":0"), &home).is_err());
        // The capture's own combination is not a value of the file: it gives way, and the file is taken.
        values.capture_key = None;
        for key in ["Ctrl+1", "Alt+Shift+S"] {
            values.ocr_key = Some(key.into());
            assert_eq!(validate_import(&b, &values.backup().unwrap(), &home).unwrap(), values);
        }
        values.capture_key = Some("Ctrl+Alt+Shift+F9".into());
        values.ocr_key.clone_from(&values.capture_key);
        assert!(validate_import(&b, &values.backup().unwrap(), &home).is_err());
        values.ocr_key = Some(keyname::text(b.launcher.hotkey, &OemNames::NONE));
        assert!(validate_import(&b, &values.backup().unwrap(), &home).is_err());
    }

    #[test]
    fn file_combinations_round_trip_without_a_keyboard_layout() {
        for virtual_key in 0..=255 {
            let hk = Hotkey {
                ctrl: true,
                alt: true,
                shift: true,
                win: false,
                virtual_key,
            };
            if ft_prefs_core::hotkey::form(hk).is_ok() {
                assert_eq!(parse(&keyname::text(hk, &OemNames::NONE)), Some(hk));
            }
        }
    }

    /// Not set, cleared and set are three things: only the first follows the system's choice, and clearing lasts.
    #[test]
    fn a_capture_key_not_set_follows_the_system_and_a_cleared_one_does_not() {
        let file = |data: &str| FileSettings::from_file(Ok(Some(format!(r#"{{"v":1,"data":{data}}}"#))), home());
        let name = |f: &FileSettings, chosen| Keys::of(&f.values, chosen).hotkeys[0].map(|hk| keyname::text(hk, &OemNames::NONE));
        let unset = if cfg!(feature = "desktop-tests") { [None, None] } else { [Some("Ctrl+1".to_string()), Some("Alt+Shift+S".to_string())] };
        for data in ["{}", r#"{"capture_key":null}"#] {
            let f = file(data);
            assert_eq!([name(&f, false), name(&f, true)], unset, "{data}");
        }
        let cleared = file(r#"{"capture_key":""}"#);
        assert!(cleared.notice.is_none() && cleared.values.capture_key.as_deref() == Some(CLEARED));
        assert_eq!([name(&cleared, false), name(&cleared, true)], [None, None]);
        let set = file(r#"{"capture_key":"Ctrl+Alt+F9"}"#);
        assert_eq!([name(&set, false), name(&set, true)], [Some("Ctrl+Alt+F9".to_string()), Some("Ctrl+Alt+F9".to_string())]);
        // No other key has a default or that way to say none.
        assert!(file(r#"{"ocr_key":""}"#).notice.is_some());
        assert!(Keys::of(&file("{}").values, true).hotkeys[1..].iter().all(Option::is_none));
    }

    /// The person's own key counts; the capture's own is back as soon as it is free again.
    #[cfg(not(feature = "desktop-tests"))]
    #[test]
    fn the_captures_own_key_gives_way_to_one_the_person_set() {
        let file = |data: &str| FileSettings::from_file(Ok(Some(format!(r#"{{"v":1,"data":{data}}}"#))), home()).values;
        let ctrl_1 = parse("Ctrl+1");
        let ocr = file(r#"{"ocr_key":"Ctrl+1"}"#);
        assert_eq!(Keys::of(&ocr, false).hotkeys, [None, ctrl_1, None, None, None, None]);
        assert_eq!(Keys::of(&ocr, false).suspended, ctrl_1.map(|hk| (hk, 1)));
        assert!(Keys::of(&ocr, false).suspended_text().unwrap().contains(Key::OcrKey.label()));
        assert_eq!(Keys::of(&ocr, true).hotkeys[..2], [parse("Alt+Shift+S"), ctrl_1]);
        assert_eq!(Keys::of(&ocr, true).suspended, None);
        // A key of the capture's that the person set or cleared is not its own one.
        for data in [r#"{"capture_key":"","ocr_key":"Ctrl+1"}"#, r#"{"capture_key":"Ctrl+Alt+F9","ocr_key":"Ctrl+1"}"#] {
            assert_eq!(Keys::of(&file(data), false).suspended, None);
        }
    }

    /// Recording for another action the combination the capture holds as its own: the action gets it. When that fails
    /// the capture has it as before.
    #[cfg(not(feature = "desktop-tests"))]
    #[test]
    fn an_action_is_given_the_captures_own_key_while_the_capture_holds_it() {
        use ft_prefs_core::table::{HotkeyId, RegisterError};
        #[derive(Default)]
        struct Fake(Vec<(u16, Hotkey)>);
        impl Registrar for Fake {
            fn register(&mut self, id: HotkeyId, hk: Hotkey) -> Result<(), RegisterError> {
                if self.0.iter().any(|(_, other)| *other == hk) {
                    return Err(RegisterError { code: 1409 });
                }
                self.0.push((id.get() as u16, hk));
                Ok(())
            }
            fn unregister(&mut self, id: HotkeyId) -> Result<(), RegisterError> {
                self.0.retain(|(other, _)| i32::from(*other) != i32::from(id.get() as u16));
                Ok(())
            }
        }
        for (chosen, own) in [(false, "Ctrl+1"), (true, "Alt+Shift+S")] {
            let own = parse(own).unwrap();
            let before = Settings::defaults(&context(&Folders::default()));
            let mut after = before.clone();
            set_key(&mut after, 1, Some(own));
            let keys = (&Keys::of(&before, chosen), &Keys::of(&after, chosen));
            let mut reg = Fake::default();
            let mut table = HotkeyTable::start(parse("Ctrl+Alt+F9").unwrap(), parse("Ctrl+Alt+F11").unwrap(), &mut reg);
            table.load_plugins([(0, own)], &mut reg);
            assert!(table.row(Slot::Plugin(0)).holds(own));
            let (result, lost) = edit_key(&mut table, keys, 1, &mut reg, || Err(SaveRefused::Refused));
            assert!(matches!(result, Edited::Refused(_)) && !lost);
            assert!(table.row(Slot::Plugin(0)).holds(own) && !table.has(Slot::Plugin(1)));
            let (result, lost) = edit_key(&mut table, keys, 1, &mut reg, || Ok(()));
            assert!(matches!(result, Edited::Done) && !lost);
            assert!(table.row(Slot::Plugin(1)).holds(own) && !table.has(Slot::Plugin(0)));
        }
    }

    #[test]
    fn a_removed_language_is_reported_once_per_session() {
        let mut told = Default::default();
        assert!(!first_time(&mut told, None));
        assert!(first_time(&mut told, Some("en-GB")));
        assert!(!first_time(&mut told, Some("en-GB")));
        assert!(!first_time(&mut told, None));
        assert!(!first_time(&mut told, Some("en-GB")));
        assert!(first_time(&mut told, Some("ja")));
        assert!(!first_time(&mut told, Some("en-gb")));
        assert!(!first_time(&mut told, Some("ja")));
    }
}
