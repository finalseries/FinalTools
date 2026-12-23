//! What the person chose in the installer, taken over at the next start, and what the installer asks of the program.
//!
//! The installer writes [`FILE`] into the data folder (`installer/FinalTools.iss`), one choice per line, a tab between
//! its parts; a combination is the number [`crate::takeback::pack`] makes:
//!
//! ```text
//! summon   <combination>     the summon hotkey
//! capture  <combination>     the capture's hotkey
//! take_back                  抢回呼出快捷键 on
//! plugin   <id>              a plug-in to install from the store
//! starts   <n>               written by this module: the starts at which the plug-ins could not be had
//! ```
//!
//! The hotkeys are saved as an edit on their pages would be, before the first registration, so a start with a choice
//! says nothing about the combination it replaced. The plug-ins go through the store's own checked path
//! ([`super::plugins`]); one that could not be had stays in the file for the next start, at most [`STARTS`] times.

use std::path::Path;

use ft_common::summon::Hotkey;
use ft_launcher_core::settings::Settings;
use ft_prefs_core::groups::{self, Group, Value};
use ft_prefs_core::prefs::Prefs;

use super::shot_settings;
use crate::storage::Store;
use crate::takeback::{pack, unpack};
use crate::util::log;

/// The installer's name for it.
pub(super) const FILE: &str = "setup-choices.txt";
const STARTS: u32 = 5;
/// Far above what the installer writes.
const MAX_BYTES: u64 = 4096;
const MAX_PLUGINS: usize = 16;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Choices {
    pub(super) summon: Option<Hotkey>,
    pub(super) capture: Option<Hotkey>,
    pub(super) take_back: bool,
    pub(super) plugins: Vec<String>,
    pub(super) starts: u32,
}

impl Choices {
    /// A line that is not understood is left out: the file is a wish, and the settings say what holds.
    fn parse(text: &str) -> Choices {
        let mut c = Choices::default();
        let hotkey = |v: &str| v.parse().ok().map(unpack).filter(|hk| ft_prefs_core::hotkey::form(*hk).is_ok());
        for line in text.trim_start_matches('\u{feff}').lines().map(str::trim) {
            match line.split_once('\t').unwrap_or((line, "")) {
                ("summon", v) => c.summon = hotkey(v),
                ("capture", v) => c.capture = hotkey(v),
                ("take_back", _) => c.take_back = true,
                ("plugin", id) if ft_plugin_core::manifest::is_id(id) && c.plugins.len() < MAX_PLUGINS && !c.plugins.iter().any(|p| p == id) => {
                    c.plugins.push(id.to_string());
                }
                ("starts", n) => c.starts = n.parse().unwrap_or(STARTS),
                _ => {}
            }
        }
        c
    }

    fn text(&self) -> String {
        let hotkey = |name: &str, hk: Option<Hotkey>| hk.map(|hk| format!("{name}\t{}\n", pack(hk))).unwrap_or_default();
        let mut text = hotkey("summon", self.summon) + &hotkey("capture", self.capture);
        if self.take_back {
            text.push_str("take_back\n");
        }
        for id in &self.plugins {
            text.push_str(&format!("plugin\t{id}\n"));
        }
        if self.starts > 0 {
            text.push_str(&format!("starts\t{}\n", self.starts));
        }
        text
    }
}

fn read(dir: &Path) -> Option<Choices> {
    let path = dir.join(FILE);
    if std::fs::metadata(&path).ok()?.len() > MAX_BYTES {
        log(&format!("setup: {FILE} is not the installer's; left alone"));
        return None;
    }
    match std::fs::read(&path) {
        Ok(bytes) => Some(Choices::parse(&String::from_utf8_lossy(&bytes))),
        Err(e) => {
            log(&format!("setup: {FILE} could not be read ({e})"));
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

fn write(dir: &Path, c: &Choices) {
    if let Err(e) = save(dir, c) {
        log(&format!("setup: {FILE} could not be updated ({e})"));
    }
}

/// The hotkeys the person chose, saved, and in `settings` and `prefs` as this start uses them. Before the hotkeys are
/// registered and screenshot.json is read.
pub(super) fn take_hotkeys(store: &Store, history: Hotkey, settings: &mut Settings, prefs: &mut Prefs) {
    let Some(mut c) = read(store.dir()) else { return };
    if c.summon.is_none() && c.capture.is_none() && !c.take_back {
        return;
    }
    if let Some(hotkey) = c.summon.take().filter(|hk| *hk != history) {
        let next = Settings { hotkey, ..settings.clone() };
        if store.save(Value::Launcher(next.clone())).is_ok() {
            *settings = next;
        }
    }
    if std::mem::take(&mut c.take_back) {
        let next = Prefs { take_back_summon: true, ..prefs.clone() };
        if store.save(Value::Preferences(next.clone())).is_ok() {
            *prefs = next;
        }
    }
    if let Some(hk) = c.capture.take() {
        shot_settings::choose_capture(store, hk);
    }
    log("setup: the hotkeys chosen in the installer are taken over");
    write(store.dir(), &c);
}

/// The plug-ins the person chose and does not have yet.
pub(super) fn plugins(dir: &Path) -> Vec<String> {
    read(dir).map(|c| c.plugins).unwrap_or_default()
}

/// What came of a plug-in that could not be had.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Left {
    /// It is tried again at the next start; `told` when an earlier start said so.
    Waits { told: bool },
    GivenUp,
}

/// The plug-ins of the installer were gone through; `failed` could not be had.
pub(super) fn settled(dir: &Path, failed: &[String]) -> Left {
    let starts = read(dir).map_or(0, |c| c.starts).saturating_add(1);
    let left = if starts < STARTS { failed.to_vec() } else { Vec::new() };
    let gone = left.is_empty();
    write(dir, &Choices { plugins: left, starts, ..Choices::default() });
    if gone { Left::GivenUp } else { Left::Waits { told: starts > 1 } }
}

/// The combinations in force, as the settings files say; one that is not set is `None`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Keys {
    pub(super) summon: Option<Hotkey>,
    /// While another program takes Windows' screenshots, and while FinalTools does.
    pub(super) capture: Option<Hotkey>,
    pub(super) capture_default: Option<Hotkey>,
    pub(super) take_back: bool,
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
    }
}

/// `finaltools.exe --setup-keys <file>`: the combinations in force, for the installer to check whether they are free.
/// Reads the settings and writes `out`, nothing else; no window, no log, no running copy is asked.
///
/// One line each: `summon`, `capture` (while another program takes Windows' screenshots) and `capture_default` (while
/// FinalTools does), with the combination as a number and as text; one that is not set is left out. `take_back` when it
/// is on.
pub fn setup_keys(dir: &Path, out: &Path) -> std::io::Result<()> {
    let keys = keys(dir);
    let mut text = String::new();
    for (name, hk) in [("summon", keys.summon), ("capture", keys.capture), ("capture_default", keys.capture_default)] {
        if let Some(hk) = hk {
            text.push_str(&format!("{name}\t{}\t{}\n", pack(hk), crate::hotkeys::text(hk)));
        }
    }
    if keys.take_back {
        text.push_str("take_back\n");
    }
    std::fs::write(out, text)
}

#[cfg(test)]
mod tests {
    use super::*;

    const K: Hotkey = Hotkey { ctrl: true, alt: true, shift: false, win: false, virtual_key: 0x20 };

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
        assert_eq!(c, Choices { summon: Some(K), capture: None, take_back: true, plugins: vec!["tinyimg".into()], starts: 0 });
        assert_eq!(Choices::parse("summon\tx\nsummon\n"), Choices::default());
    }

    #[test]
    fn chosen_hotkeys_are_saved_once_and_the_plugins_stay() {
        let dir = folder("hotkeys");
        std::fs::write(dir.join(FILE), format!("summon\t{0}\ncapture\t{0}\ntake_back\nplugin\ttinyimg\n", pack(K))).unwrap();
        let (mut settings, mut prefs) = (Settings::default(), Prefs::default());
        {
            let store = Store::open(&dir).unwrap();
            take_hotkeys(&store, Hotkey::DEFAULT, &mut settings, &mut prefs);
        }
        assert!(settings.hotkey == K && prefs.take_back_summon);
        assert_eq!(shot_settings::capture_of(&dir, false), Some(K));
        let out = dir.join("keys.txt");
        setup_keys(&dir, &out).unwrap();
        let name = crate::hotkeys::text(K);
        let n = pack(K);
        assert_eq!(std::fs::read_to_string(&out).unwrap(), format!("summon\t{n}\t{name}\ncapture\t{n}\t{name}\ncapture_default\t{n}\t{name}\ntake_back\n"));
        assert_eq!(read(&dir), Some(Choices { plugins: vec!["tinyimg".into()], ..Choices::default() }));

        // A combination the history has is not taken.
        std::fs::write(dir.join(FILE), format!("summon\t{}\n", pack(K))).unwrap();
        let mut other = Settings::default();
        let store = Store::open(&dir).unwrap();
        take_hotkeys(&store, K, &mut other, &mut prefs);
        assert_eq!(other, Settings::default());
        assert!(!dir.join(FILE).exists());
        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_plugin_that_cannot_be_had_is_tried_at_a_few_starts() {
        let dir = folder("starts");
        std::fs::write(dir.join(FILE), "plugin\ttinyimg\nplugin\timagegen\n").unwrap();
        assert_eq!(plugins(&dir), ["tinyimg", "imagegen"]);
        let failed = ["imagegen".to_string()];
        assert_eq!(settled(&dir, &failed), Left::Waits { told: false });
        assert_eq!(plugins(&dir), ["imagegen"]);
        for _ in 2..STARTS {
            assert_eq!(settled(&dir, &failed), Left::Waits { told: true });
        }
        assert_eq!(settled(&dir, &failed), Left::GivenUp);
        assert!(!dir.join(FILE).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
