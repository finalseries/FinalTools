//! Plug-ins in the input window (08-plugins, pull request 2): the plug-in rows a typed keyword brings up, the open
//! plug-in's panel, and what passes between the panel and the plug-in.
//!
//! A plug-in is a process of its own ([`native`], `docs/08-plugins/native.md`), looked after by a thread of its own here
//! ([`Running`]; "the session" below is what stands there for the plug-in). This module carries out its [`Action`]s (a tree
//! to draw, a picture, a notice, a file to read or write, a folder to show, a close) and hands it the person's input, the
//! panel's events and the files dropped on the panel. The installed plug-ins come from the data folder's `plugins/<id>/`
//! ([`Installed`]); the test builds add the mock ([`mock`]).
//!
//! **Rows.** Keywords, names, ids and bilingual terms can find a plug-in. Exact matches select the
//! first row. A first-word match passes the rest to the plug-in, while a whole-name match consumes the line.
//! At most [`MAX_ROWS`] show, and the session gives them its lines ([`rows_shown`]). A name of 我的扩展, such as `插件` or
//! `extension`, lists every plug-in instead, scrolling where they are many ([`Plugins::rows_for`]). The rows and the
//! session's picks make one column for the arrow keys ([`move_selection`]).
//!
//! **Panel.** While a panel is open the input box is the plug-in's (the chip shows the plug-in's name, every change
//! of the text is sent as `Input`), the session is left as it was, and Esc or Backspace on an empty box closes the
//! panel; nothing but the person, the plug-in or the store closes it (a hide keeps it). Closing tells the plug-in
//! (`Close`) when it is idle and stops it ([`Stop`]) when it is at work, and a plug-in that does not finish its
//! `Close` in [`CLOSE_GRACE`] is stopped then: its process ends, and everything it started. A plug-in that ran out of time,
//! ended by itself or did not start leaves its panel up to say so until the person closes it; any other fault stops it and
//! closes the panel, as the design says. The panel's events are checked against the tree on screen before
//! they are handed on ([`event_fits`]).
//!
//! **No panel.** A plug-in kept in the background, or with windows of its own, runs with no panel open ([`background`]): the
//! same process has one panel after the other, or none.
//!
//! **Threads.** The plug-in's own thread starts its process and speaks with it; files are read, written and decoded, and
//! folders shown, on the plug-ins' I/O thread, and HTTP requests go out on their HTTP threads, [`MAX_REQUESTS`] side by side (through
//! the update module's WinHTTP, no redirect followed), within limits per panel; a closed panel's requests are
//! cancelled. What a plug-in asks to keep ([`kept`]) is written on its own thread. They wake the window's
//! thread, which takes the results ([`Plugins::poll`]). Nothing here blocks the window's thread on a plug-in, except the
//! store before it changes one ([`Plugins::withdraw`]): its process has to be gone, which takes a moment.
//!
//! **Installed plug-ins** are read at the start and again after `app::plugins_changed` ([`Plugins::rescan`], on a
//! thread of its own): the rows follow, and an open panel whose plug-in was removed or switched off closes with the
//! plug-in stopped.
//!
//! **Writes** go next to the dropped file the plug-in names (`beside`), or into the person's Downloads folder; never
//! over a file that is there (a name taken gets ` (1)`, ` (2)`...), and each carries the mark of the web
//! (`Zone.Identifier`, `ZoneId=3`); a file that cannot carry it is removed and the write answered `failed`.
//!
//! Plug-ins PR 3: the store, wired into the app. The formats and the file steps are `ft_plugin_store`'s; this module
//! keeps the state (the index last fetched, the installed plug-ins, `plugins.json`), runs the network steps on a
//! short-lived thread through the update module's WinHTTP and CNG adapters, and answers the two pages' hooks and the
//! 常规 page's switch. After the update, the second code of the launcher that reaches a network, and it reaches the
//! plug-in repository's releases alone ([`ft_plugin_store::RELEASES`]; a test build may be pointed at a loopback
//! server of the test's own).
//!
//! When it connects: only when the store page is opened, 刷新 or 检查扩展更新 is pressed, or 安装 or 更新 is pressed
//! (立即更新 in the input window among them), and only while 允许连接扩展商店 is on. A development build (03's gate, as the update module places it) and a build
//! without the public key never connect and say so. Nothing is fetched on a clock. Leaving the 插件 pages stops an
//! index fetch under way; turning 允许连接扩展商店 off stops any step under way, the index or a package. Either way no
//! request (and no further hop of a redirect) is sent after the stop, and what the step brought is dropped: nothing
//! is installed from a download stopped by the switch. Every request goes through
//! [`http::get_guarded`]: a redirect is followed only to GitHub's hosts over `https` ([`index::may_redirect_to`]),
//! at most [`index::MAX_REDIRECTS`] of them, each hop checked before it is requested.
//!
//! What is believed: an index whose signature verifies with the release key over the bytes as served, and a
//! package whose size and SHA-256 are the index's and whose manifest says what the index said. Anything else is
//! refused with a line on the page and nothing on disk.

use ft_common::lang::{self, sentences, Lang, Text};
use ft_common::{tr, trf};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::atomic::{fence, AtomicBool, Ordering};
use std::sync::{Arc, Condvar, LazyLock, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use ft_common::concepts::{plugin_phrases, plugin_synonyms};
use ft_common::han::simplify;
use ft_common::matcher::{Form, Matcher, Tier};
use ft_common::name::IndexedName;
use ft_common::text::Query;
use ft_plugin_core::url;
use ft_plugin_core::version::Version;
use ft_plugin_store::front::Front;
use ft_plugin_store::index::{self, Entry, Index};
use ft_plugin_store::install::{self, Found, Fs, Removed, StdFs};
use ft_plugin_store::package::{self, Package};
use ft_plugin_store::page::Image;
use ft_plugin_store::record::{self, Record};
use ft_plugin_store::text;
use ft_update_core::key::PUBLIC_KEY;
use ft_update_core::policy::{self, Place};
use ft_update_win::http::{self, FetchError, Response};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

use super::hosted::Window as Hosted;
use crate::account::Lent;
use crate::centre as settings;
use crate::centre::general::StoreSwitches;
use crate::centre::plugins::{BrokenNow, Cut, GettingNow, IndexNow, InstalledNow, LastStep, PluginsAct, PluginsNow};
use crate::composio::Apps;
use crate::util::log;

use std::borrow::Cow;
use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, AtomicUsize};
use std::sync::mpsc;

use ft_launcher_core::catalog::EntryKey;
pub(super) use ft_launcher_core::session::plugin_key as pin_key;
use ft_launcher_core::session::{Extension, PIN_PLACE, PLUGIN_PREFIX};
use ft_plugin_core::manifest::{AccountUse, App, Plugin};
use ft_plugin_core::process::AskFrom;
use ft_plugin_core::settings::Value;
use ft_plugin_core::strip::Act;
use ft_plugin_core::moving::{Frames, Moving};
use ft_plugin_core::protocol::{AccountState, AppState, FileId, FileOutcome, Header, HttpOutcome, Level, Method, PassOutcome, PictureId, RequestId, SaveOutcome, ToolOutcome, WriteOutcome, MAX_GAUGES};
use ft_plugin_core::ui::{self as pui, Kind, Node, TextStyle, Tree};
use ft_plugin_core::url::Url;
use ft_plugin_core::wire::{HEADER, MAX_JSON, MAX_PAYLOAD};
use ft_plugin_host::{Action, Dropped, Limits};
use ft_ui::gauge::Gauge;
use ft_ui::input_window::{Face, Line as SceneLine, Marked};
use ft_ui::strip::Shown;
use ft_ui::picture::Picture;
use ft_ui::plugin_panel::{self, Notice, PanelEvent, PanelScene};

mod amount;
pub(super) mod answers;
pub(super) mod auto;
mod background;
pub(in crate::app) mod farewell;
mod getting;
mod handed;
mod kept;
#[cfg(any(test, feature = "desktop-tests"))]
pub mod mock;
mod native;
mod own;
mod preview;
mod together;
pub(super) mod watch;

use ft_common::health::{self, Did};
use watch::News;

pub(super) use background::Asked;
pub(super) use preview::{Previewer, Shows};
pub(super) use kept::folder_of;
use kept::Keeper;
use native::Native;
pub use native::{Fault, Stop};

/// A plug-in as its loop runs it: a process ([`native`]), or the mock of the test builds. Each call returns what the
/// program is to do, or the fault that stopped the plug-in. A process answers later: while it is [`Running::at_work`]
/// nothing more is told, and [`Running::more`] gives what comes.
pub trait Running: Send {
    /// A panel opens in a plug-in that runs, or the person chose one with windows of its own again.
    fn open(&mut self, _answer: Option<u32>, _record: Option<ft_plugin_host::Record>) -> Result<Vec<Action>, Fault> {
        Ok(Vec::new())
    }
    /// The panel closed, and the plug-in goes on.
    fn leave(&mut self) -> Result<Vec<Action>, Fault> {
        Ok(Vec::new())
    }
    fn input(&mut self, text: &str) -> Result<Vec<Action>, Fault>;
    /// What it has to say to `text`, with no panel open: the number [`Action::Answer`] comes with, or none where it is not asked.
    fn ask(&mut self, _text: &str, _from: AskFrom) -> Result<(Option<u32>, Vec<Action>), Fault> {
        Ok((None, Vec::new()))
    }
    fn event(&mut self, event: pui::Event) -> Result<Vec<Action>, Fault>;
    fn drop_files(&mut self, zone: &str, files: Vec<Dropped>) -> Result<Vec<Action>, Fault>;
    fn file_read(&mut self, request: RequestId, outcome: FileOutcome, bytes: Vec<u8>) -> Result<Vec<Action>, Fault>;
    fn written(&mut self, request: RequestId, outcome: Result<PathBuf, WriteOutcome>) -> Result<Vec<Action>, Fault>;
    fn http(&mut self, request: RequestId, outcome: HttpOutcome, body: Vec<u8>) -> Result<Vec<Action>, Fault>;
    fn saved(&mut self, request: RequestId, outcome: SaveOutcome) -> Result<Vec<Action>, Fault>;
    /// The input window came up with its gauges or its strip.
    fn shown(&mut self) -> Result<Vec<Action>, Fault> {
        Ok(Vec::new())
    }
    /// The person did this on its strip.
    fn strip(&mut self, _act: Act) -> Result<Vec<Action>, Fault> {
        Ok(Vec::new())
    }
    fn theme(&mut self, _dark: bool) -> Result<Vec<Action>, Fault> {
        Ok(Vec::new())
    }
    /// The interface is in this language from now on.
    fn language(&mut self, _language: Lang) -> Result<Vec<Action>, Fault> {
        Ok(Vec::new())
    }
    /// This file is to be seen beside the results; none: nothing is any more.
    fn preview(&mut self, _file: Option<preview::File>) -> Result<Vec<Action>, Fault> {
        Ok(Vec::new())
    }
    /// Whether it is kept running from now on, for one that may be.
    fn stays(&mut self, _on: bool) -> Result<Vec<Action>, Fault> {
        Ok(Vec::new())
    }
    /// How the service stands that the plug-in is an app of.
    fn app(&mut self, _app: AppState) -> Result<Vec<Action>, Fault> {
        Ok(Vec::new())
    }
    fn tool_done(&mut self, _request: RequestId, _outcome: ToolOutcome, _result: Vec<u8>) -> Result<Vec<Action>, Fault> {
        Ok(Vec::new())
    }
    /// How the person's account stands for a plug-in that uses it.
    fn account(&mut self, _account: AccountState) -> Result<Vec<Action>, Fault> {
        Ok(Vec::new())
    }
    fn passed(&mut self, _request: RequestId, _outcome: PassOutcome, _pass: Vec<u8>) -> Result<Vec<Action>, Fault> {
        Ok(Vec::new())
    }
    /// The panel closed: the last call. The plug-in is over once it is not at work with it any more.
    fn close(&mut self) -> Result<Vec<Action>, Fault>;
    /// The person looks at its settings: which time, with the record kept for it ([`own`]).
    fn open_settings(&mut self, _session: u32, _record: Option<ft_plugin_host::Record>) -> Result<Vec<Action>, Fault> {
        Ok(Vec::new())
    }
    /// They set a row of them.
    fn set(&mut self, _id: &str, _value: Value) -> Result<Vec<Action>, Fault> {
        Ok(Vec::new())
    }
    /// They look at them no more.
    fn close_settings(&mut self) -> Result<Vec<Action>, Fault> {
        Ok(Vec::new())
    }
    /// Whether it is not done with what it was told last.
    fn at_work(&self) -> bool {
        false
    }
    /// What the plug-in did since, asked for or not: after its wake ([`Start::wake`]), and at [`Running::due`].
    fn more(&mut self) -> Result<Vec<Action>, Fault> {
        Ok(Vec::new())
    }
    /// When to ask for [`Running::more`] though no wake came.
    fn due(&self) -> Option<Instant> {
        None
    }
    /// The bytes of a picture the plug-in sent.
    fn picture(&self, id: PictureId) -> Option<Vec<u8>>;
    /// A file dropped on the panel, by the number the plug-in knows it by.
    fn file(&self, id: FileId) -> Option<Dropped>;
    /// The window, if it is one of the plug-in's own that can stand in the panel.
    fn own(&self, _window: u64) -> Option<Hosted> {
        None
    }
    /// The window, if it is one of the plug-in's own or of a program it started.
    fn preview_window(&self, _window: u64) -> Option<Hosted> {
        None
    }
}

/// What a plug-in is started with, on its own thread.
pub struct Start<'a> {
    /// The one the window keeps.
    pub stop: Stop,
    /// Whether it is opened as well. Otherwise it only runs: nobody has asked for it yet.
    pub open: bool,
    /// Where its record is.
    pub keeper: Option<&'a mut Keeper>,
    /// Told when there is [`Running::more`].
    pub wake: Wake,
    pub dark: bool,
    /// How the service stands that it is an app of; none for one that is no app.
    pub app: Option<AppState>,
    /// How the person's account stands for it; none for one that does not use it.
    pub account: Option<AccountState>,
    /// Whether it is kept running, for one that may be; none for any other.
    pub stays: Option<bool>,
    /// The plug-in's earlier openings that may still run: it shares its folder with them, so it waits for them.
    pub before: Vec<Stop>,
}

/// Starts a plug-in, on the plug-in's own thread (a file is looked at there, never on the window's): the running plug-in
/// and what came of its `Open` until then.
pub type Opener = Box<dyn FnOnce(Start) -> Result<(Box<dyn Running>, Vec<Action>), Fault> + Send>;

/// The plug-ins there are to run. `Send`: a rescan reads them on a thread of its own ([`Plugins::rescan`]).
pub trait Runtime: Send {
    /// The plug-ins, in the order their rows show.
    fn plugins(&self) -> &[Plugin];
    /// The icon's encoded bytes (PNG) for the plug-in with this id, if it has one.
    fn icon(&self, id: &str) -> Option<Vec<u8>>;
    /// How to start the plug-in with this id, or none when there is no such plug-in.
    fn opener(&self, id: &str) -> Option<Opener>;
    /// Where the plug-in with this id has its record kept, for one panel of its own; none when nothing is kept for it.
    fn keeper(&self, _id: &str) -> Option<Keeper> {
        None
    }
    /// The mark of the installation that the plug-in with this id is ([`install::read_mark`]).
    fn mark(&self, _id: &str) -> Option<String> {
        None
    }
    /// Whether the store put the installation that the plug-in with this id is there.
    fn listed(&self, _id: &str) -> bool {
        false
    }
}

/// The longest the list of the plug-ins switched off may be: as long as a `plugin.json` may be (design.md, section 2).
const MAX_MANIFEST: u64 = 64 << 10;
/// The widest or tallest icon a gauge may have, in pixels.
const MAX_GAUGE_SIDE: u32 = 256;
/// And the picture of a strip, which is drawn 52 units wide.
const MAX_STRIP_SIDE: u32 = 1_024;
/// The longest icon read for a row.
const MAX_ICON: u64 = 1 << 20;
/// The list of the plug-ins the person switched off, in the data folder's `plugins/` folder: one id a line.
pub const DISABLED_FILE: &str = "disabled.txt";

/// The plug-ins installed in the data folder, as the store finds them (`ft_plugin_store::install::scan`, so a folder
/// the 插件 pages show as one that does not load is no row here): `plugins/<id>/plugin.json` beside its program, each
/// manifest read and checked, its id the folder's name, its program there; allowed to run ([`Found::may_run`]); not on
/// the list of the ones switched off ([`LastRead`]); with the keywords the person chose on the 我的扩展 page
/// (`plugins.json`) when they belong to this installation. Read at the start and on each rescan.
pub struct Installed {
    limits: Limits,
    plugins: Vec<Plugin>,
    /// The folder of each, as it was when it was let through.
    found: Vec<Found>,
    /// The ids of those the store put there.
    listed: BTreeSet<String>,
    data_dir: PathBuf,
}

/// `plugins.json` as the store wrote it; none when it cannot be read.
fn settings_in(data_dir: &Path) -> Option<Record> {
    install::read_record(&StdFs, &data_dir.join(record::FILE)).ok()?.ok()
}

/// Whether `f` may run by those settings; without them nothing may, since only they say what the store put there and
/// what the person allowed.
fn may_run(f: &Found, settings: Option<&Record>) -> bool {
    settings.is_some_and(|r| f.may_run(r))
}

/// The program `exe`, held: while this is open nobody writes to it, deletes it or renames a folder it is in.
fn hold(exe: &Path) -> std::io::Result<std::fs::File> {
    use std::os::windows::fs::OpenOptionsExt;
    std::fs::OpenOptions::new().read(true).share_mode(windows::Win32::Storage::FileSystem::FILE_SHARE_READ.0).open(exe)
}

/// Whether plug-in `was.id` is still the one that was let through, by its manifest and its marks, and may still run. The
/// list may be old by the time a row is opened, and a folder put there by hand may have been replaced since, by one the
/// person allowed nothing.
fn still_let_through(data_dir: &Path, was: &Found) -> bool {
    let now = install::look(&StdFs, &install::folder(data_dir), &was.id);
    now.as_ref() == Some(was) && may_run(was, settings_in(data_dir).as_ref())
}

impl Installed {
    /// The plug-ins in the data folder, the list of the ones switched off read for the first time (the tests).
    #[cfg(test)]
    pub fn scan(data_dir: &Path, limits: Limits) -> Installed {
        Installed::scan_with(data_dir, limits, &LastRead::default())
    }

    /// The plug-ins in the data folder, the list of the ones switched off and the settings read again through `last`,
    /// which keeps what was read last when this read fails.
    pub fn scan_with(data_dir: &Path, limits: Limits, last: &LastRead) -> Installed {
        let root = install::folder(data_dir);
        let off = last.switched_off(&root);
        let record = last.settings(data_dir);
        let listed = match install::scan_disk(&root) {
            Ok(listed) => listed,
            Err(e) => {
                if e.kind() != std::io::ErrorKind::NotFound {
                    log(&format!("plugins: {} could not be read ({e}); no plug-in loaded", root.display()));
                }
                Vec::new()
            }
        };
        let mut found: Vec<(Plugin, Found)> = Vec::new();
        for f in listed {
            match f.plugin.clone() {
                Err(why) => log(&format!("plugins: {}: {why}; not loaded", f.id)),
                Ok(p) if off.contains(&p.id) => log(&format!("plugins: {}: switched off", f.id)),
                Ok(_) if !may_run(&f, record.as_ref()) => log(&format!("plugins: {}: not from the store and not allowed yet; not loaded", f.id)),
                Ok(mut p) => {
                    if let Some(k) = record.as_ref().and_then(|r| chosen_keywords(r, &f.id, f.mark.as_deref())) {
                        p.keywords = k;
                    }
                    // What the person said of it, from here on: it is kept running, or it is one like any other.
                    p.background = record.as_ref().is_some_and(|r| r.in_background(&p, f.mark.as_deref()));
                    let shows = record.as_ref().is_some_and(|r| r.in_input_row(&f.id, f.mark.as_deref()));
                    (p.gauges, p.strip) = (p.gauges && shows, p.strip && shows);
                    found.push((p, f));
                }
            }
        }
        found.sort_by(|a, b| a.0.id.cmp(&b.0.id));
        let listed = found.iter().filter(|(_, f)| record.as_ref().is_some_and(|r| f.from_store(r))).map(|(_, f)| f.id.clone()).collect();
        let mut installed = Installed { limits, plugins: Vec::new(), found: Vec::new(), listed, data_dir: data_dir.to_path_buf() };
        (installed.plugins, installed.found) = found.into_iter().unzip();
        installed
    }

    fn of(&self, id: &str) -> Option<(&Plugin, &Found)> {
        // scan_with sorts the pairs by id before unzipping them. Keep the first match on ties.
        let i = self.plugins.partition_point(|p| p.id.as_str() < id);
        self.plugins.get(i).filter(|p| p.id == id).zip(self.found.get(i))
    }

    fn folder(&self, id: &str) -> PathBuf {
        install::plugin_dir(&install::folder(&self.data_dir), id)
    }
}

/// What the program of plug-in `id` is called, as its folder says it.
pub fn program_of(data_dir: &Path, id: &str) -> Option<String> {
    Some(install::look(&StdFs, &install::folder(data_dir), id)?.plugin.ok()?.entry)
}

/// The keywords the person chose for plug-in `id` on the 我的扩展 page, when its settings belong to the installation
/// on disk (they name its mark, `install`) and pass the store's check of keywords again; none when they are the
/// manifest's or another installation's, or do not pass.
fn chosen_keywords(record: &Record, id: &str, mark: Option<&str>) -> Option<Vec<String>> {
    let s = record.settings(id);
    (s.install.is_some() && s.install.as_deref() == mark).then_some(s.keywords).flatten().filter(|k| record::check_keywords(k).is_ok())
}

/// The whole file, when it is a file of at most `max` bytes.
fn read_bounded(path: &Path, max: u64) -> Result<Vec<u8>, String> {
    use std::io::Read;
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let meta = file.metadata().map_err(|e| e.to_string())?;
    if !meta.is_file() {
        return Err("not a file".into());
    }
    if meta.len() > max {
        return Err(format!("larger than {max} bytes"));
    }
    let mut bytes = Vec::new();
    file.take(max + 1).read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    if bytes.len() as u64 > max {
        return Err(format!("larger than {max} bytes"));
    }
    Ok(bytes)
}

/// The ids of the plug-ins switched off: `plugins/disabled.txt`, one id a line (blanks around it and empty lines
/// left out); none when the file is not there. Why not, when it is there and cannot be read or is longer than a
/// manifest may be.
pub fn read_switched_off(plugins_dir: &Path) -> Result<BTreeSet<String>, String> {
    let path = plugins_dir.join(DISABLED_FILE);
    match std::fs::symlink_metadata(&path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(BTreeSet::new()),
        Err(e) => return Err(e.to_string()),
        Ok(_) => {}
    }
    let bytes = read_bounded(&path, MAX_MANIFEST)?;
    Ok(String::from_utf8_lossy(&bytes).lines().map(str::trim).filter(|l| !l.is_empty()).map(str::to_string).collect())
}

/// The list of the plug-ins switched off and `plugins.json` as last read. A read that fails (the file locked while the
/// store writes it, or past its limit) keeps what was read last, with the reason in the log, rather than switching every
/// plug-in on, or taking every row away; before any list was read, that is no plug-in switched off, and before any
/// settings were, none.
#[derive(Default)]
pub struct LastRead {
    off: std::sync::Mutex<BTreeSet<String>>,
    settings: std::sync::Mutex<Option<Record>>,
}

impl LastRead {
    fn settings(&self, data_dir: &Path) -> Option<Record> {
        let mut last = self.settings.lock().unwrap_or_else(|e| e.into_inner());
        match settings_in(data_dir) {
            Some(record) => *last = Some(record),
            None => log(&format!("plugins: {} could not be read; {}", record::FILE, if last.is_some() { "the last one read stays" } else { "no plug-in is started" })),
        }
        last.clone()
    }

    pub fn switched_off(&self, plugins_dir: &Path) -> BTreeSet<String> {
        let mut last = self.off.lock().unwrap_or_else(|e| e.into_inner());
        match read_switched_off(plugins_dir) {
            Ok(off) => *last = off,
            Err(why) => log(&format!("plugins: {DISABLED_FILE} could not be read ({why}); the last list read stays")),
        }
        last.clone()
    }
}

impl Runtime for Installed {
    fn plugins(&self) -> &[Plugin] {
        &self.plugins
    }

    fn icon(&self, id: &str) -> Option<Vec<u8>> {
        let (p, _) = self.of(id)?;
        read_bounded(&self.folder(id).join(p.icon.as_ref()?), MAX_ICON).ok()
    }

    fn mark(&self, id: &str) -> Option<String> {
        self.of(id)?.1.mark.clone()
    }

    fn listed(&self, id: &str) -> bool {
        self.listed.contains(id)
    }

    fn opener(&self, id: &str) -> Option<Opener> {
        let (plugin, was) = self.of(id)?;
        let (exe, was, data_dir, limits) = (self.folder(id).join(&plugin.entry), was.clone(), self.data_dir.clone(), self.limits);
        Some(Box::new(move |start: Start| {
            let failed = |why: &str| Err(Fault::Launch(why.into()));
            if !all_gone(&start.before, CLOSE_GRACE) {
                start.before.iter().for_each(Stop::stop);
                if !all_gone(&start.before, STOP_WITHIN) {
                    return failed("the one opened before has not ended, and works in the same folder");
                }
            }
            // From here until it was started, what is looked at is what is started.
            let held = match hold(&exe) {
                Ok(held) => held,
                Err(e) => return failed(&format!("its program could not be opened: {e}")),
            };
            if !still_let_through(&data_dir, &was) {
                log(&format!("plugin {}: its folder is not the one that was let through; not started, the plug-ins are read again", was.id));
                installed_changed();
                return failed("its folder was replaced since it was read");
            }
            match kept::settle(&data_dir, &was.id) {
                Ok(left) => discard(left.into_iter().collect()),
                Err(e) => return failed(&format!("what a removed installation left is in the way: {e}")),
            }
            let data_dir = kept::folder_of(&data_dir, &was.id);
            // The record first, and with it which installation this is: the program started after it is that one's.
            let mut keeper = start.keeper;
            let record = keeper.as_mut().map(|k| k.load());
            let mut plugin = Native::start(&exe, &data_dir, start.dark, start.stays, limits, start.stop, start.wake)?;
            if keeper.is_some_and(|k| !k.in_place()) {
                return failed("its folder was replaced while it was opened");
            }
            drop(held);
            if let Some(app) = start.app {
                plugin.app(app)?;
            }
            if let Some(account) = start.account {
                plugin.account(account)?;
            }
            let actions = if start.open { plugin.open(None, record)? } else { Vec::new() };
            Ok((Box::new(plugin) as Box<dyn Running>, actions))
        }))
    }

    fn keeper(&self, id: &str) -> Option<Keeper> {
        self.of(id).map(|(p, _)| Keeper::new(&self.data_dir, &p.id))
    }
}

/// Several runtimes' plug-ins as one list, in order (the test builds: the installed ones and the mock). A plug-in id
/// a runtime before has is not listed again.
#[cfg(any(test, feature = "desktop-tests"))]
pub struct Chain {
    plugins: Vec<Plugin>,
    parts: Vec<Box<dyn Runtime>>,
}

#[cfg(any(test, feature = "desktop-tests"))]
impl Chain {
    pub fn new(parts: Vec<Box<dyn Runtime>>) -> Chain {
        let mut plugins: Vec<Plugin> = Vec::new();
        for part in &parts {
            plugins.extend(part.plugins().iter().filter(|p| !plugins.iter().any(|q| q.id == p.id)).cloned().collect::<Vec<_>>());
        }
        Chain { plugins, parts }
    }

    fn part(&self, id: &str) -> Option<&dyn Runtime> {
        self.parts.iter().find(|r| r.plugins().iter().any(|p| p.id == id)).map(|b| &**b)
    }
}

#[cfg(any(test, feature = "desktop-tests"))]
impl Runtime for Chain {
    fn plugins(&self) -> &[Plugin] {
        &self.plugins
    }
    fn icon(&self, id: &str) -> Option<Vec<u8>> {
        self.part(id)?.icon(id)
    }
    fn opener(&self, id: &str) -> Option<Opener> {
        self.part(id)?.opener(id)
    }
    fn keeper(&self, id: &str) -> Option<Keeper> {
        self.part(id)?.keeper(id)
    }
    fn mark(&self, id: &str) -> Option<String> {
        self.part(id)?.mark(id)
    }
    fn listed(&self, id: &str) -> bool {
        self.part(id).is_some_and(|part| part.listed(id))
    }
}

/// What the I/O threads reach of the system: the Downloads folder for writes, Explorer for 打开所在文件夹, and the
/// system's HTTP for a plug-in's requests (answered `None` when the request was cancelled: its panel closed). The
/// tests put their own in.
#[derive(Clone)]
pub struct System {
    pub downloads: Arc<dyn Fn() -> Option<PathBuf> + Send + Sync>,
    pub reveal: Arc<dyn Fn(&Path) + Send + Sync>,
    pub http: Http,
    /// The person's services; without them a plug-in that is an app is told as little as by a host from before them.
    pub services: Option<Services>,
}

/// The person's services, as plug-ins reach them.
#[derive(Clone)]
pub struct Services {
    apps: Apps,
    arriving: Arriving,
}

impl Services {
    /// A tool called for a plug-in; `None` when `cancelled` said so. What it gives is bounded as an HTTP answer is.
    fn call(&self, job: &ToolJob, cancelled: &dyn Fn() -> bool) -> Option<(ToolOutcome, Vec<u8>)> {
        let arrival = Arrival { all: &self.arriving.0, taken: Default::default() };
        let keep = |total: usize| total <= response_limit() && arrival.grow(total as u64, MAX_RECEIVING);
        self.apps.call(&job.app, &job.tool, &job.arguments, &keep, cancelled)
    }
}

/// A tool a plug-in calls, with the text of its arguments.
#[derive(Clone, Debug, PartialEq)]
pub struct ToolJob {
    app: App,
    tool: String,
    arguments: String,
}

/// The system's HTTP: the request and whether it was cancelled, to the answer and its body (`None`: cancelled).
pub type Http = Arc<dyn Fn(&HttpJob, &dyn Fn() -> bool) -> Option<(HttpOutcome, Vec<u8>)> + Send + Sync>;

impl System {
    #[cfg(test)]
    pub fn real() -> System {
        System::with(None)
    }

    pub fn with(apps: Option<Apps>) -> System {
        let agent = ft_update_core::manifest::user_agent(super::update::version());
        let arriving = Arriving::default();
        let services = apps.map(|apps| Services { apps, arriving: arriving.clone() });
        System {
            services,
            downloads: Arc::new(downloads_folder),
            reveal: Arc::new(reveal_in_folder),
            http: Arc::new(move |job: &HttpJob, cancelled: &dyn Fn() -> bool| {
                // The host let only `https` through; anything else is refused here too.
                if !job.target.secure {
                    return Some((HttpOutcome::Refused, Vec::new()));
                }
                // A test build reaches no network (the update's rule 2): nothing is sent.
                if cfg!(feature = "desktop-tests") {
                    log(&format!("plugins: a request to {}: a test build reaches no network; answered unreachable", job.target.host));
                    return Some((HttpOutcome::Unreachable, Vec::new()));
                }
                send_http(job, &agent, &arriving, cancelled)
            }),
        }
    }
}

/// A plug-in's HTTP request as the host let it through: `target` is the address as `ft_plugin_core::url` read it.
#[derive(Clone, Debug)]
pub struct HttpJob {
    pub method: Method,
    pub target: Url,
    pub headers: Vec<Header>,
    pub body: Vec<u8>,
    /// How long the server has for its headers, and for each part of the body.
    pub wait: Duration,
    /// How long the request is held before it is sent ([`held_back`]).
    pub after: Duration,
}

/// The bytes of the answers being received, of every request together: requests run side by side, so what each may
/// keep on its own is no bound on what the program holds. What an answer took is given back when its receiving ends
/// (its plug-in's [`Books`] count it from then).
#[derive(Clone, Default)]
pub struct Arriving(Arc<AtomicU64>);

/// One answer's part of [`Arriving`].
struct Arrival<'a> {
    all: &'a AtomicU64,
    taken: std::cell::Cell<u64>,
}

impl Arrival<'_> {
    /// Takes room until this answer has `total` bytes; `false`, with nothing taken, when all together would pass `max`.
    fn grow(&self, total: u64, max: u64) -> bool {
        let more = total.saturating_sub(self.taken.get());
        let fits = self.all.try_update(Ordering::AcqRel, Ordering::Acquire, |all| (all + more <= max).then_some(all + more)).is_ok();
        if fits {
            self.taken.set(self.taken.get() + more);
        }
        fits
    }
}

impl Drop for Arrival<'_> {
    fn drop(&mut self) {
        self.all.fetch_sub(self.taken.get(), Ordering::AcqRel);
    }
}

/// The longest response body a plug-in is handed: the payload the host's [`Limits`] give a frame (the session turns
/// a longer one into `too_large` too), so a longer body is not even kept.
fn response_limit() -> usize {
    Limits::default().frame_bytes.saturating_sub(HEADER + MAX_JSON).min(MAX_PAYLOAD)
}

/// The request through the update module's WinHTTP ([`ft_update_win::http::plugin_request`]: no redirect followed,
/// no cookie, no sign-in), answered as the protocol says: the status, headers and body whatever the status;
/// `too_large` past the body's limit, its own or that of all `arriving` together; `unreachable` for no connection, no
/// name, a TLS failure or a timeout. `None` when `cancelled` said so on the way. The address is not logged (its query
/// may hold a key), only its host.
pub fn send_http(job: &HttpJob, user_agent: &str, arriving: &Arriving, cancelled: &dyn Fn() -> bool) -> Option<(HttpOutcome, Vec<u8>)> {
    use ft_update_win::http::{plugin_request, FetchError};
    let arrival = Arrival { all: &arriving.0, taken: Default::default() };
    let keep = |total: usize| total <= response_limit() && arrival.grow(total as u64, MAX_RECEIVING);
    match plugin_request(&job.target, job.method, &job.headers, &job.body, user_agent, job.wait, &keep, cancelled) {
        Ok(r) => Some((HttpOutcome::Response { status: r.status, headers: r.headers }, r.body)),
        Err(FetchError::Cancelled) => None,
        Err(FetchError::TooLarge) => Some((HttpOutcome::TooLarge, Vec::new())),
        Err(FetchError::Url) => Some((HttpOutcome::Refused, Vec::new())),
        Err(e) => {
            log(&format!("plugins: a request to {} did not get an answer ({e:?})", job.target.host));
            Some((HttpOutcome::Unreachable, Vec::new()))
        }
    }
}

/// The person's Downloads folder (the known folder `FOLDERID_Downloads`).
fn downloads_folder() -> Option<PathBuf> {
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{FOLDERID_Downloads, SHGetKnownFolderPath, KF_FLAG_DEFAULT};
    // SAFETY: the returned string is the shell's, read once and freed with the COM allocator.
    unsafe {
        let p = SHGetKnownFolderPath(&FOLDERID_Downloads, KF_FLAG_DEFAULT, None).ok()?;
        let path = p.to_string().ok().map(PathBuf::from);
        CoTaskMemFree(Some(p.0 as *const _));
        path
    }
}

/// 打开所在文件夹: the file's folder in Explorer with the file selected (`SHOpenFolderAndSelectItems`); the file
/// itself is never opened. On the I/O thread, which has a COM apartment.
fn reveal_in_folder(path: &Path) {
    use ft_actions_win::System as _;
    // A test build's system shows local folders for real too.
    #[cfg(feature = "desktop-tests")]
    let outcome = ft_actions_win::Recorder::default().select_in_folder(path);
    #[cfg(not(feature = "desktop-tests"))]
    let outcome = ft_actions_win::Shell.select_in_folder(path);
    if !matches!(outcome, ft_actions_win::Outcome::Done) {
        log(&format!("plugins: the folder of a written file could not be shown ({outcome:?})"));
    }
}

/// How long a plug-in told to close may take over its `Close` before it is stopped.
pub const CLOSE_GRACE: Duration = Duration::from_secs(2);
/// What the panel says when its plug-in ran past the host's time for one message.
pub const TIMED_OUT: Text = Text::new("扩展处理超时，已停止", "The extension took too long to respond and was stopped");
/// What the panel says when its plug-in was stopped by the program while the panel stayed.
pub const CANCELLED: Text = Text::new("扩展已停止", "The extension was stopped");
/// What the panel says when its plug-in's program ended on its own.
pub const EXITED: Text = Text::new("扩展意外退出", "The extension quit unexpectedly");
/// What the panel says when its plug-in's program did not start.
pub const NOT_STARTED: Text = Text::new("扩展无法启动", "The extension couldn’t be opened");
/// What the panel shows while its plug-in starts and has sent no tree yet.
const STARTING: Text = Text::new("正在打开扩展…", "Opening extension…");

/// A dropped picture file larger than this is not decoded for a `picture` component (it can still be read by the
/// plug-in).
const MAX_PICTURE_FILE: u64 = 64 << 20;
/// The second line of a plug-in's row, before the keyword.
const ROW_PREFIX: Text = Text::new("扩展 · ", "Extension · ");
/// The most plug-in rows the result area shows above the session's lines.
pub const MAX_ROWS: usize = 3;
/// The bytes of files being read for the open plug-in at once: a read that would go past it is answered `failed`
/// at once instead of waiting. One file as large as a frame's payload may be on its way.
const MAX_READING: u64 = MAX_PAYLOAD as u64;
/// Reads on their way at once, whatever their sizes.
const MAX_READS: usize = 16;
/// HTTP requests on their way at once for the open plug-in, each on a loop of its own ([`Plugins::submit_http`]), and
/// the bytes of their bodies together: a request past either is answered `unreachable` at once instead of waiting.
const MAX_REQUESTS: usize = 8;
const MAX_SENDING: u64 = MAX_PAYLOAD as u64;
/// The bytes the open plug-in's pictures may hold, decoded or being decoded (a picture being decoded counts as the
/// largest a decode gives, plus the encoded bytes it waits with). A picture the plug-in sends past it is not
/// shown; a dropped file past it waits until pictures go.
const MAX_PICTURE_BYTES: u64 = 64 << 20;
/// Dropped files being decoded at once; the others the tree shows wait for these.
const MAX_DECODING: usize = 4;
/// What a picture being decoded counts for until it is done: the largest a decode gives.
const DECODE_RESERVE: u64 = (ft_ui::picture::MAX_SIDE as u64) * (ft_ui::picture::MAX_SIDE as u64) * 4;
/// The most a picture the plug-in sends may take to decode (its width × height × 4, as its header says): one past it
/// is not decoded at all.
const MAX_SENT_DECODE: u64 = ft_ui::picture::SENT_BYTES;
/// HTTP answers handed to the plug-in's thread and not yet taken by its session, their bodies together: an answer
/// past it is told `too_large` and its body let go.
const MAX_RECEIVING: u64 = MAX_PAYLOAD as u64;
/// Writes on their way at once, and their bytes together: a write past either is answered `failed` at once.
const MAX_WRITES: usize = 16;
const MAX_WRITING: u64 = MAX_PAYLOAD as u64;
/// The most bytes the host holds for one plug-in at any time, of everything its [`Books`] count: files read and not
/// yet taken, requests' bodies, answers not yet taken, writes, pictures. Less than the limits above together: any one
/// of them may be used up to its own limit, not all at once. A piece past it is refused as one past its own limit is.
const MAX_HELD: u64 = 2 * MAX_PAYLOAD as u64;
/// A drop's paths looked at, and files handed on, at most.
const MAX_LOOKED: usize = 4096;
const MAX_DROPPED: usize = 256;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum MatchOn {
    Keyword,
    /// An amount of a unit the plug-in is for: the whole line is its input. It comes before a name, which may be the unit's.
    Amount,
    Name,
    Alias,
    /// None of its own terms: the text asks for all of them ([`asks_for_all`]).
    All,
    /// Nor here: it has something to say to the text that came along, or was typed ([`answers`]).
    Answer,
}

/// A plug-in's row for the typed text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Match {
    /// Into [`Runtime::plugins`].
    pub index: usize,
    pub on: MatchOn,
    /// Only a match on the first word leaves input for the plug-in, and an amount.
    pub pass_rest: bool,
    /// Keyword or alternate lookup term for the second line.
    pub keyword: String,
    /// An exact literal match selects the row.
    pub exact: bool,
    /// All that was typed, [`BEGINS_FROM`] characters or more, literally begins a keyword or the name (or the match is
    /// exact). It selects the row too, unless the session's first pick is a settled one ([`Plugins::selected`]).
    pub begins: bool,
    /// Character offsets in the matched name or second-line term.
    pub marks: Vec<u32>,
}

/// The characters it takes for a beginning to select a plug-in's row: one says too little about what is meant.
const BEGINS_FROM: usize = 2;

/// The question marks, half and full width. As a plug-in's keyword one needs no space after it, and Ctrl+Enter asks the
/// plug-in that has one ([`asked`]).
const ASK_MARKS: [char; 2] = ['?', '\u{FF1F}'];

fn has_mark(p: &Plugin, mark: char) -> bool {
    p.keywords.iter().any(|k| k.chars().eq([mark]))
}

/// The plug-in Ctrl+Enter gives the typed text: the first that has a question mark as a keyword.
fn asked(plugins: &[Plugin]) -> impl Iterator<Item = usize> + '_ {
    plugins.iter().enumerate().filter(|(_, p)| ASK_MARKS.iter().any(|m| has_mark(p, *m))).map(|(i, _)| i)
}

/// The first word of the text and what follows it. A question mark the text begins with is a word of its own when a
/// plug-in has it as a keyword, unless the whole word is one, as `?img` may be.
fn split_word<'a>(plugins: &[Plugin], text: &'a str) -> (&'a str, &'a str) {
    let text = text.trim_start();
    let end = text.find(char::is_whitespace).unwrap_or(text.len());
    let plain = |s: &str| simplify(s).to_lowercase();
    let is_keyword = |word: String| plugins.iter().flat_map(|p| &p.keywords).any(|k| plain(k) == word);
    let mark = text.chars().next().filter(|c| ASK_MARKS.contains(c) && plugins.iter().any(|p| has_mark(p, *c)));
    let end = mark.filter(|_| !is_keyword(plain(&text[..end]))).map_or(end, char::len_utf8);
    (&text[..end], text[end..].trim_start())
}

/// Keep the best match per plug-in: an exact one, then one the text begins ([`Match::begins`]), then the others. In each
/// group a keyword comes before a name, whichever plug-in was installed first ([`MatchOn`]'s order), then the closer
/// match. Only ties keep declaration order within a plug-in and installation order across plug-ins.
pub fn matches(plugins: &[Plugin], text: &str) -> Vec<Match> {
    let (word, rest) = split_word(plugins, text);
    let Some(first) = Query::parse(&simplify(word)) else { return Vec::new() };
    let whole = (!rest.is_empty()).then(|| Query::parse(&simplify(text.trim()))).flatten();
    let mut matcher = Matcher::new();
    let infer_first = first.chars.len() >= 2 || !first.key.is_ascii();
    let said = text.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
    let mut found = Vec::new();
    for (index, p) in plugins.iter().enumerate() {
        let mut best = None;
        let mut consider = |on: MatchOn, candidate: &str, query: &Query, pass_rest: bool| {
            let Some(m) = matcher.match_name(query, &IndexedName::new(&simplify(candidate))) else { return };
            let exact = m.tier == Tier::Exact && m.form == Form::Literal;
            // A keyword is only compared with the first word, so with more behind it that is not all that was typed.
            let all_typed = rest.is_empty() || !pass_rest;
            let begins = exact
                || on != MatchOn::Alias && all_typed && query.chars.len() >= BEGINS_FROM && m.tier <= Tier::Prefix && m.form == Form::Literal;
            let rank = (!exact, !begins, on, m.tier, m.jumps, m.start, m.alt);
            if best.as_ref().is_none_or(|(prev, _)| rank < *prev) {
                let keyword = if on == MatchOn::Name { p.keywords.first().unwrap_or(&p.id).clone() } else { candidate.to_owned() };
                best = Some((rank, Match { index, on, pass_rest, keyword, exact, begins, marks: m.highlights }));
            }
        };
        let terms = if infer_first || whole.is_some() { plugin_synonyms(&p.id, &p.name, &p.keywords, &p.description) } else { Vec::new() };
        let phrases = plugin_phrases(&terms);
        let phrase = phrases.iter().find(|phrase| **phrase == said).and_then(|phrase| Some((phrase, Query::parse(&said)?)));
        if let Some((phrase, q)) = &phrase {
            consider(MatchOn::Alias, phrase, q, false);
        }
        // Of a phrase that is all that was typed no word is left for the plug-in, though the first may be its keyword.
        for kw in p.keywords.iter().filter(|_| phrase.is_none()) {
            consider(MatchOn::Keyword, kw, &first, true);
        }
        // Its name in the other language finds it as well, and is not the one that is shown.
        let shown = name_of(p);
        let other = Some(&p.name).filter(|name| *name != shown).or_else(|| p.en.as_ref().map(|en| &en.name).filter(|name| *name != shown));
        consider(MatchOn::Name, shown, whole.as_ref().unwrap_or(&first), rest.is_empty());
        if let Some(other) = other {
            consider(MatchOn::Alias, other, whole.as_ref().unwrap_or(&first), rest.is_empty());
        }
        consider(MatchOn::Alias, &p.id, &first, true);
        if infer_first || whole.is_some() {
            if let Some(q) = &whole {
                for term in phrases.iter().chain(&terms) {
                    consider(MatchOn::Alias, term, q, false);
                }
            }
            if infer_first {
                for term in terms {
                    consider(MatchOn::Alias, term, &first, true);
                }
            }
        }
        if let Some(unit) = amount::unit(&p.amounts, text) {
            let marks = (0..unit.chars().count() as u32).collect();
            let rank = (false, false, MatchOn::Amount, Tier::Exact, 0, 0, 0);
            if best.as_ref().is_none_or(|(prev, _)| rank < *prev) {
                best = Some((rank, Match { index, on: MatchOn::Amount, pass_rest: true, keyword: unit.to_owned(), exact: true, begins: true, marks }));
            }
        }
        if let Some(hit) = best {
            found.push(hit);
        }
    }
    found.sort_by_key(|(rank, m)| (*rank, m.index));
    found.into_iter().map(|(_, m)| m).collect()
}

/// The name of a plug-in in the language in use.
pub(super) fn name_of(p: &Plugin) -> &str {
    p.name_in(lang::current().tag())
}

/// Whether the text is a name of 我的扩展, as it is written or in full pinyin: the rows are all the plug-ins then.
fn asks_for_all(text: &str) -> bool {
    static NAMES: LazyLock<Vec<IndexedName>> = LazyLock::new(|| ft_actions_core::registry::Named::MyPlugins.row().names.iter().map(|n| IndexedName::new(n)).collect());
    Query::parse(text).is_some_and(|q| NAMES.iter().any(|n| n.folded == q.trimmed || spelt_out(&q.chars, n)))
}

/// Whether `typed` is the pinyin of the whole name, down to the last letter.
fn spelt_out(typed: &[char], name: &IndexedName) -> bool {
    let mut at = vec![0];
    for c in name.chars.iter() {
        let Some(r) = c.readings() else { return false };
        at = at.iter().flat_map(|&i: &usize| r.syllables.iter().filter(move |s| s.chars().eq(typed[i..].iter().copied().take(s.len()))).map(move |s| i + s.len())).collect();
    }
    at.contains(&typed.len())
}

/// All of them for such a text: first those with that very keyword or name, then the others in their own order.
fn all_of(plugins: &[Plugin], text: &str) -> Vec<Match> {
    let one_word = text.split_whitespace().nth(1).is_none();
    let mut found = matches(plugins, text);
    found.retain(|m| m.exact && (one_word || !m.pass_rest));
    for (index, p) in plugins.iter().enumerate() {
        if !found.iter().any(|m| m.index == index) {
            let keyword = p.keywords.first().unwrap_or(&p.id).clone();
            found.push(Match { index, on: MatchOn::All, pass_rest: false, keyword, exact: false, begins: true, marks: Vec::new() });
        }
    }
    found
}

/// What the place of plug-in `id` is kept as until it is here.
pub(super) fn place_key(id: &str) -> EntryKey {
    EntryKey::new(format!("{PIN_PLACE}{id}"))
}

/// A piece of a puzzle, for one without an icon.
const PLUGIN_GLYPH: char = '\u{EA86}';
/// What a press on the empty place among the pins says.
pub(super) const HOW_TO_PIN: Text = Text::new("在应用、动作或扩展上按右键，选「固定」，它就会出现在这里。", "To keep an app, action, or extension here, right-click it and choose Pin.");

/// A picture that is part of the program, from its file in `assets/`.
macro_rules! icon {
    ($text:expr) => {{
        const TEXT: &[u8] = $text;
        static PNG: [u8; crate::base64::decoded_len(TEXT)] = crate::base64::decode(TEXT);
        thread_local!(static ICON: Option<Picture> = Picture::from_encoded(&PNG));
        ICON.with(Clone::clone)
    }};
}

/// Composio's own icon, as its site has it for a home screen.
pub fn composio_icon() -> Option<Picture> {
    icon!(include_bytes!("../../../../assets/plugins/composio-180.png.b64"))
}

/// The icon of a plug-in a first install pins, until its own is here.
fn first_icon(id: &str) -> Option<Picture> {
    match id {
        "volume" => icon!(include_bytes!("../../../../assets/plugins/volume-72.png.b64")),
        "display" => icon!(include_bytes!("../../../../assets/plugins/display-72.png.b64")),
        "localsend" => icon!(include_bytes!("../../../../assets/plugins/localsend-72.png.b64")),
        _ => None,
    }
}

/// The plug-in a pin stands for, if it is one's.
pub fn id_of(key: &EntryKey) -> Option<&str> {
    key.as_str().strip_prefix(PLUGIN_PREFIX)
}

/// The plug-in rows for the typed text, as the window shows them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rows {
    /// The first one shown; only a list of all the plug-ins scrolls.
    pub top: usize,
    pub shown: usize,
    /// How many the arrow keys reach.
    pub reach: usize,
    /// They come after this many of the session's lines, which are what a sum comes to (03's REQ-349).
    pub under: usize,
}

impl Rows {
    pub fn scroll(self) -> bool {
        self.reach > self.shown
    }

    /// How many of the session's lines are drawn over them, where its first one in sight is `top`.
    pub fn over(self, top: usize) -> usize {
        if self.shown > 0 { self.under.saturating_sub(top) } else { 0 }
    }

    /// The row drawn on result line `line`, if one is.
    pub fn row_at(self, line: usize, top: usize) -> Option<usize> {
        line.checked_sub(self.over(top)).filter(|k| *k < self.shown).map(|k| self.top + k)
    }

    /// The session's line drawn there, if no row is.
    pub fn own_at(self, line: usize, top: usize) -> Option<usize> {
        if line < self.over(top) {
            return Some(top + line);
        }
        line.checked_sub(self.over(top) + self.shown).map(|k| top + self.over(top) + k)
    }

    /// The result line that row `row` is drawn on.
    pub fn line_of(self, row: usize, top: usize) -> usize {
        self.over(top) + row.saturating_sub(self.top)
    }

    /// The result line that the session's line `own` is drawn on.
    pub fn line_of_own(self, own: usize, top: usize) -> usize {
        let k = own.saturating_sub(top);
        if k < self.over(top) { k } else { k + self.shown }
    }
}

/// How many plug-in rows show above the session's lines when `found` match and the placement has `max_lines`: at
/// most [`MAX_ROWS`], and always a line left for the session's own.
pub fn rows_shown(found: usize, max_lines: usize) -> usize {
    found.min(MAX_ROWS).min(max_lines.saturating_sub(1))
}

/// What the typed text gives the plug-in as its first input when its row is opened: what follows the keyword.
pub fn rest_of(plugins: &[Plugin], text: &str) -> String {
    split_word(plugins, text).1.to_string()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arrow {
    Up,
    Down,
}

/// What an arrow key does when plug-in rows stand above the session's picks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Move {
    /// The plug-in rows' selection becomes this (`None`: the session's own selection shows again), and the session
    /// is not told the key.
    Select(Option<usize>),
    /// The session takes the key; the plug-in rows stay unselected.
    Session,
    /// The session takes the key (it wraps its selection round), then the plug-in rows' selection becomes this.
    SessionThen(Option<usize>),
}

/// One column of `rows` plug-in rows over the session's `picks` picks: the arrow keys walk it round and round.
/// `selected` is the plug-in rows' selection (`None`: the session's shows); while it is `Some`, the session's
/// selection is its first pick, which is where every way into the rows leaves it.
pub fn move_selection(arrow: Arrow, selected: Option<usize>, rows: usize, picks: usize, session_selected: Option<usize>) -> Move {
    if rows == 0 {
        return Move::Session;
    }
    match (arrow, selected) {
        (Arrow::Down, Some(i)) if i + 1 < rows => Move::Select(Some(i + 1)),
        (Arrow::Down, Some(_)) if picks > 0 => Move::Select(None),
        (Arrow::Down, Some(_)) => Move::Select(Some(0)),
        (Arrow::Up, Some(i)) if i > 0 => Move::Select(Some(i - 1)),
        (Arrow::Up, Some(_)) if picks > 0 => Move::SessionThen(None),
        (Arrow::Up, Some(_)) => Move::Select(Some(rows - 1)),
        (Arrow::Down, None) if picks == 0 || session_selected == Some(picks - 1) => Move::SessionThen(Some(0)),
        (Arrow::Down, None) => Move::Session,
        (Arrow::Up, None) if picks == 0 || session_selected == Some(0) => Move::Select(Some(rows - 1)),
        (Arrow::Up, None) => Move::Session,
    }
}

/// The same where the rows come after the session's first pick.
pub fn move_selection_under(arrow: Arrow, selected: Option<usize>, rows: usize, picks: usize, session_selected: Option<usize>) -> Move {
    if rows == 0 || picks == 0 {
        return move_selection(arrow, selected, rows, picks, session_selected);
    }
    match (arrow, selected, session_selected) {
        (Arrow::Down, Some(i), _) if i + 1 < rows => Move::Select(Some(i + 1)),
        (Arrow::Down, Some(_), _) => Move::SessionThen(None),
        (Arrow::Up, Some(i), _) => Move::Select(i.checked_sub(1)),
        (Arrow::Down, None, Some(0)) => Move::Select(Some(0)),
        (Arrow::Up, None, Some(0)) if picks == 1 => Move::Select(Some(rows - 1)),
        (Arrow::Up, None, Some(1)) => Move::SessionThen(Some(rows - 1)),
        (_, None, _) => Move::Session,
    }
}

/// Whether `call` need not be handed on, since what waits behind it says all it says: a text before a text, a file to be seen
/// before another or none, and a slider's number before a newer one of the same slider with nothing but numbers between them.
fn gives_way(call: &Call, waiting: &VecDeque<Call>) -> bool {
    fn slider(call: &Call) -> Option<&str> {
        match call {
            Call::Event { event: pui::Event::Slid { id, .. }, .. } => Some(id),
            _ => None,
        }
    }
    match (call, slider(call)) {
        (Call::Input(_), _) => matches!(waiting.front(), Some(Call::Input(_))),
        (Call::Shown, _) => waiting.iter().any(|c| matches!(c, Call::Shown)),
        (Call::Preview(_) | Call::PreviewOver, _) => waiting.iter().any(|c| matches!(c, Call::Preview(_) | Call::PreviewOver)),
        (_, Some(id)) => waiting.iter().map_while(slider).any(|newer| newer == id),
        _ => false,
    }
}

/// Whether a component's event still fits the tree on screen: the component is there, of the kind that tells such
/// an event, enabled, and the row and the row button it names are its own. An event queued behind a tree that
/// changed is not handed on when it no longer fits.
pub fn event_fits(tree: &Tree, event: &pui::Event) -> bool {
    match event {
        pui::Event::Clicked { id } => matches!(tree.find(id).map(|n| &n.kind), Some(Kind::Button { enabled: true, .. })) || tree.leads_back(id),
        pui::Event::Changed { id, value } | pui::Event::Submitted { id, value } => tree.takes_value(id, value),
        pui::Event::Switched { id, .. } => tree.switches(id),
        pui::Event::Acted { id, action } => tree.acts(id, action),
        pui::Event::LinkClicked { id, link } => tree.links_to(id, link),
        pui::Event::Slid { id, value, .. } => tree.slides_to(id, *value),
        pui::Event::Chosen { id, option } => tree.offers(id, option),
        pui::Event::TileClicked { id, tile } => tree.has_tile(id, tile),
        pui::Event::SpotClicked { id, spot } => tree.has_spot(id, spot),
        pui::Event::SliceClicked { id, slice } => tree.has_slice(id, slice),
        pui::Event::RowClicked { list, row } => tree.is_card(list, row) || list_row(tree, list, row).is_some(),
        pui::Event::RowButton { list, row, button } => tree.card_has(list, row, button) || list_row(tree, list, row).is_some_and(|r| r.buttons.iter().any(|b| &b.id == button)),
        // Drops are numbered by the host and checked when they come in ([`Plugins::panel_event`]).
        pui::Event::Dropped { id, .. } => matches!(tree.find(id).map(|n| &n.kind), Some(Kind::DropZone { .. })),
        pui::Event::Entered { .. } => true,
        pui::Event::Key { .. } => tree.is_window(),
    }
}

fn list_row<'a>(tree: &'a Tree, list: &str, row: &str) -> Option<&'a pui::ListRow> {
    match tree.find(list).map(|n| &n.kind) {
        Some(Kind::List { rows }) => rows.iter().find(|r| r.id == row),
        _ => None,
    }
}

/// What a queued piece of work belongs to: the session's generation when it was made, and the number of the tree it
/// was made against (the plug-in's thread numbers the session's trees from 1; 0 before the first). Every event, drop,
/// read, decode, write, request and 打开所在文件夹 carries one; before it is handed on or carried out it is checked
/// against the latest generation (and an event against the latest tree), and dropped, with what it held let go, when
/// it no longer belongs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Stamp {
    gen: u64,
    tree: u64,
    /// [`Open::typed`] then.
    typed: u64,
}

/// Told from the plug-ins' threads after each result, so the window's thread takes it ([`Plugins::poll`]); and from a
/// plug-in's process, so that its loop looks ([`Start::wake`]).
type Wake = Arc<dyn Fn() + Send + Sync>;

/// The files of a drop, looked at on the plug-ins' I/O thread, never the window's (a network drive or thousands of
/// files would hold it up): the paths the zone's `accept` does not take by name, those that are gone and folders are
/// left out first, and only then, when the zone takes one file, the first of the rest is kept; at most
/// [`MAX_DROPPED`] files, from the first [`MAX_LOOKED`] paths. Each with its name and size.
fn dropped_files(paths: &[PathBuf], accept: &[String], multiple: bool) -> Vec<Dropped> {
    let mut out = Vec::new();
    for path in paths.iter().take(MAX_LOOKED) {
        if !plugin_panel::takes(accept, path) {
            continue;
        }
        let Ok(meta) = std::fs::metadata(path) else { continue };
        if !meta.is_file() {
            continue;
        }
        let Some(name) = path.file_name().map(|n| n.to_string_lossy().into_owned()) else { continue };
        out.push(Dropped { path: path.clone(), name, size: meta.len() });
        if !multiple || out.len() >= MAX_DROPPED {
            break;
        }
    }
    out
}

/// What the host holds for a plug-in, by kind ([`Books`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hold {
    /// A file read, from when it is asked for until the session took its bytes; counted by the file's size when it
    /// was dropped.
    Read,
    /// A request's body, from when the session asked until the request is done.
    Send,
    /// A request's answer, from when the request is done until the session took it.
    Receive,
    /// A file to write, from when the session asked until it is written.
    Write,
    /// A picture: being decoded (its bytes and what decoding takes), or decoded and kept.
    Picture,
}

const HOLDS: usize = 5;

/// What one session's [`Books`] count: the pieces and the bytes of each kind.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Counts {
    n: [usize; HOLDS],
    bytes: [u64; HOLDS],
}

impl Counts {
    fn n(&self, kind: Hold) -> usize {
        self.n[kind as usize]
    }

    fn bytes(&self, kind: Hold) -> u64 {
        self.bytes[kind as usize]
    }

    fn total(&self) -> u64 {
        self.bytes.iter().sum()
    }

    /// Whether `bytes` more of `kind` stay within its limits and within [`MAX_HELD`] for the whole plug-in.
    fn fits(&self, kind: Hold, bytes: u64) -> bool {
        if self.total() + bytes > MAX_HELD {
            return false;
        }
        let b = self.bytes(kind) + bytes;
        match kind {
            Hold::Read => self.n(Hold::Read) < MAX_READS && b <= MAX_READING,
            // A request's place is held until the session took its answer.
            // One for a tool is one like the others.
            Hold::Send => self.n(Hold::Send) + self.n(Hold::Receive) < MAX_REQUESTS && b <= MAX_SENDING,
            Hold::Receive => b <= MAX_RECEIVING,
            Hold::Write => self.n(Hold::Write) < MAX_WRITES && b <= MAX_WRITING,
            Hold::Picture => b <= MAX_PICTURE_BYTES,
        }
    }

    fn add(&mut self, kind: Hold, bytes: u64) {
        self.n[kind as usize] += 1;
        self.bytes[kind as usize] += bytes;
    }

    /// A count that would go below nothing is a fault of the books (the tests catch it); it stops at nothing.
    fn remove(&mut self, kind: Hold, bytes: u64) {
        let k = kind as usize;
        debug_assert!(self.n[k] > 0 && bytes <= self.bytes[k], "a count would go below nothing: {kind:?} {} - {bytes}", self.bytes[k]);
        self.n[k] = self.n[k].saturating_sub(1);
        self.bytes[k] = self.bytes[k].saturating_sub(bytes);
    }
}

/// The books of one session, shared by every thread its data passes through: the plug-in's (which counts what the
/// session asks for before it is handed on), the window's, and the I/O and HTTP threads'. What is counted is held by
/// the data itself ([`Held`]), so the count goes with the data from thread to thread with no moment uncounted, and is
/// let go wherever the data goes: taken by the session, written, decoded into a picture, or dropped (a job not
/// carried out, a result of an ended generation, a call to a plug-in that stopped).
#[derive(Debug, Default)]
struct Books(std::sync::Mutex<Counts>);

impl Books {
    #[cfg(test)]
    fn counts(&self) -> Counts {
        *self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Counts `bytes` of `kind` if they fit; `None` when they do not.
    fn take(self: &Arc<Books>, kind: Hold, bytes: u64) -> Option<Held> {
        let mut c = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if !c.fits(kind, bytes) {
            return None;
        }
        c.add(kind, bytes);
        Some(Held { books: Some(self.clone()), kind, bytes })
    }
}

/// A piece of a session's [`Books`], held by the data it counts: let go when it is dropped.
struct Held {
    books: Option<Arc<Books>>,
    kind: Hold,
    bytes: u64,
}

impl Held {
    /// A request is done: its body's count becomes its answer's, in one step of the books (never a moment with
    /// neither). The answer's `bytes` if they fit what may wait for the session, else none: `false` then, and the
    /// answer is told `too_large` (it still holds its request's place until the session took it).
    fn into_answer(mut self, bytes: u64) -> (Held, bool) {
        let books = self.books.take().expect("a held count has its books");
        let mut c = books.0.lock().unwrap_or_else(|e| e.into_inner());
        c.remove(self.kind, self.bytes);
        let fits = c.fits(Hold::Receive, bytes);
        let kept = if fits { bytes } else { 0 };
        c.add(Hold::Receive, kept);
        drop(c);
        (Held { books: Some(books), kind: Hold::Receive, bytes: kept }, fits)
    }

    /// Holds `bytes` from now, no more than before: a decode's count becomes the picture it gave.
    fn shrink(&mut self, bytes: u64) {
        let Some(books) = self.books.as_ref() else { return };
        let bytes = bytes.min(self.bytes);
        let mut c = books.0.lock().unwrap_or_else(|e| e.into_inner());
        c.bytes[self.kind as usize] -= self.bytes - bytes;
        self.bytes = bytes;
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        if let Some(books) = self.books.take() {
            books.0.lock().unwrap_or_else(|e| e.into_inner()).remove(self.kind, self.bytes);
        }
    }
}

impl std::fmt::Debug for Held {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Held({:?}, {})", self.kind, self.bytes)
    }
}

/// What the window hands the plug-in's thread, in order. A component's event and a drop carry the number of the tree
/// on screen when they were made, and [`Open::typed`] then; a read's and a request's answer carry their count, let go once the session took
/// them.
#[derive(Debug)]
enum Call {
    Input(String),
    /// Question `ticket` of the window's ([`answers`]), which is not one of the panel's calls: its answer is [`Back::Answered`].
    Ask { ticket: u64, text: String, from: AskFrom },
    Event { event: pui::Event, tree: u64, typed: u64 },
    Drop { zone: String, files: Vec<Dropped>, tree: u64, typed: u64 },
    FileRead { request: RequestId, outcome: FileOutcome, bytes: Vec<u8>, held: Option<Held> },
    Written { request: RequestId, outcome: Result<PathBuf, WriteOutcome> },
    Http { request: RequestId, outcome: HttpOutcome, body: Vec<u8>, held: Option<Held> },
    Saved { request: RequestId, outcome: SaveOutcome },
    Tool { request: RequestId, outcome: ToolOutcome, result: Vec<u8>, held: Option<Held> },
    Theme(bool),
    Language(Lang),
    /// Whether the plug-in, which may be, is kept running from now on; and which of its askings this answers, with those before.
    Stays { on: bool, asked: u64 },
    /// The input window came up with its gauges or its strip.
    Shown,
    /// The person did this on its strip.
    Strip(Act),
    /// This file is to be seen beside the results, with a panel open or not ([`preview`]).
    Preview(preview::File),
    /// None is any more.
    PreviewOver,
    /// How one of the person's services stands may have changed.
    Services,
    /// How the person's account stands for this plug-in now.
    Account(AccountState),
    /// With what a pass was got with, if the site was asked for one.
    Pass { request: RequestId, outcome: PassOutcome, pass: Vec<u8>, leave: Option<settings::AccountLeave> },
    /// Panel `gen` opens in the process that runs, or the plug-in, which has windows of its own, was chosen again; from its answer
    /// of this number, if from one.
    Open { gen: u64, books: Arc<Books>, answer: Option<u32> },
    /// The panel closed, and the process goes on.
    Leave,
    /// The person looks at the plug-in's settings, with a panel open or not ([`own`]).
    OwnOpen { session: u32 },
    /// They set a row of them.
    Set { id: String, value: Value },
    /// They look at them no more.
    OwnClose,
    /// The panel closed, if there was one, and the process is to end.
    Close,
    /// Not the plug-in's to hear: it did something ([`Start::wake`]).
    Look,
    /// Nor this: the window took what the loop sent last.
    Taken,
    /// Nor this: the window took the notice of a plug-in with no panel ([`Back::Said`]).
    Heard,
}

/// An action of the session's as the window's thread takes it: what the session alone knows (a dropped file's path,
/// a picture's bytes) put in, and counted, on the plug-in's thread before it is handed on. One past the limits holds
/// no data on its way: its bytes are let go there, and the window answers it at once.
enum Step {
    /// The tree, its number, the dropped files its pictures name, and the plug-in's window it is, if it is one.
    Ui { tree: Tree, number: u64, files: Vec<(FileId, PathBuf, u64)>, own: Option<Hosted> },
    /// A file to read with its count (`size` is what it was dropped with), or the answer it gets at once.
    Read { request: RequestId, path: PathBuf, size: u64, held: Result<Held, FileOutcome> },
    /// A file to write with its bytes and their count, or `None`: answered `failed` at once.
    Write { request: RequestId, name: String, write: Option<(Vec<u8>, Held)>, beside: Option<PathBuf> },
    /// A request with its body's count, or `None`: answered `unreachable` at once.
    Http { request: RequestId, job: Option<(HttpJob, Held)> },
    /// A tool to call with its arguments' count, or `None`: answered `unreachable` at once.
    Tool { request: RequestId, job: Option<(ToolJob, Held)> },
    /// 应用, at the plug-in's service.
    Connect,
    /// A pass for the use of the person's account; `ask`: they may be asked for it now.
    Pass { request: RequestId, ask: bool },
    /// The account's sign-in, in the browser.
    SignIn,
    /// The input window to the front.
    Front,
    /// The record was saved, or not: carried out on the plug-in's thread already, to be answered.
    Saved { request: RequestId, outcome: SaveOutcome },
    /// A picture sent, counted by its bytes and what its header says decoding takes (width × height × 4).
    Picture { picture: PictureId, bytes: Vec<u8>, held: Held },
    Reveal { path: PathBuf },
    /// This is for the window the person came from; [`Open::typed`] when they asked for it.
    Paste { text: String, typed: u64 },
    Notify { text: String, level: Level },
    Close,
}

/// The latest tree the session gave, and its number.
#[derive(Default)]
struct Latest {
    number: u64,
    tree: Option<Tree>,
    /// [`Open::typed`] at the last thing the person did that the plug-in was handed.
    typed: u64,
}

/// The session's actions with what the window needs put in, each piece of data counted in `books` before it leaves
/// the plug-in's thread. A tree is numbered and kept as the latest; a picture sent more than once in one batch goes
/// once, with its last bytes (the session keeps only those), so one decode is started for it, not one per copy. A
/// record is saved here (`save`), before anything else the plug-in is told.
fn steps(running: &dyn Running, actions: Vec<Action>, latest: &mut Latest, books: &Arc<Books>, id: &str, app: Option<&App>, save: &dyn Fn(&[u8]) -> SaveOutcome) -> Vec<Step> {
    let mut pictures: Vec<PictureId> = Vec::new();
    actions
        .into_iter()
        .filter_map(|a| match a {
            Action::Ui(mut tree) => {
                let mut own = None;
                if let Kind::Window { window, .. } = tree.root.kind {
                    own = running.own(window);
                    if own.is_none() {
                        log(&format!("plugin {id}: names a window for its panel that is none of its own; not shown"));
                        tree.root.kind = Kind::Unknown;
                    }
                }
                let mut files = Vec::new();
                collect_pictures(&tree.root, &mut |k| {
                    if let pui::Picture::File { file } = k {
                        if !files.iter().any(|(f, _, _)| *f == file) {
                            if let Some(d) = running.file(file) {
                                files.push((file, d.path, d.size));
                            }
                        }
                    }
                });
                latest.number += 1;
                latest.tree = Some(tree.clone());
                Some(Step::Ui { tree, number: latest.number, files, own })
            }
            Action::Read { request, file, path } => {
                let size = running.file(file).map_or(0, |d| d.size);
                let held = if size > MAX_PAYLOAD as u64 {
                    Err(FileOutcome::TooLarge { size })
                } else {
                    books.take(Hold::Read, size).ok_or_else(|| {
                        log(&format!("plugin {id}: a read past the host's limit of reads on their way; answered failed"));
                        FileOutcome::Failed
                    })
                };
                Some(Step::Read { request, path, size, held })
            }
            Action::Write { request, name, bytes, beside } => {
                let write = books.take(Hold::Write, bytes.len() as u64).map(|h| (bytes, h));
                if write.is_none() {
                    log(&format!("plugin {id}: a write past the host's limit of writes on their way; answered failed"));
                }
                Some(Step::Write { request, name, write, beside })
            }
            Action::Save { request, bytes } => Some(Step::Saved { request, outcome: save(&bytes) }),
            Action::Http { request, method, target, headers, body, wait, after, .. } => {
                let job = books.take(Hold::Send, body.len() as u64).map(|h| (HttpJob { method, target, headers, body, wait, after }, h));
                if job.is_none() {
                    log(&format!("plugin {id}: a request past the host's limit of requests on their way; answered unreachable"));
                }
                Some(Step::Http { request, job })
            }
            Action::Picture(picture) if pictures.contains(&picture) => None,
            Action::Picture(picture) => {
                pictures.push(picture);
                let bytes = running.picture(picture)?;
                // Only the header is read here; bytes that are no picture of the kinds it may send are not shown.
                let Some((w, h)) = Picture::sent_size(&bytes) else {
                    log(&format!("plugin {id}: picture {} is not a picture it may send; not shown", picture.0));
                    return None;
                };
                let decode = u64::from(w) * u64::from(h) * 4;
                let held = (decode <= MAX_SENT_DECODE).then(|| books.take(Hold::Picture, bytes.len() as u64 + decode)).flatten();
                match held {
                    Some(held) => Some(Step::Picture { picture, bytes, held }),
                    None => {
                        log(&format!("plugin {id}: picture {} is past the host's limit for pictures; not shown", picture.0));
                        None
                    }
                }
            }
            Action::Reveal { path } => Some(Step::Reveal { path }),
            Action::Tool { request, tool, arguments } => {
                // The session let it through for an app alone.
                let app = app?.clone();
                let job = books.take(Hold::Send, arguments.len() as u64).map(|h| (ToolJob { app, tool, arguments }, h));
                if job.is_none() {
                    log(&format!("plugin {id}: a tool past the host's limit of requests on their way; answered unreachable"));
                }
                Some(Step::Tool { request, job })
            }
            Action::Connect => Some(Step::Connect),
            Action::Pass { request, ask } => Some(Step::Pass { request, ask }),
            Action::SignIn => Some(Step::SignIn),
            Action::Front => Some(Step::Front),
            Action::Paste { text } => Some(Step::Paste { text, typed: latest.typed }),
            Action::Notify { text, level } => Some(Step::Notify { text, level }),
            // Taken out before.
            Action::Gauges(_) | Action::Strip(_) | Action::Preview { .. } | Action::Stay { .. } | Action::Opened | Action::Answer { .. } => None,
            // Taken out before, as those.
            Action::Settings { .. } => None,
            // Nobody asked it: that is [`farewell`]'s, whose plug-in has no panel.
            Action::Removal { .. } => None,
            Action::Close => Some(Step::Close),
        })
        .collect()
}

/// The icon of a gauge or the picture of a strip, when it is one a plug-in may send and no larger than there is use for.
fn small_picture(bytes: &[u8], most: u32) -> Option<Picture> {
    Picture::sent_size(bytes).filter(|(w, h)| (*w).max(*h) <= most).and_then(|_| Picture::from_sent(bytes))
}

/// Pictures as a plug-in sent them last, with how they are cut if they move, and as they are drawn. The same again is not made
/// again.
#[derive(Default)]
struct Made(Vec<(Vec<u8>, Option<Frames>, Option<Picture>)>);

impl Made {
    /// As many as this and no more.
    fn keep(&mut self, count: usize) {
        self.0.resize_with(count, Default::default);
    }

    /// The `k`th, of plug-in `id`: one within `most`, or that moves.
    fn picture(&mut self, k: usize, bytes: &[u8], (most, frames): (u32, Option<Frames>), id: &str) -> Option<Picture> {
        let kept = &mut self.0[k];
        if kept.0 != bytes || kept.1 != frames {
            let made = frames.map_or_else(|| small_picture(bytes, most), |f| Picture::moving(bytes, f));
            if let (None, Some(f)) = (&made, frames.filter(|_| !bytes.is_empty())) {
                log(&format!("plugin {id}: a moving picture is not shown: {:?} pixels, to be {} frames", Picture::sent_size(bytes), f.count));
            }
            *kept = (bytes.to_vec(), frames, made);
        }
        kept.2.clone()
    }

    /// All of `payload`, each as long as `lengths` says; those that `moving` names move.
    fn all(&mut self, payload: &[u8], lengths: &[u32], moving: &[Moving], id: &str) -> Vec<Option<Picture>> {
        self.keep(lengths.len());
        let mut rest = payload;
        let mut next = |(k, &len): (usize, &u32)| {
            // The host checked that they are as long as the payload.
            let (part, after) = rest.split_at((len as usize).min(rest.len()));
            rest = after;
            let frames = moving.iter().find(|m| m.pictures().any(|i| i == k)).map(|m| m.frames);
            self.picture(k, part, (MAX_STRIP_SIDE, frames), id)
        };
        lengths.iter().enumerate().map(&mut next).collect()
    }
}

/// What comes back to the window's thread.
enum Back {
    Io(Done),
    /// From a plug-in's thread: `calls` of the window's calls answered (its start counts as one), and what came of
    /// it.
    Plugin { gen: u64, calls: usize, result: Result<Vec<Step>, Fault> },
    /// What came of question `ticket` ([`answers`]).
    Answered { ticket: u64, said: Option<answers::Said> },
    /// How one of the person's services stands may have changed.
    Services,
    /// How the person's account stands may have.
    Account,
    /// Process `run` asked for a pass while it had no panel.
    Wants { run: u64, request: RequestId },
    /// The answer to a pass asked for by panel `gen`, or by process `run`.
    Lent { gen: u64, run: u64, leave: settings::AccountLeave, request: RequestId, outcome: PassOutcome, pass: Vec<u8> },
    /// Process `run` gave a notice while it had no panel to show it in.
    Said { run: u64, text: String },
    /// Process `run` is over ([`background`]): it was told to end, or for this.
    Over { run: u64, fault: Option<Fault> },
    /// Plug-in `id` answered that it is open, as the person asked: its panel, or it with windows of its own.
    Opened { id: String },
    /// The person turned running in the background on or off in process `run`'s own window, the `asked`th time.
    Stay { run: u64, on: bool, asked: u64 },
    /// The wait before process `run`'s plug-in is started again is over.
    Due { run: u64 },
    /// A plug-in used more than it should while it rested.
    Troubles(Vec<watch::Facts>),
    /// Something about the preview is to be looked at.
    Preview(preview::Moment),
    /// The plug-ins read again by rescan number `scan`, with their rows' icons decoded.
    Scanned { scan: u64, runtime: Box<dyn Runtime>, icons: HashMap<String, Option<Picture>> },
}

/// The rows' icons, decoded once: a plug-in's icon is a small PNG beside its manifest.
fn icons_of(runtime: &dyn Runtime) -> HashMap<String, Option<Picture>> {
    runtime.plugins().iter().map(|p| (p.id.clone(), runtime.icon(&p.id).and_then(|bytes| Picture::from_sent(&bytes)))).collect()
}

/// What the window and a plug-in's loop both know of its process.
#[derive(Debug, Default)]
struct Status {
    /// The number of the process, for one that may run with no panel ([`background`]); 0 for a panel's.
    run: u64,
    /// It has no panel, but windows of its own.
    alone: bool,
    /// The person may have it kept running, there too.
    may_stay: bool,
    /// It goes on when its panel closes.
    stays: AtomicBool,
    /// It has windows of its own open, as far as the program can tell: it was opened, and has not said since that it is done.
    windows: AtomicBool,
    /// What it shows in the input row from now on, until the window took it: however often it sends, only the newest waits.
    gauges: Mutex<Option<Vec<Gauge>>>,
    /// And over the input window, as it sent it last: nothing there any more is news too.
    strip: Mutex<Option<Option<Shown>>>,
    /// The person looks at its settings: it goes on for them, panel or not.
    edited: AtomicBool,
    /// It was asked something ([`answers`]): it goes on for the next question.
    asked: AtomicBool,
    /// The page of those from now on.
    own: own::Sent,
    /// The preview beside the results.
    preview: preview::Shared,
    /// What it does and uses, for 运行状态.
    watch: watch::Watch,
    /// How many calls it was sent.
    sent: AtomicU64,
    /// How many of them it was done with when it last had nothing to do, and one; 0 while it is at work.
    done: AtomicU64,
}

impl Status {
    fn stays(&self) -> bool {
        self.stays.load(Ordering::Acquire) || self.is_edited() || self.is_previewing() || self.is_asked()
    }

    fn is_previewing(&self) -> bool {
        self.preview.wanted.load(Ordering::Acquire)
    }

    fn is_asked(&self) -> bool {
        self.asked.load(Ordering::Acquire)
    }

    fn is_edited(&self) -> bool {
        self.edited.load(Ordering::Acquire)
    }

    /// Whether it may run with no panel open.
    fn goes_on(&self) -> bool {
        self.alone || self.stays()
    }

    /// Whether it is done with all it was sent. Not from the moment the next call is on its way, taken up or not.
    fn is_idle(&self) -> bool {
        self.done.load(Ordering::Acquire) == self.sent.load(Ordering::Acquire) + 1
    }
}

/// The way to a plug-in's loop, which counts what is sent ([`Status::is_idle`]).
#[derive(Clone)]
struct Calls {
    to: mpsc::Sender<Call>,
    status: Arc<Status>,
}

impl Calls {
    fn send(&self, call: Call) -> Result<(), mpsc::SendError<Call>> {
        self.status.sent.fetch_add(1, Ordering::AcqRel);
        self.to.send(call)
    }
}

/// Counts the plug-in threads alive, for [`Plugins::busy`] and the tests' check that a stopped plug-in's thread ends.
struct Alive(Arc<AtomicUsize>);

impl Drop for Alive {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

/// What a loop of the plug-ins' did with one turn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Turn {
    Did,
    /// Nothing waits for it (only when it does not wait for work).
    Idle,
    Ended,
}

/// Where the plug-ins' loops run (a plug-in's own, the I/O and HTTP threads', a rescan, a close's grace): each on a
/// thread of its own in the program; in the property test, as turns the test takes in an order of its own, so the
/// interleavings of events, trees, stops and answers can be tried one by one.
#[derive(Clone, Default)]
enum Runner {
    #[default]
    Threads,
    #[cfg(test)]
    Steps(Rc<RefCell<Vec<Task>>>),
    /// No thread can be started.
    #[cfg(test)]
    Fails,
}

/// One of the property test's loops, given turns by the test.
#[cfg(test)]
type Task = Box<dyn FnMut() -> Turn>;

impl Runner {
    /// Runs `turn` until it ends: on a thread named `name`, waiting for work (`turn(true)`), or as one of the test's
    /// loops (`turn(false)`). `false` when the thread could not start.
    fn run(&self, name: String, turn: impl FnMut(bool) -> Turn + Send + 'static) -> bool {
        self.run_in(name, false, turn)
    }

    /// [`Runner::run`], the thread in a COM apartment of its own when `com`.
    fn run_in(&self, name: String, com: bool, mut turn: impl FnMut(bool) -> Turn + Send + 'static) -> bool {
        match self {
            Runner::Threads => {
                let thread = move || {
                    let _apartment = com.then(crate::util::Apartment::enter);
                    // Each turn is in one language; the one it starts in may be another than the last one's.
                    while turn(true) != Turn::Ended {
                        ft_common::lang::follow();
                    }
                };
                let started = std::thread::Builder::new().name(name.clone()).spawn(thread);
                if let Err(e) = &started {
                    log(&format!("plugins: the thread {name} could not start ({e})"));
                }
                started.is_ok()
            }
            #[cfg(test)]
            Runner::Steps(tasks) => {
                tasks.borrow_mut().push(Box::new(move || turn(false)));
                true
            }
            #[cfg(test)]
            Runner::Fails => false,
        }
    }
}

/// A plug-in's own loop, on its own thread: starts the plug-in, then hands it the window's calls in order, the next once
/// it is done with the last, and sends back what it did, for a call or unasked. A newer input replaces one still
/// waiting. A component's event or a drop is checked
/// against the latest tree the plug-in gave before it is handed on, whatever tree the window showed when it was
/// made: one that no longer fits (the button it names was disabled since, the row went) is dropped, so the plug-in
/// never gets an event of a tree it has replaced. What a plug-in sends is taken no faster than the window takes it
/// ([`Call::Taken`]): past that its process waits, and so do the window's calls. When the panel is over (a `Close`, the plug-in's own close, a fault,
/// the window gone), its generation stops being the live one at once, before the window hears of it, so nothing
/// queued for it is carried out after; the calls still waiting go, with what they held, and the loop ends once the
/// plug-in did. What the plug-in asks for is counted in its `books` here, before it is handed on.
///
/// One that goes on without a panel ([`Status::goes_on`]) has one panel after the other ([`Call::Open`], [`Call::Leave`]),
/// or none. Without one its notices go to the window ([`Back::Said`]), its saves are carried out and answered here, and
/// any other request is answered at once: nothing came of it.
struct PluginLoop {
    /// The panel's generation; 0 while there is none.
    gen: u64,
    status: Arc<Status>,
    id: String,
    books: Arc<Books>,
    opener: Option<Opener>,
    keeper: Option<Keeper>,
    /// The service it is an app of, and who knows how that stands.
    app: Option<(App, Apps)>,
    /// How the person's account stood for it as this was made; what changes since comes as a call.
    account: Option<AccountState>,
    stop: Stop,
    dark: bool,
    before: Vec<Stop>,
    /// For the plug-in's process; gone with the opener, so that without one the loop ends with the window's end.
    looks: Option<Calls>,
    calls: mpsc::Receiver<Call>,
    /// How many of them came.
    came: u64,
    back: mpsc::Sender<Back>,
    /// What the window is to hear of it as soon as it asks, whatever it took of `back` by then.
    news: Arc<Mutex<Vec<News>>>,
    under_way: Arc<watch::Looks>,
    wake: Wake,
    live: Arc<AtomicU64>,
    /// The newest generation of this plug-in ([`Plugins::newest`]).
    newest: Arc<AtomicU64>,
    /// The newest time its settings were opened, and one ([`Plugins::edited`]).
    edited: Arc<AtomicU64>,
    own: own::OwnLoop,
    running: Option<Box<dyn Running>>,
    latest: Latest,
    waiting: VecDeque<Call>,
    /// Calls handed to the plug-in that it is not done with.
    owed: usize,
    /// The plug-in did something not looked at yet.
    look: bool,
    /// The last turn looked: a call that waits goes next, so that a plug-in that does something all the time is still
    /// told what the window has for it.
    looked: bool,
    /// The window has not taken what was sent last.
    untaken: bool,
    /// Nor the last notice given without a panel.
    unheard: bool,
    /// How often it asked to be kept running, or not to be, and how many of those are answered.
    asked: u64,
    answered: u64,
    /// The question it has not answered yet: its number for the plug-in, and the window's.
    question: Option<(u32, u64)>,
    /// Its last window went before the answer, which decides whether it goes on: until then it counts as up.
    undecided: bool,
    /// The person had it opened, and it is not done with that yet.
    opening: bool,
    /// The panel is over; the plug-in is told to close and ends.
    closing: bool,
    /// What it ended for, for the window.
    fault: Option<Fault>,
    ended: bool,
    /// The pictures of its strip, and those that move around its gauges, two for each.
    strip_pictures: Made,
    around: Made,
    _alive: Alive,
}

impl PluginLoop {
    /// One with windows of its own has no panel, though it was opened as one.
    fn has_panel(&self) -> bool {
        self.gen != 0 && !self.status.alone
    }

    fn turn(&mut self, block: bool) -> Turn {
        if self.ended {
            self.let_go();
            return Turn::Ended;
        }
        if let Some(opener) = self.opener.take() {
            // Closed before it started: it is not started at all.
            if self.stop.is_stopped() || !self.is_live() && !self.goes_on() {
                return self.finish();
            }
            let looks = self.looks.take();
            let wake: Wake = Arc::new(move || {
                let _ = looks.as_ref().map(|l| l.send(Call::Look));
            });
            let app = self.service();
            self.status.watch.starts(&self.stop, self.keeper.as_ref().map(Keeper::works_in));
            let start = Start { stop: self.stop.clone(), open: self.gen != 0, keeper: self.keeper.as_mut(), wake, dark: self.dark, app, account: self.account, stays: self.status.may_stay.then(|| self.status.stays.load(Ordering::Acquire)), before: std::mem::take(&mut self.before) };
            let started = opener(start).map(|(running, actions)| {
                self.running = Some(running);
                // Held until it is in there: whoever takes what came after finds it too.
                let mut news = self.news.lock().unwrap_or_else(PoisonError::into_inner);
                news.extend(self.status.watch.began());
                drop(news);
                actions
            });
            self.opening = self.gen != 0;
            return self.came(1, started);
        }
        if !self.may_look() && !self.may_hand_on() {
            use mpsc::{RecvTimeoutError, TryRecvError};
            let due = self.running.as_ref().filter(|_| self.may_take()).and_then(|r| r.due());
            let idle = self.running.is_some() && !self.closing && !self.at_work() && self.waiting.is_empty();
            if idle {
                let window = self.status.windows.load(Ordering::Acquire);
                let panel = self.has_panel();
                let rests = !panel && !window && !self.status.is_edited() && !self.status.is_previewing() && self.question.is_none();
                let found = self.status.watch.idles(panel, window, rests, &self.under_way);
                self.troubled(found);
            }
            self.status.done.store(if idle { self.came + 1 } else { 0 }, Ordering::Release);
            let got = match due {
                _ if !block => self.calls.try_recv(),
                None => self.calls.recv().map_err(|_| TryRecvError::Disconnected),
                Some(at) => self.calls.recv_timeout(at.saturating_duration_since(Instant::now())).map_err(|e| match e {
                    RecvTimeoutError::Timeout => TryRecvError::Empty,
                    RecvTimeoutError::Disconnected => TryRecvError::Disconnected,
                }),
            };
            if block || got.is_ok() {
                if idle {
                    self.status.preview.begins();
                }
                self.status.done.store(0, Ordering::Release);
            }
            match got {
                Ok(call) => self.sort(call),
                Err(TryRecvError::Empty) => return if block { Turn::Did } else { Turn::Idle },
                Err(TryRecvError::Disconnected) => return self.finish(),
            }
        }
        while let Ok(call) = self.calls.try_recv() {
            self.sort(call);
        }
        if self.may_look() && !(self.looked && self.may_hand_on()) {
            (self.look, self.looked) = (false, true);
            let Some(running) = self.running.as_mut() else { return self.finish() };
            let result = running.more();
            return self.came(0, result);
        }
        // Until then the look before still counts as the last: more to look at may come while the window takes its time.
        if !self.may_hand_on() {
            return Turn::Did;
        }
        self.looked = false;
        let Some(mut call) = self.waiting.pop_front() else { return Turn::Did };
        let mut n = 1;
        while gives_way(&call, &self.waiting) {
            call = self.waiting.pop_front().expect("a newer one waits");
            n += 1;
        }
        let closing = matches!(call, Call::Close);
        let own_closes = matches!(call, Call::OwnClose);
        // Of no panel's calls, which the window counts.
        let n = if matches!(call, Call::Ask { .. }) { 0 } else { n };
        // Stopped before its `Close` began (the store withdrew it during the close's grace): the close is not begun.
        if closing && self.stop.is_stopped() {
            log(&format!("plugin {}: stopped before its close began; not told", self.id));
            return self.finish();
        }
        // The window let go of this generation (closed the panel, the plug-in was removed or stopped): nothing but
        // the end of the panel or the next one's start is handed on any more, and nothing is told back; what the call
        // held goes. A plug-in that goes on still hears what is not the panel's, and one with windows of its own what was
        // typed as it was chosen.
        let hears = self.goes_on() && no_panels(&call) || self.status.alone && matches!(call, Call::Input(_));
        let of_the_panel = !matches!(call, Call::Close | Call::Leave | Call::Open { .. } | Call::OwnOpen { .. } | Call::Set { .. } | Call::OwnClose | Call::Preview(_) | Call::PreviewOver) && !hears;
        if of_the_panel && !self.is_live() {
            return Turn::Did;
        }
        let app = matches!(call, Call::Services | Call::Open { .. }).then(|| self.service()).flatten();
        // What no longer fits is not handed on, and is nothing it does.
        let fits = match &call {
            Call::Event { event, .. } => fits_latest(&self.latest, event),
            Call::Drop { zone, .. } => fits_latest(&self.latest, &pui::Event::Dropped { id: zone.clone(), files: Vec::new() }),
            Call::Services => app.is_some(),
            _ => true,
        };
        let (panel, window) = (self.has_panel(), self.status.windows.load(Ordering::Acquire));
        let found = fits.then(|| self.status.watch.takes(&call, panel, window, &self.under_way)).flatten();
        self.troubled(found);
        let Some(running) = self.running.as_mut() else { return self.finish() };
        // One that is still starting is handed nothing.
        self.status.preview.ready.store(true, Ordering::Release);
        self.status.preview.begins();
        // An answer's count is let go as soon as the plug-in's host took it, before what it asks for in return is
        // counted.
        let mut taken: Option<Held> = None;
        let result = match call {
            Call::Input(text) => running.input(&text),
            Call::Ask { ticket, text, from } => {
                let asked = running.ask(&text, from);
                self.question = asked.as_ref().ok().and_then(|(ask, _)| *ask).map(|ask| (ask, ticket));
                if let Ok((None, _)) = asked {
                    self.answer(ticket, None);
                }
                asked.map(|(_, actions)| actions)
            }
            Call::Event { event, tree, typed } => {
                if fits {
                    self.latest.typed = typed;
                    running.event(event)
                } else {
                    log(&format!("plugin: an event made on tree {tree} no longer fits tree {}; not handed on", self.latest.number));
                    Ok(Vec::new())
                }
            }
            Call::Drop { zone, files, tree, typed } => {
                if fits {
                    self.latest.typed = typed;
                    running.drop_files(&zone, files)
                } else {
                    log(&format!("plugin: a drop made on tree {tree} no longer fits tree {}; not handed on", self.latest.number));
                    Ok(Vec::new())
                }
            }
            Call::FileRead { request, outcome, bytes, held } => {
                taken = held;
                running.file_read(request, outcome, bytes)
            }
            Call::Written { request, outcome } => running.written(request, outcome),
            Call::Http { request, outcome, body, held } => {
                taken = held;
                running.http(request, outcome, body)
            }
            Call::Saved { request, outcome } => running.saved(request, outcome),
            Call::Tool { request, outcome, result, held } => {
                taken = held;
                running.tool_done(request, outcome, result)
            }
            Call::Account(account) => running.account(account),
            Call::Pass { request, outcome, pass, leave } => {
                // Looked at only now: the plug-in may have been at work for long since the site gave it.
                let (outcome, pass) = match leave.and_then(|l| l.ended()) {
                    Some(ended) if matches!(outcome, PassOutcome::Granted { .. }) => (ended, Vec::new()),
                    _ => (outcome, pass),
                };
                running.passed(request, outcome, pass)
            }
            Call::Theme(dark) => running.theme(dark),
            Call::Language(language) => running.language(language),
            Call::Stays { on, asked } => {
                self.answered = self.answered.max(asked);
                running.stays(on)
            }
            Call::Shown => running.shown(),
            Call::Strip(act) => running.strip(act),
            Call::Preview(file) => {
                self.status.preview.hands(Some(file.number));
                running.preview(Some(file))
            }
            Call::PreviewOver => {
                self.status.preview.hands(None);
                running.preview(None)
            }
            Call::Services => app.map_or(Ok(Vec::new()), |app| running.app(app)),
            Call::Open { gen, books, answer } => {
                (self.gen, self.books, self.latest) = (gen, books, Latest::default());
                (self.owed, self.untaken, self.undecided) = (0, false, false);
                self.opening = true;
                self.status.windows.store(self.status.alone, Ordering::Release);
                app.map_or(Ok(Vec::new()), |app| running.app(app)).and_then(|mut actions| {
                    actions.extend(running.open(answer, self.keeper.as_mut().map(|k| k.load()))?);
                    Ok(actions)
                })
            }
            Call::Leave => {
                (self.gen, self.latest) = (0, Latest::default());
                running.leave()
            }
            Call::OwnOpen { session } => {
                self.own.session = Some(session);
                running.open_settings(session, self.keeper.as_mut().map(|k| k.load()))
            }
            Call::Set { id, value } => running.set(&id, value),
            Call::OwnClose => {
                self.own.session = None;
                running.close_settings()
            }
            Call::Close => {
                self.closing = true;
                running.close()
            }
            // Told apart as they came.
            Call::Look | Call::Taken | Call::Heard => Ok(Vec::new()),
        };
        drop(taken);
        let turn = self.came(n, result);
        // Its last window may have gone just as these did: then nothing keeps it. One with a panel is the window's to end.
        let idle = self.status.alone && !self.status.stays() && !self.status.windows.load(Ordering::Acquire);
        if own_closes && idle && !self.closing && !self.ended && !self.close_itself() {
            return self.finish();
        }
        turn
    }

    /// A call as it came: the ones for the loop itself carried out, the others waiting for the plug-in.
    fn sort(&mut self, call: Call) {
        self.came += 1;
        match call {
            Call::Look => self.look = true,
            Call::Taken => self.untaken = false,
            Call::Heard => self.unheard = false,
            // The panel is over: what it held goes.
            _ if self.closing => {}
            // The window takes nothing of it any more.
            Call::Close => {
                self.unheard = false;
                self.waiting.push_back(call);
            }
            call => {
                // The newest question is the one that counts, and none does once a panel opens.
                if matches!(call, Call::Ask { .. } | Call::Open { .. }) {
                    self.waiting.retain(|c| !matches!(c, Call::Ask { .. }));
                }
                self.waiting.push_back(call);
            }
        }
    }

    /// What came of the window's question `ticket`.
    fn answer(&self, ticket: u64, said: Option<answers::Said>) {
        if self.back.send(Back::Answered { ticket, said }).is_ok() {
            (self.wake)();
        }
    }

    /// How the service stands that the plug-in is an app of.
    fn service(&self) -> Option<AppState> {
        self.app.as_ref().map(|(app, apps)| apps.state(&app.service))
    }

    /// Whether it may run with no panel: the settings may still have to be told what was typed last.
    fn goes_on(&self) -> bool {
        self.status.goes_on() || self.own.session.is_some()
    }

    fn is_live(&self) -> bool {
        self.gen != 0 && self.live.load(Ordering::Acquire) == self.gen
    }

    fn at_work(&self) -> bool {
        self.running.as_ref().is_some_and(|r| r.at_work())
    }

    /// Whether the window took what it was sent, or takes nothing any more.
    fn may_take(&self) -> bool {
        !self.unheard && (!self.untaken || !self.is_live())
    }

    /// Whether a call waits and may be handed to the plug-in: it is done with the last, and what it does for this one
    /// has room as well.
    fn may_hand_on(&self) -> bool {
        !self.waiting.is_empty() && !self.at_work() && self.may_take()
    }

    /// Whether there is something to look at, and room for it.
    fn may_look(&self) -> bool {
        let due = || self.running.as_ref().and_then(|r| r.due()).is_some_and(|at| at <= Instant::now());
        self.may_take() && (self.look || due())
    }

    /// The window hears that the plug-in is open once that is done, before what it shows then. With `over` its process ended
    /// first: one with windows of its own that says that all is well was opened all the same.
    fn came_open(&mut self, over: bool) {
        if !self.opening || !over && self.at_work() {
            return;
        }
        self.opening = false;
        let opened = !over || self.status.alone && self.stop.exit_code() == Some(0);
        if opened && self.back.send(Back::Opened { id: self.id.to_string() }).is_ok() {
            (self.wake)();
        }
    }

    /// What the plug-in did, `calls` more of the window's calls handed to it: told to the window, those calls with it
    /// once the plug-in is done with them.
    fn came(&mut self, calls: usize, result: Result<Vec<Action>, Fault>) -> Turn {
        self.owed += calls;
        self.came_open(result.is_err());
        let mut actions = match result {
            Ok(actions) => actions,
            Err(fault) => {
                self.status.watch.fails();
                if self.closing {
                    log(&format!("plugin {}: stopped as it closed; {fault:?}", self.id));
                } else {
                    self.tell(Err(fault.clone()), true);
                }
                self.fault = Some(fault);
                return self.finish();
            }
        };
        for action in actions.extract_if(.., |a| matches!(a, Action::Answer { .. })).collect::<Vec<_>>() {
            let Action::Answer { ask, answer } = action else { continue };
            if let Some((number, ticket)) = self.question.take_if(|(number, _)| *number == ask) {
                self.answer(ticket, answer.map(|answer| answers::Said { run: self.status.run, number, answer }));
            }
        }
        let Some(running) = self.running.as_deref() else { return self.finish() };
        // They are the plug-in's, whatever panel is open. Of several the last, before any icon is decoded.
        let newest = actions.extract_if(.., |a| matches!(a, Action::Gauges(_))).last();
        if let Some(Action::Gauges(gauges)) = newest.filter(|_| self.status.run != 0 && !self.closing) {
            self.around.keep(2 * gauges.len());
            let gauges = gauges.into_iter().enumerate().map(|(k, (g, sent))| {
                let mut moving = |k, bytes: &[u8]| self.around.picture(k, bytes, (0, g.moving.map(|m| m.frames)), &self.id);
                let (light, dark) = (moving(2 * k, &sent.light), moving(2 * k + 1, &sent.dark));
                let moving = light.zip(g.moving).map(|(light, m)| ft_ui::moving::Moving { light, dark, fps: m.frames.fps });
                Gauge { plugin: self.id.to_string(), icon: small_picture(&sent.icon, MAX_GAUGE_SIDE), rings: g.rings, text: g.text, badge: g.badge, glow: g.glow, card: g.card, halo: g.halo, others: g.others, moving }
            });
            let gauges = gauges.collect();
            if self.status.gauges.lock().unwrap_or_else(PoisonError::into_inner).replace(gauges).is_none() {
                (self.wake)();
            }
        }
        let newest = actions.extract_if(.., |a| matches!(a, Action::Strip(_))).last();
        if let Some(Action::Strip(strip)) = newest.filter(|_| self.status.run != 0 && !self.closing) {
            let came = Instant::now();
            let shown = strip.map(|(strip, bytes)| {
                let lengths = strip.layout.as_ref().map_or(std::slice::from_ref(&strip.picture), |l| l.images.as_slice());
                let moving = strip.layout.as_ref().map_or(Vec::new(), |l| l.moving());
                let images: Arc<[_]> = self.strip_pictures.all(&bytes, lengths, &moving, &self.id).into();
                let picture = images.first().cloned().flatten();
                // A mask supplies opacity only, including when it is the first picture in the frame.
                let mut mask = false;
                if let Some(tree) = &strip.layout {
                    tree.root.visit(&mut |n| mask |= matches!(n.kind, ft_plugin_core::blocks::Kind::Icon { mask: Some(0), .. }));
                }
                let tint = picture.as_ref().filter(|_| !mask).and_then(Picture::tint);
                Shown { plugin: self.id.to_string(), picture, images, tint, strip: Arc::from(strip), came }
            });
            if self.status.strip.lock().unwrap_or_else(PoisonError::into_inner).replace(shown).is_none() {
                (self.wake)();
            }
        }
        for action in actions.extract_if(.., |a| matches!(a, Action::Preview { .. })) {
            let Action::Preview { number, window, trouble } = action else { continue };
            if self.status.run != 0 && !self.closing && self.status.preview.say(number, || preview::said(running, &self.id, window, trouble)) {
                (self.wake)();
            }
        }
        let newest = actions.extract_if(.., |a| matches!(a, Action::Stay { .. })).last();
        if let Some(Action::Stay { on }) = newest.filter(|_| self.status.may_stay && !self.closing) {
            self.asked += 1;
            if self.back.send(Back::Stay { run: self.status.run, on, asked: self.asked }).is_ok() {
                (self.wake)();
            }
        }
        // It is back at work in a window: what it had closed before that no longer counts.
        if let Some(at) = actions.iter().rposition(|a| matches!(a, Action::Opened)).filter(|_| self.status.may_stay && !self.closing) {
            let found = self.status.watch.rested(true, &self.under_way);
            self.troubled(found);
            self.status.windows.store(true, Ordering::Release);
            self.undecided = false;
            let mut n = 0;
            actions.retain(|a| (n += 1, n > at || !matches!(a, Action::Close)).1);
        }
        let newest = actions.extract_if(.., |a| matches!(a, Action::Settings { .. })).last();
        if let Some(Action::Settings { session, page, pictures }) = newest.filter(|_| !self.closing) {
            let page = Arc::new(self.own.page(page, &pictures, &self.id));
            if self.status.own.lock().unwrap_or_else(PoisonError::into_inner).replace((session, page)).is_none() {
                (self.wake)();
            }
        }
        let s = steps(running, actions, &mut self.latest, &self.books, &self.id, self.app.as_ref().map(|(app, _)| app), &keeping(&self.keeper, &self.stop, (&self.newest, self.gen), (&self.edited, self.own.session)));
        if self.closing {
            // The panel is gone: the window has no use for what still comes, and nothing would hold it back.
        } else if !self.is_live() && self.goes_on() {
            let closed = self.status.alone && s.iter().any(|s| matches!(s, Step::Close));
            self.undecided |= closed && self.asked != self.answered;
            let done = closed && !self.undecided;
            if done {
                self.has_no_window();
            }
            let ends = done && !self.status.stays();
            self.without_a_panel(s);
            if ends && !self.close_itself() {
                return self.finish();
            }
        } else if s.iter().any(|s| matches!(s, Step::Close)) {
            self.tell(Ok(s), true);
            if self.status.stays() {
                (self.gen, self.latest) = (0, Latest::default());
            } else if !self.close_itself() {
                return self.finish();
            }
        } else if !s.is_empty() || (self.owed > 0 && !self.at_work()) {
            self.tell(Ok(s), false);
        }
        // It took the answer: now its window is gone.
        if self.undecided && self.asked == self.answered && !self.closing && !self.at_work() {
            self.undecided = false;
            self.has_no_window();
            if !self.status.stays() && !self.close_itself() {
                return self.finish();
            }
        }
        if self.closing && !self.at_work() {
            return self.finish();
        }
        Turn::Did
    }

    /// Its last window is gone. Either this sees after it that it is not kept any more, or whoever turned that off sees that it has
    /// none.
    fn has_no_window(&self) {
        self.status.windows.store(false, Ordering::Release);
        fence(Ordering::SeqCst);
    }

    /// It closed its panel itself, or is done, and has the same time to end as when the person closes it. `false` when it
    /// is over already.
    fn close_itself(&mut self) -> bool {
        self.closing = true;
        self.waiting.clear();
        if let Some(Err(fault)) = self.running.as_mut().map(|r| r.close()) {
            log(&format!("plugin {}: stopped; {fault:?}", self.id));
            return false;
        }
        true
    }

    /// What a plug-in did with no panel open: of its notices the last is said, and its requests are answered, before
    /// anything the window has for it.
    fn without_a_panel(&mut self, steps: Vec<Step>) {
        let (mut said, mut answers) = (None, Vec::new());
        for step in steps {
            match step {
                Step::Notify { text, .. } => said = Some(text),
                Step::Saved { request, outcome } => answers.push(Call::Saved { request, outcome }),
                Step::Read { request, .. } => answers.push(Call::FileRead { request, outcome: FileOutcome::Missing, bytes: Vec::new(), held: None }),
                Step::Write { request, .. } => answers.push(Call::Written { request, outcome: Err(WriteOutcome::Failed) }),
                Step::Http { request, .. } => answers.push(Call::Http { request, outcome: HttpOutcome::Unreachable, body: Vec::new(), held: None }),
                Step::Tool { request, .. } => answers.push(Call::Tool { request, outcome: ToolOutcome::Unreachable, result: Vec::new(), held: None }),
                // The window knows whether it may, and asks nobody.
                Step::Pass { request, .. } => {
                    if self.back.send(Back::Wants { run: self.status.run, request }).is_ok() {
                        (self.wake)();
                    }
                }
                Step::Ui { .. } | Step::Picture { .. } | Step::Reveal { .. } | Step::Paste { .. } | Step::Connect | Step::SignIn | Step::Front | Step::Close => {}
            }
        }
        answers.into_iter().rev().for_each(|a| self.waiting.push_front(a));
        if let Some(text) = said {
            if self.back.send(Back::Said { run: self.status.run, text }).is_ok() {
                // Once it is told to close, the window answers it nothing more.
                self.unheard = !self.waiting.iter().any(|c| matches!(c, Call::Close));
                (self.wake)();
            }
        }
    }

    /// Tells the window what came, and of the calls the plug-in is done with. When the panel ends with it, its
    /// generation stops being the live one first.
    fn tell(&mut self, result: Result<Vec<Step>, Fault>, ends: bool) {
        if ends {
            self.end_generation();
        }
        let calls = if ends || !self.at_work() { std::mem::take(&mut self.owed) } else { 0 };
        if self.back.send(Back::Plugin { gen: self.gen, calls, result }).is_ok() {
            self.untaken = true;
            (self.wake)();
        }
    }

    /// What came of a rest that is over, for the window. Its look is over once that is told.
    fn troubled(&self, found: Option<(Vec<watch::Facts>, mpsc::Sender<()>)>) {
        let Some((troubles, look)) = found else { return };
        if self.back.send(Back::Troubles(troubles)).is_ok() {
            (self.wake)();
        }
        drop(look);
    }

    /// The plug-in is over, or goes now: the loop ends with nothing more to tell.
    fn finish(&mut self) -> Turn {
        self.end_generation();
        self.ended = true;
        self.running = None;
        self.stop.stop();
        self.let_go();
        self.status.done.store(0, Ordering::Release);
        if self.status.run != 0 && self.back.send(Back::Over { run: self.status.run, fault: self.fault.take() }).is_ok() {
            (self.wake)();
        }
        Turn::Ended
    }

    /// The loop ended: the calls waiting for the plug-in go, and what they held with them.
    fn let_go(&mut self) {
        self.waiting.clear();
        self.calls.try_iter().for_each(drop);
    }

    fn end_generation(&self) {
        let _ = self.live.compare_exchange(self.gen, 0, Ordering::AcqRel, Ordering::Acquire);
    }
}

/// Saves the record of the plug-in of generation `gen`, on its own thread: a panel closed the moment after loses
/// nothing. Not once the plug-in was stopped (the store may be taking it out) or opened again, whether or not that
/// panel is still there: it may have read the record already, and saved one of its own since. While its settings are open
/// for the time `session`, and that is the last they were opened, it saves for those. Both are looked at when the record's
/// turn on the disk has come.
fn keeping<'a>(keeper: &'a Option<Keeper>, stop: &'a Stop, (newest, gen): (&'a AtomicU64, u64), (edited, session): (&'a AtomicU64, Option<u32>)) -> impl Fn(&[u8]) -> SaveOutcome + 'a {
    move |bytes| {
        let editing = || session.is_some_and(|s| edited.load(Ordering::Acquire) == u64::from(s) + 1);
        let wanted = || !stop.is_stopped() && (editing() || newest.load(Ordering::Acquire) == gen);
        keeper.as_ref().map_or(SaveOutcome::Failed, |k| k.save(bytes, &wanted))
    }
}

/// Whether a plug-in without a panel is to hear this too.
fn no_panels(call: &Call) -> bool {
    matches!(call, Call::Ask { .. } | Call::OwnOpen { .. } | Call::Set { .. } | Call::OwnClose | Call::Theme(_) | Call::Language(_) | Call::Stays { .. } | Call::Shown | Call::Strip(_) | Call::Services | Call::Account(_) | Call::Pass { .. } | Call::Tool { .. } | Call::Saved { .. } | Call::FileRead { .. } | Call::Written { .. } | Call::Http { .. })
}

/// How the person's account stands for `plugin`; none for one that does not use it.
fn account_of(plugin: &Plugin) -> Option<AccountState> {
    (plugin.account == Some(AccountUse::Send)).then(|| settings::account_stands(&plugin.id)).flatten()
}

/// Whether an event still fits the latest tree the session gave (none before its first). Enter in the box is of no tree.
fn fits_latest(latest: &Latest, event: &pui::Event) -> bool {
    matches!(event, pui::Event::Entered { .. }) || latest.tree.as_ref().is_some_and(|t| event_fits(t, event))
}

/// Work for the plug-ins' I/O and HTTP threads, so that no file is looked at, read, written or decoded, and nothing is
/// sent, on the window's thread; with the stamp of the session and tree it was made for. A job holds its count in the
/// session's books ([`Held`]) and hands it on with its result: a job not carried out lets it go.
struct IoJob {
    stamp: Stamp,
    work: Work,
}

enum Work {
    /// A file read for the plug-in; `budget` is the size it was dropped with, the most read.
    Read { request: RequestId, path: PathBuf, budget: u64, held: Held },
    /// A dropped file decoded for the tree's `picture` components and row icons.
    File { file: FileId, path: PathBuf, held: Held },
    /// A picture the plug-in sent, decoded; `job` numbers the decode, so an older one's result is told from a newer.
    Sent { job: u64, picture: PictureId, bytes: Vec<u8>, held: Held },
    /// A file the plug-in wrote: its count goes once it is written.
    Write { request: RequestId, name: String, bytes: Vec<u8>, beside: Option<PathBuf>, held: Held },
    /// 打开所在文件夹 for a file the plug-in wrote.
    Reveal { path: PathBuf },
    /// A plug-in's HTTP request, on an HTTP thread, holding its body's count until the answer's takes its place.
    Http { request: RequestId, job: HttpJob, held: Held },
    /// A tool of a service, on an HTTP thread too, with its count as a request's.
    Tool { request: RequestId, job: ToolJob, held: Held },
    /// The paths of a drop on zone `zone`, to be looked at and filtered ([`dropped_files`]).
    Drop { zone: String, paths: Vec<PathBuf>, accept: Vec<String>, multiple: bool },
}

/// A job done, or not carried out (`Skipped`: its generation was no longer the live one, or it had nothing to tell),
/// back on the window's thread with its stamp.
struct Done {
    stamp: Stamp,
    out: Out,
}

enum Out {
    Read { request: RequestId, outcome: FileOutcome, bytes: Vec<u8>, held: Held },
    /// A picture holds the count of its pixels.
    File { file: FileId, picture: Option<(Picture, Held)> },
    Sent { job: u64, picture: PictureId, decoded: Option<(Picture, Held)> },
    Written { request: RequestId, outcome: Result<PathBuf, WriteOutcome> },
    Http { request: RequestId, outcome: HttpOutcome, body: Vec<u8>, held: Held },
    Tool { request: RequestId, outcome: ToolOutcome, result: Vec<u8>, held: Held },
    Dropped { zone: String, files: Vec<Dropped> },
    Skipped,
}

/// What the loops that share one kind of work take their jobs from: whichever is free takes the next.
type Jobs = Mutex<mpsc::Receiver<IoJob>>;

/// The plug-ins' I/O loop (`plugin-io`, in a COM apartment for Explorer) or one of the HTTP loops (`plugin-http`,
/// so a slow server holds up no read or write): one job a turn, its result to the window and a wake after it. A job whose
/// generation is not the live one is not carried out (nothing is read, written, shown or sent for a session that
/// stopped) and comes back skipped; a request on its way stops at its next round once its generation went.
fn worker(jobs: Arc<Jobs>, live: Arc<AtomicU64>, back: mpsc::Sender<Back>, wake: Wake, system: System) -> impl FnMut(bool) -> Turn + Send + 'static {
    move |block| {
        // The loops wait for a job one at a time, and none of them while it does one.
        let next = {
            let rx = jobs.lock().unwrap_or_else(|e| e.into_inner());
            if block { rx.recv().map_err(|_| mpsc::TryRecvError::Disconnected) } else { rx.try_recv() }
        };
        let job = match next {
            Ok(j) => j,
            Err(mpsc::TryRecvError::Empty) => return Turn::Idle,
            Err(mpsc::TryRecvError::Disconnected) => return Turn::Ended,
        };
        let gen = job.stamp.gen;
        let cancelled = || live.load(Ordering::Acquire) != gen;
        let out = if cancelled() { Out::Skipped } else { work(job.work, &system, &cancelled) };
        if back.send(Back::Io(Done { stamp: job.stamp, out })).is_err() {
            return Turn::Ended;
        }
        wake();
        Turn::Did
    }
}

/// One job, on the plug-ins' I/O thread or one of their HTTP threads; `cancelled` says the job's generation went.
fn work(work: Work, system: &System, cancelled: &dyn Fn() -> bool) -> Out {
    match work {
        // Counted by the size the file was dropped with, the most it reads, until the session took it.
        Work::Read { request, path, budget, held } => {
            let (outcome, bytes) = read_file(&path, budget);
            Out::Read { request, outcome, bytes, held }
        }
        Work::File { file, path, held } => Out::File { file, picture: decoded(decode_file(&path), held) },
        Work::Sent { job, picture, bytes, held } => {
            let p = Picture::from_sent(&bytes);
            drop(bytes);
            Out::Sent { job, picture, decoded: decoded(p, held) }
        }
        Work::Write { request, name, bytes, beside, held } => {
            let outcome = write_out(&name, &bytes, beside.as_deref(), || (system.downloads)());
            drop((bytes, held));
            if let Err(e) = &outcome {
                log(&format!("plugins: {name:?} was not written ({e:?})"));
            }
            Out::Written { request, outcome }
        }
        Work::Reveal { path } => {
            (system.reveal)(&path);
            Out::Skipped
        }
        // The body's count becomes the answer's here, as the answer comes, with no moment between: an answer past
        // what may wait for the session is told `too_large`, and its body is let go here. Stopped on its way: told
        // as unreachable, which the window drops as its generation went.
        Work::Http { request, job, held } => {
            let answer = if held_back(job.after, cancelled) { (system.http)(&job, cancelled) } else { None };
            let (outcome, body) = answer.unwrap_or((HttpOutcome::Unreachable, Vec::new()));
            drop(job);
            let (held, fits) = held.into_answer(body.len() as u64);
            if fits {
                Out::Http { request, outcome, body, held }
            } else {
                log("plugins: an answer past the host's limit of answers waiting for a plug-in; answered too_large");
                Out::Http { request, outcome: HttpOutcome::TooLarge, body: Vec::new(), held }
            }
        }
        Work::Tool { request, job, held } => {
            let answer = system.services.as_ref().and_then(|s| s.call(&job, cancelled));
            let (outcome, result) = answer.unwrap_or((ToolOutcome::Unreachable, Vec::new()));
            drop(job);
            let (held, fits) = held.into_answer(result.len() as u64);
            let (outcome, result) = if fits { (outcome, result) } else { (ToolOutcome::TooLarge, Vec::new()) };
            Out::Tool { request, outcome, result, held }
        }
        Work::Drop { zone, paths, accept, multiple } => Out::Dropped { zone, files: dropped_files(&paths, &accept, multiple) },
    }
}

/// Waits `after` before a request is sent, on its HTTP thread; `false` once `cancelled` says so.
fn held_back(after: Duration, cancelled: &dyn Fn() -> bool) -> bool {
    let began = Instant::now();
    while !cancelled() {
        let left = after.saturating_sub(began.elapsed());
        if left.is_zero() {
            return true;
        }
        std::thread::sleep(left.min(Duration::from_millis(50)));
    }
    false
}

/// A decoded picture with its count, which holds its pixels from now (no more than it held to decode it); nothing
/// held for no picture.
fn decoded(picture: Option<Picture>, mut held: Held) -> Option<(Picture, Held)> {
    let p = picture?;
    held.shrink(picture_bytes(&p));
    Some((p, held))
}

/// A file read for the plug-in: no more than `budget` bytes (its size when it was dropped, which the read was
/// counted by). A file that grew past that since is `failed`, one that went is `missing`.
fn read_file(path: &Path, budget: u64) -> (FileOutcome, Vec<u8>) {
    let file = match std::fs::File::open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return (FileOutcome::Missing, Vec::new()),
        Err(_) => return (FileOutcome::Failed, Vec::new()),
    };
    let len = match file.metadata() {
        Ok(m) if !m.is_file() => return (FileOutcome::Missing, Vec::new()),
        Ok(m) if m.len() > MAX_PAYLOAD as u64 => return (FileOutcome::TooLarge { size: m.len() }, Vec::new()),
        Ok(m) if m.len() > budget => return (FileOutcome::Failed, Vec::new()),
        Ok(m) => m.len() as usize,
        Err(_) => return (FileOutcome::Failed, Vec::new()),
    };
    read_file_bytes(file, len, budget)
}

fn read_file_bytes(file: std::fs::File, len: usize, budget: u64) -> (FileOutcome, Vec<u8>) {
    use std::io::Read;
    // Leave room to probe for EOF without doubling the buffer. The checked length can still change under us.
    let mut bytes = Vec::new();
    if len != 0 && bytes.try_reserve_exact(len + 1).is_err() {
        return (FileOutcome::Failed, Vec::new());
    }
    if file.take(budget.saturating_add(1)).read_to_end(&mut bytes).is_err() || bytes.len() as u64 > budget {
        return (FileOutcome::Failed, Vec::new());
    }
    // A truncation can leave most of the reservation unused. Keep the copy fallible too.
    if bytes.len() < len / 2 {
        let mut short = Vec::new();
        if short.try_reserve_exact(bytes.len()).is_err() {
            return (FileOutcome::Failed, Vec::new());
        }
        short.extend_from_slice(&bytes);
        bytes = short;
    }
    (FileOutcome::Data { size: bytes.len() as u64 }, bytes)
}

/// The most names a write tries (`name`, `name (1)`... `name (999)`) before it is answered `failed`.
const MAX_NAMES: u32 = 1000;
/// The mark of the web a written file carries: Windows treats it as downloaded from the internet (SmartScreen,
/// Office's protected view), whatever its extension.
const ZONE_MARK: &str = "[ZoneTransfer]\r\nZoneId=3\r\n";

/// Writes a plug-in's file: into the folder of `beside` (a file the person dropped) or else of `downloads`, under
/// `name` (already checked by the protocol: a plain name, no folder, no device name, no blocked extension), or
/// `name (1)`, `name (2)`... when that is taken: a file is only ever created, never opened over one that is there, so
/// neither the dropped file nor any other is overwritten. The file gets the mark of the web; one that cannot carry
/// it is removed and the write fails. The path as written, or `failed`.
pub fn write_out(name: &str, bytes: &[u8], beside: Option<&Path>, downloads: impl FnOnce() -> Option<PathBuf>) -> Result<PathBuf, WriteOutcome> {
    use std::io::Write;
    let folder = match beside {
        Some(b) => b.parent().map(Path::to_path_buf),
        None => downloads(),
    }
    .ok_or(WriteOutcome::Failed)?;
    // `a (compressed).png` → `a (compressed) (1).png`; a name without an extension takes the number at its end.
    let (stem, ext) = match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => (stem, Some(ext)),
        _ => (name, None),
    };
    for n in 0..MAX_NAMES {
        let candidate = match (n, ext) {
            (0, _) => name.to_string(),
            (n, Some(ext)) => format!("{stem} ({n}).{ext}"),
            (n, None) => format!("{stem} ({n})"),
        };
        let path = folder.join(candidate);
        if std::fs::symlink_metadata(&path).is_ok() {
            continue;
        }
        let mut file = match std::fs::OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(f) => f,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(_) => return Err(WriteOutcome::Failed),
        };
        let wrote = file.write_all(bytes).and_then(|_| file.flush());
        drop(file);
        if wrote.is_err() || mark_of_the_web(&path).is_err() {
            let _ = std::fs::remove_file(&path);
            return Err(WriteOutcome::Failed);
        }
        return Ok(path);
    }
    Err(WriteOutcome::Failed)
}

/// The `Zone.Identifier` stream beside the file's data.
fn mark_of_the_web(path: &Path) -> std::io::Result<()> {
    let mut stream = path.as_os_str().to_owned();
    stream.push(":Zone.Identifier");
    std::fs::write(PathBuf::from(stream), ZONE_MARK)
}

/// The bytes a decoded picture holds.
fn picture_bytes(p: &Picture) -> u64 {
    let (w, h) = p.size();
    u64::from(w) * u64::from(h) * 4
}

/// The open plug-in, as the window's thread knows it.
struct Open {
    /// This session's generation: the jobs it started and its plug-in's answers carry it, and a result of another is
    /// dropped.
    gen: u64,
    index: usize,
    /// The number of the process it is a panel of, when that goes on without it ([`background`]); otherwise 0.
    run: u64,
    /// The plug-in's thread, while it runs; `None` once it stopped and the panel stays to say so.
    calls: Option<Calls>,
    stop: Stop,
    /// What the host holds for the session, shared with its plug-in's thread and the jobs it started.
    books: Arc<Books>,
    /// Calls handed to the plug-in's thread (its start among them) and not answered yet: while any is, the plug-in
    /// is at work.
    busy: usize,
    tree: Option<Rc<Tree>>,
    /// How high the last tree wanted the panel that was not to stay as high as another ([`plugin_panel::stays`]).
    stood: f32,
    /// The plug-in's window that tree is.
    own: Option<Hosted>,
    /// The number of the tree on screen.
    tree_number: u64,
    /// The text of the box as the plug-in was last told.
    input: String,
    /// How often the person changed a text since, in the box or in the panel: what the plug-in gives for the window before is for
    /// what they did last ([`Step::Paste`]).
    typed: u64,
    /// The dropped files the trees named as pictures, by the numbers the session gave them, with their sizes then.
    files: HashMap<FileId, (PathBuf, u64)>,
    /// The pictures the plug-in sent, decoded, each holding its count; `fresh` while no tree came since it arrived (a
    /// picture may come before the tree that shows it).
    sent: HashMap<PictureId, (Picture, bool, Held)>,
    /// The newest decode job of each sent picture on its way: an older one's result is dropped when it comes.
    newest: HashMap<PictureId, u64>,
    next_job: u64,
    /// The dropped files the tree shows as pictures, decoded, each holding its count (`None`: not a picture, or too
    /// large).
    decoded: HashMap<FileId, Option<(Picture, Held)>>,
    /// The dropped files being decoded.
    decoding: Vec<FileId>,
    notice: Option<Notice>,
    /// It is of a text that came along with the summon.
    attached: bool,
    /// The person is being asked, in the panel's place, whether the plug-in may use their account.
    asking: Option<Asking>,
}

/// The question whether a plug-in may use the person's account ([`Plugins::question`]).
struct Asking {
    since: Instant,
    /// The passes that wait for the answer.
    requests: Vec<RequestId>,
}

/// The question's buttons. No plug-in can have such an id, so neither the focus nor a press of its own panel lands on them.
const REFUSE: &str = "account/refuse";
const ALLOW: &str = "account/allow";
/// How long the question stands before it can be answered with yes: the second press of a double click meant for what was there
/// is no answer to it.
const READ_FIRST: Duration = Duration::from_millis(600);

/// `name`, cut to at most `most` columns: a character of Latin's takes one, a wider one two.
fn in_width(name: &str, most: usize) -> String {
    let wide = |c: char| if c < '\u{1100}' { 1 } else { 2 };
    if name.chars().map(wide).sum::<usize>() <= most {
        return name.to_string();
    }
    let mut left = most - 1;
    let kept = name.chars().take_while(|c| left.checked_sub(wide(*c)).inspect(|l| left = *l).is_some());
    format!("{}…", kept.collect::<String>().trim_end())
}

impl Open {
    /// The pictures the tree no longer shows are let go at once, and their counts with them; a sent picture that came
    /// after the last tree stays for the tree that will show it.
    fn let_go(&mut self, tree: &Tree) {
        let mut named = Vec::new();
        collect_pictures(&tree.root, &mut |k| named.push(k));
        self.decoded.retain(|file, _| named.contains(&pui::Picture::File { file: *file }));
        self.sent.retain(|picture, (_, fresh, _)| {
            let keep = *fresh || named.contains(&pui::Picture::Sent { picture: *picture });
            *fresh = false;
            keep
        });
    }

    /// The session's generation ended with the panel staying (out of time, stopped): nothing on its way for it will
    /// be carried out or taken. What it held goes with it: jobs not carried out, results of a generation gone and
    /// calls to a plug-in that stopped are dropped, and their counts with them. The pictures drawn stay with the
    /// tree.
    fn halt(&mut self) {
        self.calls = None;
        self.asking = None;
        self.busy = 0;
        self.newest.clear();
        self.decoding.clear();
        // Esc closes the panel again: what it would have done is off, for the key, the bar and the menu alike.
        if let Some(tree) = self.tree.as_mut().filter(|t| t.esc_action().is_some()) {
            esc_off(&mut Rc::make_mut(tree).root);
        }
    }

    /// The tests' look at the books: within every limit, and the pictures counted at least as the pictures kept.
    #[cfg(test)]
    fn books(&self) -> Result<(), String> {
        let c = self.books.counts();
        let limits = [
            (Hold::Read, MAX_READING),
            (Hold::Send, MAX_SENDING),
            (Hold::Receive, MAX_RECEIVING),
            (Hold::Write, MAX_WRITING),
            (Hold::Picture, MAX_PICTURE_BYTES),
        ];
        for (kind, max) in limits {
            if c.bytes(kind) > max {
                return Err(format!("{kind:?}: {} counted, past {max}", c.bytes(kind)));
            }
        }
        if c.n(Hold::Read) > MAX_READS || c.n(Hold::Send) + c.n(Hold::Receive) > MAX_REQUESTS || c.n(Hold::Write) > MAX_WRITES {
            return Err(format!("too many on their way: {c:?}"));
        }
        if c.total() > MAX_HELD {
            return Err(format!("{} held, past {MAX_HELD}", c.total()));
        }
        if c.bytes(Hold::Picture) < self.kept() {
            return Err(format!("pictures: {} counted, {} kept", c.bytes(Hold::Picture), self.kept()));
        }
        Ok(())
    }

    /// The bytes of the pictures kept.
    #[cfg(test)]
    fn kept(&self) -> u64 {
        self.decoded.values().flatten().map(|(p, _)| picture_bytes(p)).sum::<u64>() + self.sent.values().map(|(p, _, _)| picture_bytes(p)).sum::<u64>()
    }

    /// The tests' look once nothing is on its way: no read, request, answer, write or decode is still counted, and
    /// the pictures are counted by the pictures kept.
    #[cfg(test)]
    fn settled(&self) -> Result<(), String> {
        self.books()?;
        let c = self.books.counts();
        let others = [Hold::Read, Hold::Send, Hold::Receive, Hold::Write];
        if others.iter().any(|k| c.n(*k) > 0) || c.bytes(Hold::Picture) != self.kept() || !self.decoding.is_empty() {
            return Err(format!("still counted with nothing on its way: {c:?}, {} kept, file decodes {:?}", self.kept(), self.decoding));
        }
        Ok(())
    }

    /// The bytes the host holds for the plug-in. Never past [`MAX_HELD`].
    #[cfg(test)]
    fn held(&self) -> u64 {
        self.books.counts().total()
    }

    /// The bytes counted of `kind`.
    #[cfg(test)]
    fn count(&self, kind: Hold) -> u64 {
        self.books.counts().bytes(kind)
    }

    /// The pieces counted of `kind`.
    #[cfg(test)]
    fn pieces(&self, kind: Hold) -> usize {
        self.books.counts().n(kind)
    }
}

/// What a step of the plug-in's did to the panel.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Outcome {
    /// The panel closed (the plug-in closed itself, or was stopped).
    pub closed: bool,
    /// The installed plug-ins were read again: the rows for the typed text may be others.
    pub rows_changed: bool,
    /// The rows that are answers, or what they show, changed ([`answers`]).
    pub answers: bool,
    /// There is a text for the window the person came from ([`Plugins::take_paste`]).
    pub paste: bool,
    /// The settings that 我的扩展 shows of a plug-in changed ([`own`]).
    pub own_changed: bool,
    /// So did what [`Plugins::preview_shows`] gives.
    pub preview_changed: bool,
    /// The person is to be shown where the open plug-in's service is connected ([`Plugins::open_app`]).
    pub connect: bool,
    /// This window of the plug-in's was pressed: the input window is to come to the front, if that is what is seen in it then.
    pub front: Option<Hosted>,
}

impl Outcome {
    /// What both did.
    fn and(self, o: Outcome) -> Outcome {
        Outcome { closed: self.closed || o.closed, rows_changed: self.rows_changed || o.rows_changed, answers: self.answers || o.answers, paste: self.paste || o.paste, own_changed: self.own_changed || o.own_changed, preview_changed: self.preview_changed || o.preview_changed, connect: self.connect || o.connect, front: o.front.or(self.front) }
    }
}

/// How the plug-ins are read: the data folder's `plugins/` and `disabled.txt` (in the test builds with the mock after
/// them). Called once at the start and again, on a thread of its own, for each [`Plugins::rescan`].
pub type Scan = Arc<dyn Fn() -> Box<dyn Runtime> + Send + Sync>;

/// The HTTP loops ([`Plugins::submit_http`]).
struct HttpLoops {
    jobs: mpsc::Sender<IoJob>,
    /// What they share; gone when every one of them has ended.
    shared: std::sync::Weak<Jobs>,
    started: usize,
}

pub struct Plugins {
    runtime: Box<dyn Runtime>,
    /// How to read the plug-ins again; `None` for a fixed list (the tests).
    scan: Option<Scan>,
    /// Rescans started; a rescan's result is taken only if no later one was started.
    scans: u64,
    /// The plug-ins the store is changing or has changed on disk ([`Plugins::withdraw`]), each with the last rescan
    /// started before: their rows are not shown and cannot be opened until a list read after that comes.
    withheld: Vec<(String, u64)>,
    /// How wide the window is with the open panel, in logical units: a tree that comes is measured for it.
    wide: f32,
    /// The plug-ins whose panel is gone and that may still run, by id: a withdraw stops them at once, and one opened
    /// again waits for them.
    closing: Vec<(String, Stop)>,
    /// The plug-ins that run with no panel open, or are to.
    background: background::Background,
    /// What the plug-ins are asked and say while no panel is open.
    answers: answers::Desk,
    /// What the open plug-in gave for the window the person came from, until that is seen to.
    pasting: Option<String>,
    /// Those that opened since [`Plugins::take_opened`].
    opened: Vec<String>,
    /// What their processes did and came to since [`Plugins::take_news`].
    news: Vec<News>,
    /// The same, from the plug-ins' own threads.
    told: Arc<Mutex<Vec<News>>>,
    looks: Arc<watch::Looks>,
    /// What the processes that are over did, by plug-in, with its version then.
    courses: HashMap<String, (String, health::Course)>,
    /// The settings of a plug-in's own that 我的扩展 shows.
    own: Option<own::Own>,
    /// They are over, or started again: the pages do not know yet.
    own_news: bool,
    /// The file to be seen beside the results, and the process that shows it.
    preview: preview::Preview,
    /// How many times any were opened.
    sessions: u32,
    dark: bool,
    open: Option<Open>,
    /// Among the plug-in rows shown for the typed text, the selected one; `None` while the session's own selection
    /// shows.
    selected: Option<usize>,
    /// Whether that one was selected for a beginning only, and so gives way ([`Plugins::selected`]).
    yields: bool,
    /// The first row shown of a list of all the plug-ins ([`Plugins::rows_for`]).
    top: usize,
    icons: HashMap<String, Option<Picture>>,
    wake: Wake,
    system: System,
    runner: Runner,
    /// What the threads send back, and the end they send it on.
    results: mpsc::Receiver<Back>,
    results_to: mpsc::Sender<Back>,
    /// The I/O loop's jobs; it starts with the first.
    worker: Option<mpsc::Sender<IoJob>>,
    http: Option<HttpLoops>,
    /// The live generation (the open session's while its plug-in runs; 0 when none), shared with the plug-in's
    /// thread and the I/O and HTTP threads. The window sets it when a session opens and clears it when the panel
    /// closes or the plug-in stops; the plug-in's thread clears it when its session ends.
    live: Arc<AtomicU64>,
    /// The newest generation of each plug-in opened so far, by its id; it stays when the panel closes.
    newest: HashMap<String, Arc<AtomicU64>>,
    /// The same of the times its settings were opened, each and one; 0 once another process of it was started for something else.
    edited: HashMap<String, Arc<AtomicU64>>,
    /// Generations given out.
    gens: u64,
    /// I/O jobs sent and not come back.
    pending: usize,
    /// The plug-in threads alive.
    alive: Arc<AtomicUsize>,
}

impl Plugins {
    /// A fixed list (the tests). `wake` is called on the plug-ins' threads whenever a result waits for
    /// [`Plugins::poll`].
    #[cfg(test)]
    pub fn new(runtime: Box<dyn Runtime>, wake: Wake) -> Plugins {
        Plugins::with_system(runtime, wake, System::real())
    }

    /// The plug-ins `scan` reads, now (at the start, on the window's thread) and again for each [`Plugins::rescan`].
    pub fn scanned(scan: Scan, wake: Wake, apps: Apps) -> Plugins {
        Plugins::scanned_with(scan, wake, System::with(Some(apps)))
    }

    pub fn scanned_with(scan: Scan, wake: Wake, system: System) -> Plugins {
        let mut p = Plugins::with_system(scan(), wake, system);
        p.scan = Some(scan);
        p
    }

    pub fn with_system(runtime: Box<dyn Runtime>, wake: Wake, system: System) -> Plugins {
        let icons = icons_of(&*runtime);
        let (results_to, results) = mpsc::channel();
        if let Some(services) = &system.services {
            let (back, wake) = (Mutex::new(results_to.clone()), wake.clone());
            services.apps.on_change(move || {
                let _ = back.lock().unwrap_or_else(|e| e.into_inner()).send(Back::Services);
                wake();
            });
        }
        let (back, told) = (results_to.clone(), wake.clone());
        settings::on_account_change(Rc::new(move || {
            if back.send(Back::Account).is_ok() {
                told();
            }
        }));
        Plugins {
            runtime,
            scan: None,
            scans: 0,
            withheld: Vec::new(),
            closing: Vec::new(),
            background: background::Background::default(),
            answers: answers::Desk::default(),
            pasting: None,
            opened: Vec::new(),
            news: Vec::new(),
            told: Arc::default(),
            looks: Arc::default(),
            courses: HashMap::new(),
            own: None,
            own_news: false,
            wide: ft_common::placement::LAUNCHER_SURFACE.width_dip as f32,
            preview: preview::Preview::default(),
            sessions: 0,
            dark: false,
            open: None,
            selected: None,
            yields: false,
            top: 0,
            icons,
            wake,
            system,
            runner: Runner::Threads,
            results,
            results_to,
            worker: None,
            http: None,
            live: Arc::new(AtomicU64::new(0)),
            newest: HashMap::new(),
            edited: HashMap::new(),
            gens: 0,
            pending: 0,
            alive: Arc::new(AtomicUsize::new(0)),
        }
    }

    /// The property test's: every loop is a turn the test takes.
    #[cfg(test)]
    fn stepped(runtime: Box<dyn Runtime>, system: System, scan: Option<Scan>) -> (Plugins, Rc<RefCell<Vec<Task>>>) {
        let tasks: Rc<RefCell<Vec<Task>>> = Rc::default();
        let mut p = Plugins::with_system(runtime, Arc::new(|| {}), system);
        p.runner = Runner::Steps(tasks.clone());
        p.scan = scan;
        (p, tasks)
    }

    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// Whether the open panel's plug-in runs and has shown nothing yet.
    pub fn is_starting(&self) -> bool {
        self.open.as_ref().is_some_and(|o| o.calls.is_some() && o.tree.is_none())
    }

    /// Whether the program must not restart on its own now. An open panel counts with the window hidden too: only the
    /// person closes it, at work or not. Closing one may leave its thread or I/O running beyond the last visible frame.
    /// A plug-in with windows of its own counts while it runs, since the person may have work in one; one kept in the
    /// background only while it is at work.
    pub(super) fn busy(&self) -> bool {
        self.is_open() || self.pending != 0 || self.alive.load(Ordering::Acquire) > self.background.resting()
            || LIVE.with(|live| live.try_borrow().map_or(true, |state| state.as_ref().is_some_and(|s| s.job.is_some() || !s.getting.is_empty() || s.farewell.is_some())))
    }

    /// Whether plug-in `id` is open or at work, or may be: its files are then not changed unasked.
    #[cfg_attr(test, allow(dead_code))]
    pub(super) fn in_use(&self, id: &str) -> bool {
        self.open_plugin().is_some_and(|p| p.id == id)
            || self.pending != 0
            || self.closing.iter().any(|(w, stop)| w == id && !stop.is_gone(Duration::ZERO))
            || self.background.works(id)
            || self.runs(id) && self.runtime.plugins().iter().any(|p| p.id == id && p.close_first)
    }

    /// Whether the program of plug-in `id` runs, with a panel or not, at work or not.
    pub(super) fn runs(&self, id: &str) -> bool {
        self.running().iter().any(|(r, _)| r == id) || self.closing.iter().any(|(w, stop)| w == id && !stop.is_gone(Duration::ZERO))
    }

    /// What the open panel shows, once the plug-in has shown something.
    pub fn open_tree(&self) -> Option<&Tree> {
        self.open.as_ref().filter(|o| o.asking.is_none())?.tree.as_deref()
    }

    /// The open plug-in's manifest.
    pub fn open_plugin(&self) -> Option<&Plugin> {
        self.open.as_ref().and_then(|o| self.runtime.plugins().get(o.index))
    }

    /// The open plug-in, if it is an app.
    pub fn open_app(&self) -> Option<String> {
        self.open_plugin().filter(|p| p.app.is_some()).map(|p| p.id.clone())
    }

    fn open_id_or_empty(&self) -> String {
        self.open_plugin().map(|p| p.id.clone()).unwrap_or_default()
    }

    /// The plug-in rows for the typed text while no panel is open, less the plug-ins withheld: those the text finds, or else those
    /// that have something to say to it, or to what came along.
    pub fn matches(&self, text: &str) -> Vec<Match> {
        if self.open.is_some() {
            return Vec::new();
        }
        let found = self.found(text);
        if found.is_empty() { self.answer_rows(text) } else { found }
    }

    fn found(&self, text: &str) -> Vec<Match> {
        let plugins = self.runtime.plugins();
        let found = if asks_for_all(text) { all_of(plugins, text) } else { matches(plugins, text) };
        found.into_iter().filter(|m| plugins.get(m.index).is_some_and(|p| !self.is_withheld(&p.id))).collect()
    }

    #[cfg(test)]
    pub fn rows(&self, text: &str, max_lines: usize) -> Rows {
        self.rows_for(text, self.matches(text).len(), max_lines)
    }

    /// Of the `found` matches, at most [`MAX_ROWS`], or, where the text asks for all the plug-ins, as many as leave
    /// the session a line, and the others by scrolling.
    pub(super) fn rows_for(&self, text: &str, found: usize, max_lines: usize) -> Rows {
        if !asks_for_all(text) {
            let shown = rows_shown(found, max_lines);
            return Rows { top: 0, shown, reach: shown, under: 0 };
        }
        let shown = found.min(max_lines.saturating_sub(1));
        if shown == 0 {
            return Rows::default();
        }
        Rows { top: self.top.min(found - shown), shown, reach: found, under: 0 }
    }

    /// An arrow key brought the selection to this row; it is one of the `shown` then.
    pub fn move_to(&mut self, selected: Option<usize>, shown: usize) {
        self.set_selected(selected);
        if let Some(s) = selected {
            self.top = self.top.clamp((s + 1).saturating_sub(shown.max(1)), s);
        }
    }

    /// The wheel over `rows`, `lines` down. The session's own lines, scrolled to `own`, come after them: whether the rows
    /// moved, or the turn is the session's. The selection stays among the rows in sight.
    pub fn scroll(&mut self, rows: Rows, lines: i32, own: usize) -> bool {
        if rows.shown == 0 || !rows.scroll() {
            return false;
        }
        let end = rows.reach - rows.shown;
        let top = rows.top.saturating_add_signed(lines as isize).min(end);
        if top == rows.top || lines < 0 && own > 0 {
            return false;
        }
        self.top = top;
        self.selected = self.selected.map(|s| s.clamp(top, top + rows.shown - 1));
        true
    }

    fn is_withheld(&self, id: &str) -> bool {
        self.withheld.iter().any(|(w, _)| w == id)
    }

    /// The store is about to change plug-in `id` on disk (install or update it, remove it, switch it off); called on
    /// the window's thread before the change. Its open panel, if it has one, goes now and the plug-in is stopped at
    /// once (`Stop`): its generation ends, so what is queued for it and an opener still on its way are dropped, and
    /// the old module does not run on while its files are replaced. Its rows are withheld from the list as it was
    /// read (not shown, not opened) until a list read after this comes ([`Plugins::rescan`], which the store asks for
    /// once its step is done): the manifest of the old list never goes with a module of the new. With the outcome,
    /// whether no process of it is left: while one is, its files are not to be changed.
    pub fn withdraw(&mut self, id: &str) -> (Outcome, bool) {
        let at = self.scans;
        match self.withheld.iter_mut().find(|(w, _)| w == id) {
            Some(w) => w.1 = at,
            None => self.withheld.push((id.to_string(), at)),
        }
        // While it is known which row was selected: Enter that was pressed on it is for nothing else.
        self.answers.forget(id, &mut self.selected);
        if !self.answers.has_rows() {
            self.selected = None;
        }
        let open = self.open_plugin().is_some_and(|p| p.id == id);
        if open {
            log(&format!("plugin {id}: the store changes it while its panel is open; the panel closes and it is stopped"));
            self.end_within(if self.stays_open() { CLOSE_GRACE } else { Duration::ZERO });
        }
        self.withdraw_background(id);
        // Closed a moment ago and still in its close's grace: stopped now, before the store changes its files, and a
        // `Close` not yet begun is not begun. A program that still ran would go on, unseen, beside the new one.
        for (_, stop) in self.closing.iter().filter(|(w, _)| w == id) {
            if !stop.is_stopped() && !stop.is_gone(Duration::ZERO) {
                log(&format!("plugin {id}: the store changes it during its close's grace; stopped at once"));
            }
            stop.stop();
        }
        let stops: Vec<Stop> = self.closing.iter().filter(|(w, _)| w == id).map(|(_, stop)| stop.clone()).collect();
        let gone = all_gone(&stops, STOP_WITHIN);
        if !gone {
            log(&format!("plugin {id}: its process has not ended after {STOP_WITHIN:?}; the store is told, and changes none of its files"));
        }
        self.closing.retain(still_there);
        (Outcome { closed: open, rows_changed: true, ..Outcome::default() }, gone)
    }

    /// The selected plug-in row. `settled` is the session's word on its first pick (`View::first_is_settled`) as it
    /// is now: a row selected for a beginning only gives way to such a pick, also to one that is found later.
    pub fn selected(&self, settled: bool) -> Option<usize> {
        self.selected.filter(|_| !(self.yields && settled))
    }

    /// What the person selected, which gives way to nothing.
    pub fn set_selected(&mut self, selected: Option<usize>) {
        self.selected = selected;
        self.yields = false;
        self.answers.chose(selected);
    }

    /// The text of the box is now this, typed or put there by the program: an exact match, or a text that begins a
    /// keyword or a name, selects its plug-in's row (the first, as those come first); anything else leaves the
    /// session's selection.
    pub fn text_changed(&mut self, text: &str) {
        self.top = 0;
        self.answers.typing(text);
        let first = self.matches(text).into_iter().next();
        if first.as_ref().is_none_or(|m| m.on != MatchOn::Answer) {
            self.answers.lose_rows();
        }
        let first = first.filter(|m| m.begins);
        self.selected = first.as_ref().map(|_| 0);
        self.yields = first.is_some_and(|m| !m.exact);
    }

    /// The plug-ins as the session pins them, less those withheld.
    pub fn pinnable(&self) -> Vec<Extension> {
        let there = self.runtime.plugins().iter().filter(|p| !self.is_withheld(&p.id));
        there.map(|p| Extension { key: pin_key(&p.id), display: name_of(p).to_string().into(), aliases: &[], glyph: PLUGIN_GLYPH, leads: &[] }).collect()
    }

    /// The same, and the places a first install keeps: that of each plug-in which is not here yet, a press on it installing
    /// it ([`fetch`]), and the empty one ([`PIN_PLACE`]). A pin the person made of such a plug-in is none of them.
    pub fn pins(&self) -> Vec<Extension> {
        let mut all = self.pinnable();
        for (id, name, _) in settings::guide::PLUGINS[..settings::guide::PINNED].iter().filter(|(id, ..)| self.is_missing(id)) {
            all.push(Extension { key: place_key(id), display: trf!("{name} · 按一下安装", "{name} · Click to install").into(), aliases: &[], glyph: PLUGIN_GLYPH, leads: &[] });
        }
        all.push(Extension { key: EntryKey::new(PIN_PLACE), display: tr!("固定应用或扩展", "Pin an app or extension").into(), aliases: &[], glyph: PLUGIN_GLYPH, leads: &[] });
        all
    }

    /// Whether plug-in `id` is not here. One that is switched off is.
    fn is_missing(&self, id: &str) -> bool {
        !self.runtime.plugins().iter().any(|p| p.id == id)
            && !with_live(|l| l.found.iter().any(|f| f.id == id && f.plugin.is_ok())).unwrap_or(false)
    }

    /// What the plug-in of row `row` for `text` is pinned by; none for a row that is only an answer.
    pub fn key_of_row(&self, row: usize, text: &str) -> Option<EntryKey> {
        let m = self.matches(text).into_iter().nth(row).filter(|m| m.on != MatchOn::Answer)?;
        self.runtime.plugins().get(m.index).map(|p| pin_key(&p.id))
    }

    /// What the pin `key` of a plug-in, or a place among the pins, shows; `None` for one without an icon.
    pub fn pin_face(&self, key: &EntryKey) -> Option<Face> {
        match key.as_str().strip_prefix(PIN_PLACE) {
            Some("") => Some(Face::Place),
            Some(waits) => first_icon(waits).map(Face::Waits),
            None => self.icon(id_of(key)?).map(Face::Tile),
        }
    }

    /// The name of plug-in `id`, if it is here.
    pub fn name_of(&self, id: &str) -> Option<String> {
        self.runtime.plugins().iter().find(|p| p.id == id).map(|p| name_of(p).to_string())
    }

    /// The icon of plug-in `id`.
    pub fn icon(&self, id: &str) -> Option<Picture> {
        self.icons.get(id).cloned().flatten()
    }

    #[cfg(any(test, feature = "desktop-tests"))]
    pub fn lines(&self, text: &str, rows: usize, selected: Option<usize>, pinned: &[EntryKey]) -> Vec<SceneLine> {
        self.lines_for(text, self.matches(text), rows, selected, pinned)
    }

    /// Draw the `rows` in sight from the same matches that determined how many fit.
    pub(super) fn lines_for(&self, text: &str, found: Vec<Match>, rows: usize, selected: Option<usize>, pinned: &[EntryKey]) -> Vec<SceneLine> {
        let mut out = Vec::with_capacity(found.len().min(rows));
        let top = self.top.min(found.len().saturating_sub(rows));
        for (j, m) in found.into_iter().enumerate().skip(top).take(rows) {
            let Some(p) = self.runtime.plugins().get(m.index) else { continue };
            let (id, name) = (p.id.clone(), name_of(p).to_string());
            if let Some(line) = self.answer_line(&m, text, selected == Some(j), m.on != MatchOn::Answer && pinned.contains(&pin_key(&id))) {
                out.push(line);
                continue;
            }
            let icon = self.icon(&id);
            let mut name = Marked::plain(name);
            let mut second = Marked::plain(format!("{ROW_PREFIX}{}", m.keyword));
            if m.on == MatchOn::Name {
                name.marks = m.marks;
            } else {
                let shift = ROW_PREFIX.chars().count() as u32;
                second.marks = m.marks.iter().map(|k| k + shift).collect();
            }
            out.push(SceneLine::Row { selected: selected == Some(j), name, second: Some(second), flag: None, icon, pinned: pinned.contains(&pin_key(&id)) });
        }
        out
    }

    /// `text` as plug-in `index` takes it from the box: in one line, unless its manifest says that it has lines.
    fn in_lines_of(&self, index: usize, text: String) -> String {
        let lines = self.runtime.plugins().get(index).is_some_and(|p| p.lines);
        if lines { text } else { text.replace('\n', " ") }
    }

    /// [`Plugins::open_pasted`] where nothing was pasted.
    #[cfg(test)]
    pub fn open_row(&mut self, row: usize, text: &str) -> Option<String> {
        self.open_pasted(row, text, text)
    }

    /// Return the same initial input to the edit box that the plug-in receives. One without a panel runs then, and none is
    /// open ([`Plugins::is_open`]). The rows are those of `text`, as the box has it in one line; `pasted` is the same with the
    /// line breaks it was pasted with.
    pub fn open_pasted(&mut self, row: usize, text: &str, pasted: &str) -> Option<String> {
        let m = self.matches(text).into_iter().nth(row)?;
        let from = self.opens_from(&m, text);
        // An answer is to the text in the box: a plug-in without lines is given that very one.
        let lines = self.runtime.plugins().get(m.index).is_some_and(|p| p.lines);
        let typed = if from.said.is_some() && !lines { text } else { pasted };
        let input = match m.on {
            MatchOn::Answer if from.attached => self.answers.along().unwrap_or_default().to_string(),
            MatchOn::Amount | MatchOn::Answer => typed.trim().to_string(),
            _ if m.pass_rest => rest_of(self.runtime.plugins(), typed),
            _ => String::new(),
        };
        let input = self.in_lines_of(m.index, input);
        self.open_from(m.index, &input, from).then_some(input)
    }

    /// The plug-in Ctrl+Enter gives the typed text while no panel is open, less those withheld.
    pub fn asked(&self) -> Option<&Plugin> {
        let plugins = self.runtime.plugins();
        self.asked_index().and_then(|i| plugins.get(i))
    }

    fn asked_index(&self) -> Option<usize> {
        if self.open.is_some() {
            return None;
        }
        let plugins = self.runtime.plugins();
        asked(plugins).find(|i| !self.is_withheld(&plugins[*i].id))
    }

    /// Opens [`Plugins::asked`] with the whole text, less a question mark at its beginning, and returns
    /// what the plug-in was given, as [`Plugins::open_row`] does.
    pub fn ask(&mut self, text: &str) -> Option<String> {
        let index = self.asked_index()?;
        let text = text.trim();
        let input = text.strip_prefix(ASK_MARKS).unwrap_or(text).trim_start().to_string();
        let input = self.in_lines_of(index, input);
        self.open_index(index, &input).then_some(input)
    }

    /// Opens plug-in `id` with this typed for it.
    pub fn open_named(&mut self, id: &str, input: &str) -> bool {
        self.runtime.plugins().iter().position(|p| p.id == id).is_some_and(|index| self.open_index(index, input))
    }

    /// The plug-ins' own icons, by id.
    pub fn icons(&self) -> HashMap<String, Picture> {
        self.icons.iter().filter_map(|(id, icon)| Some((id.clone(), icon.clone()?))).collect()
    }

    fn open_index(&mut self, index: usize, rest: &str) -> bool {
        self.open_from(index, rest, answers::OpensFrom::default())
    }

    fn open_from(&mut self, index: usize, rest: &str, from: answers::OpensFrom) -> bool {
        self.close();
        let Some(plugin) = self.runtime.plugins().get(index) else { return false };
        let id = plugin.id.clone();
        if self.is_withheld(&id) {
            log(&format!("plugin {id}: being changed by the store; not opened until the plug-ins are read again"));
            return false;
        }
        // One with settings of its own, that shows files or has answers, has a single process for those and its panel.
        let (panel, goes_on) = (plugin.opens_panel(), plugin.background || plugin.settings || plugin.previews || plugin.answers.is_some() || !plugin.opens_panel());
        self.gens += 1;
        let gen = self.gens;
        // Before this panel's plug-in reads its record: a save of an earlier one is on disk by then or not done.
        self.newest.entry(id.clone()).or_default().store(gen, Ordering::Release);
        let books = Arc::new(Books::default());
        if panel {
            // The generation is live before the loop can end it.
            self.live.store(gen, Ordering::Release);
        }
        let started = if goes_on {
            self.open_background(index, gen, &books, from.said)
        } else {
            let status = Arc::new(Status { watch: self.watch_for(plugin), ..Status::default() });
            let started = self.start_loop(index, gen, &books, status.clone()).map(|(calls, stop)| (0, calls, stop));
            if started.is_none() {
                self.could_not_start(&status, 1);
            }
            started
        };
        let Some((run, calls, stop)) = started else {
            log(&format!("plugin {id}: could not be opened"));
            self.live.store(0, Ordering::Release);
            return false;
        };
        log(&format!("plugin {id}: opened"));
        self.selected = None;
        if !panel {
            if !rest.is_empty() {
                let _ = calls.send(Call::Input(rest.to_string()));
            }
            return true;
        }
        // One that has no panel came back above, and is no open one that closes either.
        debug_assert!(!calls.status.alone);
        self.news.push(News::did(&calls.status.watch, Did::PanelOpened));
        self.open = Some(Open {
            gen,
            index,
            run,
            calls: Some(calls),
            stop,
            books,
            busy: 1,
            tree: None,
            stood: 0.0,
            own: None,
            tree_number: 0,
            input: rest.to_string(),
            typed: 0,
            files: HashMap::new(),
            sent: HashMap::new(),
            newest: HashMap::new(),
            next_job: 1,
            decoded: HashMap::new(),
            decoding: Vec::new(),
            notice: None,
            attached: from.attached,
            asking: None,
        });
        if !rest.is_empty() {
            self.call(Call::Input(rest.to_string()));
            self.entered();
        }
        true
    }

    /// Starts plug-in `index` on a thread of its own, opened for generation `gen`, or only running (0).
    fn start_loop(&mut self, index: usize, gen: u64, books: &Arc<Books>, status: Arc<Status>) -> Option<(Calls, Stop)> {
        let id = self.runtime.plugins().get(index)?.id.clone();
        let opener = self.runtime.opener(&id)?;
        let keeper = self.runtime.keeper(&id);
        let app = self.runtime.plugins().get(index)?.app.clone().zip(self.system.services.as_ref().map(|s| s.apps.clone()));
        let newest = self.newest.entry(id.clone()).or_default().clone();
        let edited = self.edited.entry(id.clone()).or_default().clone();
        let stop = Stop::default();
        self.closing.retain(still_there);
        let before = self.closing.iter().filter(|(w, _)| *w == id).map(|(_, stop)| stop.clone()).collect();
        let (to, rx) = mpsc::channel::<Call>();
        let calls = Calls { to, status: status.clone() };
        self.alive.fetch_add(1, Ordering::AcqRel);
        let mut plugin_loop = PluginLoop {
            gen,
            status,
            id: id.clone(),
            books: books.clone(),
            opener: Some(opener),
            keeper,
            app,
            account: self.runtime.plugins().get(index).and_then(account_of),
            stop: stop.clone(),
            dark: self.dark,
            before,
            looks: Some(calls.clone()),
            calls: rx,
            came: 0,
            back: self.results_to.clone(),
            news: self.told.clone(),
            under_way: self.looks.clone(),
            wake: self.wake.clone(),
            live: self.live.clone(),
            newest,
            edited,
            own: own::OwnLoop::default(),
            running: None,
            latest: Latest::default(),
            waiting: VecDeque::new(),
            owed: 0,
            look: false,
            looked: false,
            untaken: false,
            unheard: false,
            asked: 0,
            answered: 0,
            question: None,
            undecided: false,
            opening: false,
            closing: false,
            fault: None,
            ended: false,
            strip_pictures: Made::default(),
            around: Made::default(),
            _alive: Alive(self.alive.clone()),
        };
        let started = self.runner.run(format!("plugin {id}"), move |block| plugin_loop.turn(block));
        if started {
            self.courses.remove(&id);
        }
        started.then_some((calls, stop))
    }

    /// Asks for a pass for the plug-in whose panel is `gen`, or whose process is `run`. Where the person has not allowed it yet,
    /// the panel asks them if it is to `ask`.
    fn pass(&mut self, gen: u64, run: u64, request: RequestId, ask: bool) {
        let open = self.open_plugin().filter(|_| self.open.as_ref().is_some_and(|o| o.gen == gen));
        let Some(plugin) = open.or_else(|| self.background.plugin(run)) else { return };
        let (id, stands) = (plugin.id.clone(), account_of(plugin));
        let outcome = match stands {
            Some(AccountState::Ready) => {
                let Some((leave, lend)) = settings::lend_account(&id) else { return self.lent(gen, run, request, PassOutcome::Out, Vec::new(), None) };
                let (back, wake, mut once) = (self.results_to.clone(), self.wake.clone(), Some(lend));
                let started = self.runner.run("plugin pass".into(), move |_| {
                    if let Some(lend) = once.take() {
                        let (outcome, pass) = match lend() {
                            Lent::Pass { pass, seconds } => (PassOutcome::Granted { seconds }, pass.into_bytes()),
                            Lent::Again => (PassOutcome::Again, Vec::new()),
                            Lent::Gone => (PassOutcome::Out, Vec::new()),
                            Lent::Unavailable => (PassOutcome::Unavailable, Vec::new()),
                            Lent::Unreachable => (PassOutcome::Unreachable, Vec::new()),
                        };
                        if back.send(Back::Lent { gen, run, leave: leave.clone(), request, outcome, pass }).is_ok() {
                            wake();
                        }
                    }
                    Turn::Ended
                });
                if started {
                    self.pending += 1;
                    return;
                }
                PassOutcome::Unreachable
            }
            Some(AccountState::Ask) => match self.open.as_mut().filter(|o| ask && o.gen == gen) {
                Some(open) => {
                    log(&format!("plugin {id}: asks to use the account"));
                    open.asking.get_or_insert_with(|| Asking { since: Instant::now(), requests: Vec::new() }).requests.push(request);
                    return;
                }
                None => PassOutcome::Declined,
            },
            Some(AccountState::Out | AccountState::Waiting) | None => PassOutcome::Out,
        };
        self.lent(gen, run, request, outcome, Vec::new(), None);
    }

    /// The answer to a pass, for whoever asked. A panel closed since is answered by then.
    fn lent(&mut self, gen: u64, run: u64, request: RequestId, outcome: PassOutcome, pass: Vec<u8>, leave: Option<settings::AccountLeave>) {
        let call = Call::Pass { request, outcome, pass, leave };
        if self.open.as_ref().is_some_and(|o| o.gen == gen || run != 0 && o.run == run) {
            self.call(call);
        } else if run != 0 {
            self.background.tell_one(run, call);
        }
    }

    /// The person's answer to the question; the passes that waited for it are got, or not.
    fn answer(&mut self, yes: bool) {
        let Some(plugin) = self.open_plugin().map(|p| (p.id.clone(), name_of(p).to_string())) else { return };
        let Some(open) = self.open.as_mut() else { return };
        let (gen, run) = (open.gen, open.run);
        let Some(asking) = open.asking.take() else { return };
        log(&format!("plugin {}: {} to use the account", plugin.0, if yes { "allowed" } else { "not allowed" }));
        if yes {
            settings::allow_account(&plugin.0, &plugin.1);
        }
        for request in asking.requests {
            match yes {
                true => self.pass(gen, run, request, false),
                false => self.lent(gen, run, request, PassOutcome::Declined, Vec::new(), None),
            }
        }
    }

    /// How the account stands may have changed: each plug-in that uses it is told, and a question that there is nothing left to
    /// ask is over.
    fn account_changed(&mut self) {
        for (run, id) in self.background.others(self.open.as_ref().map_or(0, |o| o.run)) {
            if let Some(account) = self.runtime.plugins().iter().find(|p| p.id == id).and_then(account_of) {
                self.background.tell_one(run, Call::Account(account));
            }
        }
        let Some(account) = self.open_plugin().and_then(account_of) else { return };
        self.call(Call::Account(account));
        let over = self.open.as_mut().filter(|_| account != AccountState::Ask).and_then(|o| Some((o.gen, o.run, o.asking.take()?)));
        if let Some((gen, run, asking)) = over {
            for request in asking.requests {
                self.pass(gen, run, request, false);
            }
        }
    }

    /// What the panel shows in the plug-in's place while the person is asked. Each line fits the panel's width: the height is
    /// worked out without knowing how a text wraps ([`plugin_panel::wanted_height`]), and the answers are to be in sight.
    fn question(&self) -> Option<Tree> {
        self.open.as_ref()?.asking.as_ref()?;
        let plugin = in_width(name_of(self.open_plugin()?), 24);
        let account = in_width(&settings::account_name().unwrap_or_default(), 40);
        let text = |id: &str, text: String, style| Node { id: id.into(), kind: Kind::Text { text, style } };
        let button = |id: &str, label: &str, strong| Node { id: id.into(), kind: Kind::Button { label: label.into(), enabled: true, strong } };
        let children = vec![
            text("account/title", trf!("允许「{plugin}」用你的账号发文件吗？", "Allow “{plugin}” to send files with your account?"), TextStyle::Title),
            text("account/may", trf!("账号：{account}（yohaneowo.com）\n它可以用这个账号发文件，查看和删除用这个账号发过的文件。", "Account: {account} (yohaneowo.com)\nIt can send files with this account, and view and delete files sent with it."), TextStyle::Body),
            text("account/note", tr!("它得不到你的登录信息、名称和头像。你可以随时在账号页收回。", "It doesn’t get your sign-in information, name, or picture.\nYou can remove its access at any time on the Account page.").into(), TextStyle::Hint),
            Node { id: "account/answers".into(), kind: Kind::Row { children: vec![button(REFUSE, tr!("不允许", "Don’t Allow"), true), button(ALLOW, tr!("允许", "Allow"), false)] } },
        ];
        Some(Tree { root: Node { id: "account/question".into(), kind: Kind::Column { children } } })
    }

    /// A call to the open plug-in's thread. Nothing once the plug-in has stopped.
    fn call(&mut self, call: Call) {
        let Some(open) = self.open.as_mut() else { return };
        let Some(calls) = open.calls.as_ref() else { return };
        if calls.send(call).is_ok() {
            open.busy += 1;
        }
    }

    /// The program's look is dark, or not: an open plug-in is told, and one opened later starts with it.
    pub fn set_dark(&mut self, dark: bool) {
        if std::mem::replace(&mut self.dark, dark) != dark {
            self.call(Call::Theme(dark));
            self.background.tell(|| Call::Theme(dark), self.open.as_ref().map_or(0, |o| o.run));
        }
    }

    /// The interface went over to `language`: every plug-in that runs is told. One started later begins with it.
    pub fn set_language(&mut self, language: Lang) {
        self.call(Call::Language(language));
        self.background.tell(|| Call::Language(language), self.open.as_ref().map_or(0, |o| o.run));
    }

    /// The text of the box while the panel is open: the plug-in's input.
    pub fn input(&mut self, text: &str) -> Outcome {
        if let Some(open) = self.open.as_mut() {
            // The text the panel was opened with comes once more as the box takes it.
            open.typed += u64::from(open.input != text);
            open.input = text.to_string();
        }
        self.call(Call::Input(text.to_string()));
        Outcome::default()
    }

    /// Enter in the box while the panel is open. Its text is the one last told as [`Plugins::input`], since both come in the
    /// order of the person's keys: the box itself may hold what was typed after them by now. True when it answered the question
    /// in the panel's place instead, with no.
    pub fn entered(&mut self) -> bool {
        let Some(open) = &self.open else { return false };
        if open.asking.is_some() {
            self.answer(false);
            return true;
        }
        let (text, tree, typed) = (open.input.clone(), open.tree_number, open.typed);
        self.call(Call::Event { event: pui::Event::Entered { text }, tree, typed });
        false
    }

    /// What the person did in the panel. Checked against the tree on screen first: an event for a component that
    /// went, changed kind or was disabled, or a drop on a zone that went, is dropped here; the plug-in's thread checks
    /// the event again against the latest tree before the session gets it. The paths of a drop are looked at on the
    /// I/O thread, which hands the files the zone takes to the plug-in's thread.
    pub fn panel_event(&mut self, event: PanelEvent) -> Outcome {
        let Some(open) = self.open.as_ref() else { return Outcome::default() };
        if let Some(asking) = &open.asking {
            match &event {
                PanelEvent::Component(pui::Event::Clicked { id }) if id == REFUSE => self.answer(false),
                PanelEvent::Component(pui::Event::Clicked { id }) if id == ALLOW && asking.since.elapsed() >= READ_FIRST => self.answer(true),
                _ => {}
            }
            // What was typed in the plug-in's own panel just before is its to hear.
            if !matches!(event, PanelEvent::Component(pui::Event::Changed { .. } | pui::Event::Slid { .. })) {
                return Outcome::default();
            }
        }
        let Some(open) = self.open.as_ref() else { return Outcome::default() };
        let Some(tree) = open.tree.clone() else { return Outcome::default() };
        let stamp = Stamp { gen: open.gen, tree: open.tree_number, typed: open.typed };
        let running = open.calls.is_some();
        match event {
            PanelEvent::Component(e) => {
                if !event_fits(&tree, &e) {
                    log(&format!("plugin {}: an event no longer fits the panel; not handed on", self.open_id_or_empty()));
                    return Outcome::default();
                }
                let typed = stamp.typed + u64::from(matches!(e, pui::Event::Changed { .. }));
                if let Some(open) = self.open.as_mut() {
                    open.typed = typed;
                }
                self.call(Call::Event { event: e, tree: stamp.tree, typed });
            }
            PanelEvent::Dropped { id, paths } => {
                let Some(Kind::DropZone { accept, multiple, .. }) = tree.find(&id).map(|n| &n.kind) else { return Outcome::default() };
                if running {
                    let work = Work::Drop { zone: id, paths, accept: accept.clone(), multiple: *multiple };
                    self.submit(IoJob { stamp, work });
                }
            }
        }
        Outcome::default()
    }

    /// What Esc does in the open panel in place of closing it: the action that has the key. None where there is none that is enabled, while the
    /// person is asked something in the panel's place, and once the plug-in stopped, which could do nothing.
    pub fn on_esc(&self) -> Option<PanelEvent> {
        let open = self.open.as_ref().filter(|o| o.asking.is_none() && o.calls.is_some())?;
        let (id, action) = open.tree.as_ref()?.esc_action()?;
        Some(PanelEvent::Component(pui::Event::Acted { id: id.into(), action: action.id.clone() }))
    }

    /// The person closes the panel (Esc, Backspace on the empty box, the ×, Alt+F4): the session's generation ends at
    /// once (nothing queued for it is carried out), a plug-in at work is stopped at once, and an idle one is told
    /// `Close` and stopped if it is not done in [`CLOSE_GRACE`] (at once when the grace's thread cannot start). What the
    /// panel held goes now. Nothing when none is open. A plug-in kept in the background is told, at work or not, and goes
    /// on.
    pub fn close(&mut self) {
        let Some(open) = self.open.as_ref() else { return };
        let id = self.open_id_or_empty();
        match &open.calls {
            Some(_) if self.stays_open() => {
                log(&format!("plugin {id}: its panel closed"));
                self.end_within(CLOSE_GRACE);
            }
            Some(calls) if open.busy == 0 => {
                let told = calls.send(Call::Close).is_ok();
                log(&format!("plugin {id}: closed"));
                self.end_within(if told { CLOSE_GRACE } else { Duration::ZERO });
            }
            calls => {
                log(&format!("plugin {id}: closed{}", if calls.is_some() { " while at work; stopped" } else { "" }));
                self.end();
            }
        }
        // One that is to stay from now on, but had been opened for its panel alone, is started again for good.
        self.tend();
    }

    /// Whether the open panel's plug-in goes on without it.
    fn stays_open(&self) -> bool {
        self.open.as_ref().is_some_and(|o| o.calls.is_some() && self.background.stays(o.run))
    }

    /// The panel goes and the plug-in is stopped, without a word to it.
    fn end(&mut self) {
        self.end_within(Duration::ZERO);
    }

    /// The panel goes, and the plug-in is stopped if it has not ended after `grace`. With some grace, one kept in the
    /// background goes on.
    fn end_within(&mut self, grace: Duration) {
        let id = self.open_id_or_empty();
        let stays = self.stays_open();
        let Some(open) = self.open.take() else { return };
        self.live.store(0, Ordering::Release);
        if let Some(calls) = &open.calls {
            let leaves = stays && !grace.is_zero();
            if leaves {
                self.news.push(News::did(&calls.status.watch, Did::PanelClosed));
                let _ = calls.send(Call::Leave);
                return;
            }
            self.let_go_of(&calls.status, Did::Ended);
            self.background.forget(open.run);
            if open.run != 0 {
                self.reset_preview(&id);
            }
        }
        self.stop_after(&id, open.stop, grace);
    }

    /// The process ends within `grace`, or is stopped then.
    fn stop_after(&mut self, id: &str, stopped: Stop, grace: Duration) {
        self.closing.retain(still_there);
        self.closing.push((id.to_string(), stopped.clone()));
        if grace.is_zero() {
            return stopped.stop();
        }
        let stop = stopped.clone();
        let started = self.runner.run("plugin close".into(), move |block| {
            if block {
                std::thread::sleep(grace);
            }
            stop.stop();
            Turn::Ended
        });
        if !started {
            stopped.stop();
            log(&format!("plugin {id}: the grace for its close could not start; stopped at once"));
        }
    }

    /// The installed plug-ins changed (the store installed, removed, switched one off or on): they are read again
    /// (`plugins/` and `disabled.txt`) on a thread of their own, and [`Plugins::poll`] takes the new list with
    /// `rows_changed`. A plug-in removed or switched off whose panel is open has its panel closed and is stopped
    /// then (its generation ends). `false` for a fixed list, or when the thread could not start.
    pub fn rescan(&mut self) -> bool {
        let Some(scan) = self.scan.clone() else { return false };
        self.scans += 1;
        let (number, back, wake) = (self.scans, self.results_to.clone(), self.wake.clone());
        let mut once = Some(scan);
        self.runner.run("plugin scan".into(), move |_| {
            if let Some(scan) = once.take() {
                let runtime = scan();
                let icons = icons_of(&*runtime);
                if back.send(Back::Scanned { scan: number, runtime, icons }).is_ok() {
                    wake();
                }
            }
            Turn::Ended
        })
    }

    /// The plug-ins read again take the old ones' place. The open panel's plug-in, if it is still among them as it
    /// was, keeps its panel and its session's generation (its requests on their way are its session's, which goes
    /// on), whatever keywords the person gave it since; if it was removed, switched off or updated (its manifest is
    /// another), the panel goes, the generation ends and the plug-in is stopped at once: the old module does not run
    /// on, and the next open starts the new one.
    fn replace(&mut self, runtime: Box<dyn Runtime>, icons: HashMap<String, Option<Picture>>) -> Outcome {
        let outcome = self.replace_list(runtime, icons);
        self.background.read = true;
        self.tend();
        outcome
    }

    fn replace_list(&mut self, runtime: Box<dyn Runtime>, icons: HashMap<String, Option<Picture>>) -> Outcome {
        let was = self.open_plugin().cloned();
        let open_id = was.as_ref().map(|p| p.id.clone());
        self.runtime = runtime;
        self.icons = icons;
        self.selected = None;
        log(&format!("plugins: read again; {} installed", self.runtime.plugins().len()));
        let Some(id) = open_id else { return Outcome { rows_changed: true, ..Outcome::default() } };
        match self.runtime.plugins().iter().position(|p| p.id == id) {
            Some(index) if was.as_ref().is_some_and(|w| !same_installation(w, &self.runtime.plugins()[index])) => {
                log(&format!("plugin {id}: updated while its panel was open; the panel closes and the old one is stopped"));
                self.end();
                Outcome { closed: true, rows_changed: true, ..Outcome::default() }
            }
            Some(index) => {
                if let Some(o) = self.open.as_mut() {
                    o.index = index;
                }
                Outcome { rows_changed: true, ..Outcome::default() }
            }
            None => {
                log(&format!("plugin {id}: removed or switched off while its panel was open; the panel closes and it is stopped"));
                self.end();
                Outcome { closed: true, rows_changed: true, ..Outcome::default() }
            }
        }
    }

    /// The panel's picture for the window while one is open: the plug-in's tree, or 正在打开插件… until it comes.
    pub fn panel_scene(&self) -> Option<PanelScene> {
        let open = self.open.as_ref()?;
        if let Some(question) = self.question() {
            return Some(PanelScene { tree: Rc::new(question), pictures: Vec::new(), notice: None, wide: self.wide, room: None, least: 0.0 });
        }
        // Where the plug-in's window is gone, as with one that stopped, the keys are nobody's.
        let Some(tree) = open.tree.clone().filter(|t| !t.is_window() || self.window().is_some()) else {
            let text = if open.calls.is_some() && open.tree.is_none() { STARTING.s() } else { "" };
            let root = Node { id: "starting".into(), kind: Kind::Text { text: text.into(), style: TextStyle::Hint } };
            return Some(PanelScene { tree: Rc::new(Tree { root }), pictures: Vec::new(), notice: open.notice.clone(), wide: self.wide, room: None, least: 0.0 });
        };
        let mut pictures = Vec::new();
        collect_pictures(&tree.root, &mut |k| {
            let found = match k {
                pui::Picture::Sent { picture } => open.sent.get(&picture).map(|(p, _, _)| p.clone()),
                pui::Picture::File { file } => open.decoded.get(&file).and_then(|d| d.as_ref()).map(|(p, _)| p.clone()),
            };
            if let Some(p) = found {
                if !pictures.iter().any(|(x, _)| *x == k) {
                    pictures.push((k, p));
                }
            }
        });
        Some(PanelScene { tree, pictures, notice: open.notice.clone(), wide: self.wide, room: None, least: open.stood })
    }

    /// The plug-in's own window that is the open panel, if it is one, still there and not in the place of a question.
    pub fn window(&self) -> Option<Hosted> {
        self.open.as_ref().filter(|o| o.calls.is_some() && o.asking.is_none())?.own.filter(|w| w.is_there())
    }

    /// The window is so wide with the open panel, in logical units: said before [`Plugins::poll`], which may bring a tree.
    pub fn set_wide(&mut self, wide: f32) {
        self.wide = wide;
    }

    /// Whether the open panel's plug-in asked for a large one, from the moment it opens.
    pub fn is_large(&self) -> bool {
        self.open_plugin().is_some_and(|p| p.large)
    }

    /// Whether the open panel's plug-in takes line breaks in the box.
    pub fn takes_lines(&self) -> bool {
        self.open_plugin().is_some_and(|p| p.lines)
    }

    /// A tree came: how high the panel is with it is remembered, for one after it that is to stay as high.
    fn stand(&mut self) {
        let high = self.panel_height(None, self.wide).unwrap_or(0.0);
        if let Some(open) = self.open.as_mut() {
            open.stood = high;
        }
    }

    /// The height the open panel asks for under the input row, in logical units, in a window so `wide`; a large one has `room`
    /// for it.
    pub fn panel_height(&self, room: Option<f32>, wide: f32) -> Option<f32> {
        self.panel_scene().map(|s| plugin_panel::wanted_height(&PanelScene { room, wide, ..s }))
    }

    /// What the plug-ins' threads sent back: the plug-in's steps carried out, each read and write answered, each
    /// picture kept for the panel. `None` when nothing came back; otherwise what it did to the panel.
    pub fn poll(&mut self) -> Option<Outcome> {
        let mut any = false;
        let mut outcome = Outcome::default();
        while let Ok(back) = self.results.try_recv() {
            any = true;
            let o = self.take(back);
            outcome = outcome.and(o);
        }
        any |= self.background.take_shows();
        // Also when the process they were in is over, which the pages say.
        if self.take_own() | std::mem::take(&mut self.own_news) {
            (any, outcome.own_changed) = (true, true);
        }
        if self.take_preview() {
            (any, outcome.preview_changed) = (true, true);
        }
        if outcome.closed {
            self.end_idle();
            self.tend();
        }
        any.then_some(outcome)
    }

    /// What the plug-ins that opened since the last time are pinned and recent by, in their order. One that could not be
    /// started is none of them, nor one that runs for its settings, its answers or in the background.
    pub fn take_opened(&mut self) -> Vec<EntryKey> {
        self.opened.drain(..).map(|id| pin_key(&id)).collect()
    }

    fn take(&mut self, back: Back) -> Outcome {
        match back {
            Back::Io(done) => self.take_io(done),
            Back::Scanned { scan, runtime, icons } => {
                if scan != self.scans {
                    return Outcome::default();
                }
                // A list read after the store's change: what it withheld before is shown as this list has it.
                self.withheld.retain(|(_, at)| *at >= scan);
                self.background.scan = scan;
                self.replace(runtime, icons)
            }
            Back::Said { run, text } => {
                self.said(run, &text);
                Outcome::default()
            }
            Back::Opened { id } => {
                self.opened.push(id);
                Outcome::default()
            }
            Back::Over { run, fault } => {
                let outcome = self.over(run, fault);
                self.follow_preview();
                outcome
            }
            Back::Preview(moment) => {
                self.preview_moment(moment);
                Outcome::default()
            }
            Back::Answered { ticket, said } => Outcome { answers: self.answered(ticket, said), ..Outcome::default() },
            Back::Stay { run, on, asked } => {
                self.background.asked(run, on, asked);
                Outcome::default()
            }
            Back::Services => {
                self.call(Call::Services);
                self.background.tell(|| Call::Services, self.open.as_ref().map_or(0, |o| o.run));
                Outcome::default()
            }
            Back::Account => {
                self.account_changed();
                Outcome::default()
            }
            Back::Wants { run, request } => {
                self.pass(0, run, request, false);
                Outcome::default()
            }
            Back::Lent { gen, run, leave, request, outcome, pass } => {
                self.pending = self.pending.saturating_sub(1);
                self.lent(gen, run, request, outcome, pass, Some(leave));
                Outcome::default()
            }
            Back::Troubles(troubles) => {
                self.tell(troubles);
                Outcome::default()
            }
            Back::Due { run } => {
                self.start_again(run);
                Outcome::default()
            }
            Back::Plugin { gen, calls, result } => {
                let Some(o) = self.open.as_mut().filter(|o| o.gen == gen && o.calls.is_some()) else { return Outcome::default() };
                o.busy = o.busy.saturating_sub(calls);
                // Before it is carried out: a plug-in that is over by then does not read it, and that is no failure.
                let _ = o.calls.as_ref().map(|c| c.send(Call::Taken));
                match result {
                    Ok(steps) => {
                        let mut outcome = Outcome::default();
                        for step in steps {
                            outcome = outcome.and(self.act(step));
                            if outcome.closed {
                                return outcome;
                            }
                        }
                        // The answers the session took let their counts go: dropped files waiting to be decoded may
                        // start now.
                        self.want_pictures();
                        outcome
                    }
                    Err(fault) => {
                        self.panel_ended(&fault);
                        self.fault(fault)
                    }
                }
            }
        }
    }

    /// The plug-in stopped, and its generation with it. Out of time, gone on its own or not started, the panel stays to
    /// say so (and so does a stop the program made while the panel stayed), and what was on its way for it is let go;
    /// any other fault closes it.
    fn fault(&mut self, fault: Fault) -> Outcome {
        let id = self.open_id_or_empty();
        let text = match fault {
            Fault::Time => TIMED_OUT,
            Fault::Cancelled => CANCELLED,
            Fault::Exited => EXITED,
            Fault::Launch(_) => NOT_STARTED,
            Fault::Host(why) => {
                log(&format!("plugin {id}: stopped; {why:?}"));
                // It is over: whether it is started again is not the panel's to say.
                if let Some(o) = self.open.as_mut() {
                    o.halt();
                }
                self.end();
                return Outcome { closed: true, ..Outcome::default() };
            }
        };
        log(&format!("plugin {id}: stopped; {fault:?}"));
        self.live.store(0, Ordering::Release);
        if let Some(o) = self.open.as_mut() {
            o.halt();
            o.notice = Some(Notice { text: text.into(), level: Level::Error });
        }
        Outcome::default()
    }

    /// One result of the I/O or HTTP thread. A result of a generation that is not the open session's live one is
    /// dropped, and what it held with it. Whatever came back may have let counts go (a file written, an answer
    /// smaller than its request's body, a picture decoded or dropped): the dropped files waiting to be decoded are
    /// looked at again after it.
    fn take_io(&mut self, done: Done) -> Outcome {
        self.pending = self.pending.saturating_sub(1);
        let Done { stamp, out } = done;
        if matches!(out, Out::Skipped) {
            return Outcome::default();
        }
        let id = self.open_id_or_empty();
        let Some(o) = self.open.as_mut().filter(|o| o.gen == stamp.gen && o.calls.is_some()) else { return Outcome::default() };
        match out {
            Out::Skipped => {}
            // The answers hold their counts until the session took them.
            Out::Read { request, outcome, bytes, held } => self.call(Call::FileRead { request, outcome, bytes, held: Some(held) }),
            Out::Written { request, outcome } => self.call(Call::Written { request, outcome }),
            Out::Http { request, outcome, body, held } => self.call(Call::Http { request, outcome, body, held: Some(held) }),
            Out::Tool { request, outcome, result, held } => self.call(Call::Tool { request, outcome, result, held: Some(held) }),
            Out::File { file, picture } => {
                if o.decoding.contains(&file) {
                    o.decoding.retain(|f| *f != file);
                    // A picture the tree stopped showing while it was decoded is let go at once.
                    if o.tree.as_ref().is_some_and(|t| names(t, pui::Picture::File { file })) {
                        o.decoded.insert(file, picture);
                    }
                }
            }
            Out::Sent { job, picture, decoded } => {
                // A newer decode of the same picture is on its way: this one's result is out of date.
                if o.newest.get(&picture) == Some(&job) {
                    o.newest.remove(&picture);
                    match decoded {
                        Some((p, held)) => {
                            // Fresh while no tree that shows it has come: the tree on screen may already be that tree.
                            let shown = o.tree.as_ref().is_some_and(|t| names(t, pui::Picture::Sent { picture }));
                            o.sent.insert(picture, (p, !shown, held));
                        }
                        None => log(&format!("plugin {id}: picture {} is not a picture it may send; not shown", picture.0)),
                    }
                }
            }
            Out::Dropped { zone, files } => {
                if !files.is_empty() {
                    log(&format!("plugin {id}: {} file(s) dropped on {zone}", files.len()));
                    self.call(Call::Drop { zone, files, tree: stamp.tree, typed: stamp.typed });
                }
            }
        }
        self.want_pictures();
        Outcome::default()
    }

    /// A job for the plug-ins' I/O loop, which starts with the first. `false` when it could not be handed over.
    fn submit(&mut self, job: IoJob) -> bool {
        if self.worker.is_none() {
            let (jobs, rx) = mpsc::channel();
            self.worker = self.start_worker("plugin-io", &Arc::new(Mutex::new(rx)), true).then_some(jobs);
        }
        let Some(w) = self.worker.as_ref() else { return false };
        if w.send(job).is_err() {
            self.worker = None;
            return false;
        }
        self.pending += 1;
        true
    }

    /// A request for the plug-ins' HTTP loops. One more loop starts with each request until there are
    /// [`MAX_REQUESTS`], as many as a plug-in may have on their way, so no request waits for another; a loop that
    /// cannot start leaves its request to the others. `false` when there is none to hand it to.
    fn submit_http(&mut self, job: IoJob) -> bool {
        let running = self.http.take().and_then(|h| h.shared.upgrade().map(|shared| (h.jobs, shared, h.started)));
        let (jobs, shared, mut started) = running.unwrap_or_else(|| {
            let (jobs, rx) = mpsc::channel();
            (jobs, Arc::new(Mutex::new(rx)), 0)
        });
        if started < MAX_REQUESTS && self.start_worker("plugin-http", &shared, false) {
            started += 1;
        }
        if started == 0 || jobs.send(job).is_err() {
            return false;
        }
        self.http = Some(HttpLoops { jobs, shared: Arc::downgrade(&shared), started });
        self.pending += 1;
        true
    }

    fn start_worker(&self, name: &str, jobs: &Arc<Jobs>, com: bool) -> bool {
        let turn = worker(jobs.clone(), self.live.clone(), self.results_to.clone(), self.wake.clone(), self.system.clone());
        self.runner.run_in(name.into(), com, turn)
    }

    /// The dropped files the tree shows as pictures and that are not decoded yet: as many as the limits let start
    /// now, each counted as the largest a decode gives until it is done; the rest wait for those to come back or for
    /// pictures to go. None once the plug-in stopped.
    fn want_pictures(&mut self) {
        let Some(o) = self.open.as_ref() else { return };
        if o.calls.is_none() {
            return;
        }
        let Some(tree) = o.tree.clone() else { return };
        let stamp = Stamp { gen: o.gen, tree: o.tree_number, typed: o.typed };
        let mut wanted = Vec::new();
        collect_pictures(&tree.root, &mut |k| {
            if let pui::Picture::File { file } = k {
                if !wanted.contains(&file) {
                    wanted.push(file);
                }
            }
        });
        for file in wanted {
            let Some(o) = self.open.as_mut() else { return };
            if o.decoded.contains_key(&file) || o.decoding.contains(&file) {
                continue;
            }
            let Some((path, size)) = o.files.get(&file).cloned() else {
                // Not a file dropped on this panel: nothing to show.
                o.decoded.insert(file, None);
                continue;
            };
            if size > MAX_PICTURE_FILE {
                o.decoded.insert(file, None);
                continue;
            }
            if o.decoding.len() >= MAX_DECODING {
                return;
            }
            let Some(held) = o.books.take(Hold::Picture, DECODE_RESERVE) else { return };
            o.decoding.push(file);
            if !self.submit(IoJob { stamp, work: Work::File { file, path, held } }) {
                if let Some(o) = self.open.as_mut() {
                    o.decoding.retain(|f| *f != file);
                    o.decoded.insert(file, None);
                }
            }
        }
    }

    /// One step of the plug-in's, carried out. Reads, writes, decodes and 打开所在文件夹 go to the I/O thread and
    /// requests to the HTTP threads, each stamped with the session's generation and holding its count; one the
    /// plug-in's thread found past the limits, or that cannot be handed over, is answered at once.
    fn act(&mut self, step: Step) -> Outcome {
        let id = self.open_id_or_empty();
        let Some(open) = self.open.as_mut() else { return Outcome { closed: true, ..Outcome::default() } };
        let stamp = Stamp { gen: open.gen, tree: open.tree_number, typed: open.typed };
        match step {
            Step::Ui { tree, number, files, own } => {
                // The session checked it; checked again, as everything drawn is.
                if let Err(fault) = tree.check() {
                    log(&format!("plugin {id}: stopped; its tree failed the check: {fault:?}"));
                    self.end();
                    return Outcome { closed: true, ..Outcome::default() };
                }
                open.files.extend(files.into_iter().map(|(f, p, s)| (f, (p, s))));
                open.let_go(&tree);
                open.tree = Some(Rc::new(tree));
                open.own = own;
                open.tree_number = number;
                self.stand();
                // The dropped files the tree shows as pictures are decoded on the I/O thread, once each.
                self.want_pictures();
            }
            Step::Read { request, path, size, held } => {
                let outcome = match held {
                    Ok(held) => (!self.submit(IoJob { stamp, work: Work::Read { request, path, budget: size, held } })).then_some(FileOutcome::Failed),
                    Err(outcome) => Some(outcome),
                };
                if let Some(outcome) = outcome {
                    self.call(Call::FileRead { request, outcome, bytes: Vec::new(), held: None });
                }
            }
            Step::Write { request, name, write, beside } => {
                let handed = match write {
                    Some((bytes, held)) => self.submit(IoJob { stamp, work: Work::Write { request, name, bytes, beside, held } }),
                    None => false,
                };
                if !handed {
                    self.call(Call::Written { request, outcome: Err(WriteOutcome::Failed) });
                }
            }
            Step::Saved { request, outcome } => self.call(Call::Saved { request, outcome }),
            Step::Http { request, job } => {
                let handed = match job {
                    Some((job, held)) => self.submit_http(IoJob { stamp, work: Work::Http { request, job, held } }),
                    None => false,
                };
                if !handed {
                    self.call(Call::Http { request, outcome: HttpOutcome::Unreachable, body: Vec::new(), held: None });
                }
            }
            Step::Tool { request, job } => {
                let handed = match job {
                    Some((job, held)) => self.submit_http(IoJob { stamp, work: Work::Tool { request, job, held } }),
                    None => false,
                };
                if !handed {
                    self.call(Call::Tool { request, outcome: ToolOutcome::Unreachable, result: Vec::new(), held: None });
                }
            }
            // Each decode holds its own count: an older decode of the same picture still on its way counts until it
            // comes back (its result is then dropped for the newer).
            Step::Picture { picture, bytes, held } => {
                let job = open.next_job;
                open.next_job += 1;
                open.newest.insert(picture, job);
                if !self.submit(IoJob { stamp, work: Work::Sent { job, picture, bytes, held } }) {
                    if let Some(open) = self.open.as_mut() {
                        if open.newest.get(&picture) == Some(&job) {
                            open.newest.remove(&picture);
                        }
                    }
                }
            }
            // The session lets one through per call, in answer to the person's action, for a file this plug-in wrote.
            Step::Reveal { path } => {
                log(&format!("plugin {id}: shows the folder of a file it wrote"));
                self.submit(IoJob { stamp, work: Work::Reveal { path } });
            }
            // As a `Reveal`: once for what the person did. The window sees to it, and closes the panel then.
            Step::Paste { text, typed } => {
                if typed != open.typed {
                    log(&format!("plugin {id}: gives a text for the window before, and the person typed since; left out"));
                    return Outcome::default();
                }
                log(&format!("plugin {id}: gives {} characters to the window the person came from", text.chars().count()));
                self.pasting = Some(text);
                return Outcome { paste: true, ..Outcome::default() };
            }
            Step::Connect => return Outcome { connect: true, ..Outcome::default() },
            Step::Pass { request, ask } => {
                let run = open.run;
                self.pass(stamp.gen, run, request, ask);
            }
            Step::SignIn => {
                log(&format!("plugin {id}: opens the account's sign-in"));
                settings::sign_in_asked();
            }
            // The session knows of a `window` in the tree, and not whether that is one of the plug-in's.
            Step::Front => return Outcome { front: open.own.filter(|w| w.is_there()), ..Outcome::default() },
            Step::Notify { text, level } => open.notice = Some(Notice { text, level }),
            Step::Close => {
                log(&format!("plugin {id}: closed itself"));
                self.end_within(CLOSE_GRACE);
                return Outcome { closed: true, ..Outcome::default() };
            }
        }
        Outcome::default()
    }

    /// Test builds: the open plug-in's id, for the state file.
    #[cfg(feature = "desktop-tests")]
    pub fn open_id(&self) -> Option<String> {
        self.open_plugin().map(|p| p.id.clone())
    }

    /// The text of an [`Outcome::paste`], once.
    pub fn take_paste(&mut self) -> Option<String> {
        self.pasting.take()
    }

    /// The open panel's notice.
    pub fn notice(&self) -> Option<String> {
        self.open.as_ref()?.notice.as_ref().map(|n| n.text.clone())
    }

    /// Tests: takes the threads' results until the plug-in has answered every call and every I/O job is back.
    #[cfg(test)]
    fn settle(&mut self) -> Outcome {
        let mut outcome = Outcome::default();
        while self.pending > 0 || self.open.as_ref().is_some_and(|o| o.busy > 0) {
            let back = self.results.recv_timeout(Duration::from_secs(20)).expect("a result from the plug-ins' threads");
            let o = self.take(back);
            outcome = outcome.and(o);
        }
        outcome
    }
}

impl Drop for Plugins {
    /// The program ends: an open panel's plug-in is closed (or stopped) as on any close, and the others are told to end.
    fn drop(&mut self) {
        self.quit_all();
        self.close();
    }
}

/// Whether no process of these runs, waiting for that up to `limit` for all of them together.
fn all_gone(stops: &[Stop], limit: Duration) -> bool {
    let until = Instant::now() + limit;
    stops.iter().all(|s| s.is_gone(until.saturating_duration_since(Instant::now())))
}

/// Whether a plug-in whose panel is gone may still run, or is yet to be told that it closed.
fn still_there((_, stop): &(String, Stop)) -> bool {
    !(stop.is_stopped() && stop.is_gone(Duration::ZERO))
}

/// Whether `now` is the plug-in `was` read again, not another version of it: the same manifest, whatever its keywords
/// and whether it is kept running or shows in and over the input row (the person's choice on the 我的扩展 page changes them, not the
/// plug-in).
fn same_installation(was: &Plugin, now: &Plugin) -> bool {
    Plugin { keywords: now.keywords.clone(), background: now.background, gauges: now.gauges, strip: now.strip, ..was.clone() } == *now
}

/// Whether the tree shows `picture` anywhere.
fn names(tree: &Tree, picture: pui::Picture) -> bool {
    let mut found = false;
    collect_pictures(&tree.root, &mut |k| found |= k == picture);
    found
}

/// Turns off the action that Esc does, of the tree of a plug-in that stopped.
fn esc_off(node: &mut Node) {
    match &mut node.kind {
        Kind::Column { children } | Kind::Row { children } => children.iter_mut().for_each(esc_off),
        Kind::Actions { actions } => actions.iter_mut().filter(|a| a.shortcut == pui::ESC).for_each(|a| a.enabled = false),
        _ => {}
    }
}

/// Every picture the tree names: `picture` and `icon` components, galleries' tiles, and the icons of dials, switches and list rows.
fn collect_pictures(node: &Node, f: &mut dyn FnMut(pui::Picture)) {
    match &node.kind {
        Kind::Column { children } | Kind::Row { children } => children.iter().for_each(|c| collect_pictures(c, f)),
        Kind::Picture { picture, .. } | Kind::Icon { picture } => f(*picture),
        Kind::List { rows } => rows.iter().filter_map(|r| r.icon).for_each(&mut *f),
        Kind::Gallery { tiles, .. } => tiles.iter().filter_map(|t| t.picture).for_each(&mut *f),
        Kind::Dials { dials, rest, .. } => dials.iter().chain(rest).filter_map(|d| d.icon).for_each(&mut *f),
        Kind::Switches { switches, .. } => switches.iter().filter_map(|s| s.icon).for_each(&mut *f),
        Kind::Chat(chat) => chat.faces.iter().filter_map(|c| c.picture).for_each(&mut *f),
        _ => {}
    }
}

/// A dropped file as a picture, when it is one and not too large. On the I/O thread.
fn decode_file(path: &Path) -> Option<Picture> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() > MAX_PICTURE_FILE {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    Picture::from_encoded(&bytes)
}

#[cfg(test)]
mod panel_tests {
    use super::*;
    use std::cell::RefCell;
    use std::collections::BTreeMap;
    use std::sync::atomic::{AtomicBool, AtomicU32};
    use std::sync::Mutex;
    use std::time::Instant;

    use ft_plugin_core::version::Version;
    use ft_plugin_core::API;

    /// No wake: the tests take the results themselves ([`Plugins::settle`]).
    pub(super) fn quiet() -> Arc<dyn Fn() + Send + Sync> {
        Arc::new(|| {})
    }

    pub(super) fn plugin(id: &str, keywords: &[&str]) -> Plugin {
        Plugin {
            api: API,
            id: id.into(),
            name: id.to_uppercase(),
            version: Version::parse("1.0.0").unwrap(),
            author: "t".into(),
            description: String::new(),
            keywords: keywords.iter().map(|k| k.to_string()).collect(),
            amounts: Vec::new(),
            entry: "p.exe".into(),
            panel: true,
            background: false,
            may_stay: false,
            large: false,
            lines: false,
            gauges: false,
            strip: false,
            settings: false,
            previews: false,
            answers: None,
            hosted: false,
            icon: None,
            app: None,
            account: None,
            close_first: false,
            memory: None,
            removal: None,
            en: None,
        }
    }

    /// What a scripted plug-in got, in order.
    #[derive(Clone, Debug, PartialEq)]
    enum Got {
        Open,
        Input(String),
        Event(pui::Event),
        File { request: RequestId, outcome: FileOutcome, len: usize },
        Written { request: RequestId, outcome: Result<PathBuf, WriteOutcome> },
        Http { request: RequestId, outcome: HttpOutcome, len: usize },
        Saved { request: RequestId, outcome: SaveOutcome },
        Close,
    }

    type Seen = Arc<Mutex<Vec<Got>>>;
    type FileMap = Arc<Mutex<BTreeMap<FileId, Dropped>>>;
    type Pictures = Arc<Mutex<HashMap<PictureId, Vec<u8>>>>;

    /// What a script sees besides the message: the files dropped so far and the plug-in's stop.
    struct Ctx<'a> {
        files: &'a BTreeMap<FileId, Dropped>,
        stop: &'a Stop,
    }

    type Script = Box<dyn FnMut(&Got, &Ctx) -> Result<Vec<Action>, Fault> + Send>;

    /// A plug-in run by a closure in place of the session: it numbers dropped files as the session does and tells
    /// them as a `dropped` event; every message it gets is recorded.
    struct Scripted {
        script: Script,
        seen: Seen,
        files: FileMap,
        next_file: u32,
        pictures: Pictures,
        stop: Stop,
    }

    impl Scripted {
        fn got(&mut self, got: Got) -> Result<Vec<Action>, Fault> {
            self.seen.lock().unwrap().push(got.clone());
            let files = self.files.lock().unwrap().clone();
            (self.script)(&got, &Ctx { files: &files, stop: &self.stop })
        }
    }

    impl Running for Scripted {
        fn input(&mut self, text: &str) -> Result<Vec<Action>, Fault> {
            self.got(Got::Input(text.into()))
        }
        fn event(&mut self, event: pui::Event) -> Result<Vec<Action>, Fault> {
            self.got(Got::Event(event))
        }
        fn drop_files(&mut self, zone: &str, files: Vec<Dropped>) -> Result<Vec<Action>, Fault> {
            let mut told = Vec::new();
            for d in files {
                self.next_file += 1;
                let file = FileId(self.next_file);
                told.push(pui::DroppedFile { file, name: d.name.clone(), size: d.size, path: None });
                self.files.lock().unwrap().insert(file, d);
            }
            self.got(Got::Event(pui::Event::Dropped { id: zone.into(), files: told }))
        }
        fn file_read(&mut self, request: RequestId, outcome: FileOutcome, bytes: Vec<u8>) -> Result<Vec<Action>, Fault> {
            self.got(Got::File { request, outcome, len: bytes.len() })
        }
        fn written(&mut self, request: RequestId, outcome: Result<PathBuf, WriteOutcome>) -> Result<Vec<Action>, Fault> {
            self.got(Got::Written { request, outcome })
        }
        fn http(&mut self, request: RequestId, outcome: HttpOutcome, body: Vec<u8>) -> Result<Vec<Action>, Fault> {
            self.got(Got::Http { request, outcome, len: body.len() })
        }
        fn saved(&mut self, request: RequestId, outcome: SaveOutcome) -> Result<Vec<Action>, Fault> {
            self.got(Got::Saved { request, outcome })
        }
        fn close(&mut self) -> Result<Vec<Action>, Fault> {
            self.got(Got::Close)
        }
        fn picture(&self, id: PictureId) -> Option<Vec<u8>> {
            self.pictures.lock().unwrap().get(&id).cloned()
        }
        fn file(&self, id: FileId) -> Option<Dropped> {
            self.files.lock().unwrap().get(&id).cloned()
        }
        fn own(&self, window: u64) -> Option<Hosted> {
            Hosted::of(window, std::process::id())
        }
    }

    /// The plug-ins, the first of which opens as the scripted one (once).
    struct Once(Vec<Plugin>, RefCell<Option<Script>>, Seen, FileMap, Pictures);

    impl Runtime for Once {
        fn plugins(&self) -> &[Plugin] {
            &self.0
        }
        fn icon(&self, _: &str) -> Option<Vec<u8>> {
            None
        }
        fn opener(&self, _: &str) -> Option<Opener> {
            let script = self.1.borrow_mut().take()?;
            let (seen, files, pictures) = (self.2.clone(), self.3.clone(), self.4.clone());
            Some(Box::new(move |Start { stop, .. }| {
                let mut s = Scripted { script, seen, files, next_file: 0, pictures, stop };
                let first = s.got(Got::Open)?;
                Ok((Box::new(s) as Box<dyn Running>, first))
            }))
        }
    }

    struct Harness {
        p: Plugins,
        seen: Seen,
        files: FileMap,
        pictures: Pictures,
    }

    fn scripted_among(plugins: Vec<Plugin>, script: Script) -> Harness {
        let (seen, files, pictures): (Seen, FileMap, Pictures) = Default::default();
        let p = Plugins::new(Box::new(Once(plugins, RefCell::new(Some(script)), seen.clone(), files.clone(), pictures.clone())), quiet());
        Harness { p, seen, files, pictures }
    }

    fn scripted(script: Script) -> Harness {
        scripted_among(vec![plugin("p", &["p"])], script)
    }

    pub(super) fn ui(root: Node) -> Action {
        Action::Ui(Tree { root })
    }

    pub(super) fn node(id: &str, kind: Kind) -> Node {
        Node { id: id.into(), kind }
    }

    pub(super) fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ft-plugin-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Takes one result from the plug-ins' threads, as one wake of the window's thread would.
    pub(super) fn one(p: &mut Plugins) -> Outcome {
        let back = p.results.recv_timeout(Duration::from_secs(20)).expect("a result from the plug-ins' threads");
        p.take(back)
    }

    /// Takes results until the plug-in has answered every call, leaving the I/O thread's for later.
    fn answered(p: &mut Plugins) {
        while p.open.as_ref().is_some_and(|o| o.busy > 0) {
            one(p);
        }
    }

    /// A drop on zone `id`: its paths are looked at on the I/O thread, then the files handed to the plug-in, which
    /// answers; the other I/O results are left for later.
    fn drop_on(p: &mut Plugins, id: &str, paths: Vec<PathBuf>) {
        let before = p.pending;
        p.panel_event(PanelEvent::Dropped { id: id.into(), paths });
        while p.pending > before {
            one(p);
        }
        answered(p);
    }

    /// Waits until no plug-in thread is alive; how long it took.
    pub(super) fn threads_end(p: &Plugins, within: Duration) -> Duration {
        let t = Instant::now();
        while p.alive.load(Ordering::Acquire) > 0 {
            assert!(t.elapsed() < within, "a plug-in thread is still alive after {:?}", t.elapsed());
            std::thread::sleep(Duration::from_millis(10));
        }
        t.elapsed()
    }

    #[test]
    fn a_plugin_goes_by_its_name_in_the_language_in_use_and_is_found_by_either() {
        let en = ft_plugin_core::manifest::English { name: "Volume".into(), description: "Turns it down.".into(), removal: None };
        let plugins = [Plugin { name: "音量".into(), description: "调小一点。".into(), en: Some(en), ..plugin("sound", &["vol-x"]) }, plugin("conv", &["convert"])];
        for (language, shown, other) in [(Lang::Zh, "音量", "volume"), (Lang::En, "Volume", "音量")] {
            lang::with(language, || {
                assert_eq!(name_of(&plugins[0]), shown);
                let on = |text: &str| matches(&plugins, text).iter().map(|m| (m.index, m.on)).collect::<Vec<_>>();
                assert_eq!(on(shown), [(0, MatchOn::Name)], "{shown}");
                assert_eq!(on(other), [(0, MatchOn::Alias)], "{other}");
            });
        }
        assert_eq!(lang::with(Lang::En, || name_of(&plugins[1]).to_string()), plugins[1].name, "one without English keeps the name it has");
    }

    #[test]
    fn the_first_word_finds_the_keywords_it_begins_and_marks_them() {
        let plugins = [plugin("img", &["tinyimg", "img"]), plugin("conv", &["convert", "换算"])];
        assert_eq!(matches(&plugins, ""), []);
        assert_eq!(matches(&plugins, "   "), []);
        let found = matches(&plugins, "Ti");
        assert_eq!(found, [Match { index: 0, on: MatchOn::Keyword, pass_rest: true, keyword: "tinyimg".into(), exact: false, begins: true, marks: vec![0, 1] }]);
        let found = matches(&plugins, "img a.png");
        assert_eq!(
            found,
            [Match { index: 0, on: MatchOn::Keyword, pass_rest: true, keyword: "img".into(), exact: true, begins: true, marks: vec![0, 1, 2] }],
            "the exact keyword is preferred"
        );
        assert_eq!(rest_of(&plugins, "img  a.png b.png"), "a.png b.png");
        assert_eq!(rest_of(&plugins, "img"), "");
        let found = matches(&plugins, "换");
        assert_eq!(found, [Match { index: 1, on: MatchOn::Keyword, pass_rest: true, keyword: "换算".into(), exact: false, begins: false, marks: vec![0] }]);
        assert_eq!(
            matches(&plugins, "con"),
            [Match { index: 1, on: MatchOn::Keyword, pass_rest: true, keyword: "convert".into(), exact: false, begins: true, marks: vec![0, 1, 2] }]
        );
        assert_eq!(matches(&plugins, "tinyimgx"), [], "longer than the keyword");
        assert_eq!(matches(&plugins, "c").len(), 1);
    }

    #[test]
    fn a_question_mark_that_is_a_keyword_needs_no_space_after_it() {
        let without = [plugin("img", &["img"])];
        assert_eq!(matches(&without, "?img"), [], "no plug-in has it: a word like any other");
        assert_eq!(rest_of(&without, "?a b"), "b");
        assert_eq!(asked(&without).next(), None);

        let plugins = [plugin("img", &["img"]), plugin("ask", &["ask", "?", "\u{FF1F}"]), plugin("late", &["?"])];
        for text in ["?天空 为什么蓝", "? 天空 为什么蓝", "  ？天空 为什么蓝", "？　天空 为什么蓝"] {
            let found = matches(&plugins, text);
            assert_eq!((found[0].index, found[0].exact, found[0].pass_rest), (1, true, true), "{text}");
            assert_eq!(rest_of(&plugins, text), "天空 为什么蓝", "{text}");
        }
        assert_eq!(rest_of(&plugins, "?"), "");
        assert_eq!(matches(&plugins, "img?a"), [], "only at the beginning");
        assert_eq!(asked(&plugins).next(), Some(1), "the first that has one");

        // Another plug-in's keyword that begins with one stays whole.
        let plugins = [plugin("ask", &["?", "\u{FF1F}"]), plugin("img", &["?img", "\u{FF1F}翻譯"])];
        for (text, rest) in [("?img a.png", "a.png"), ("?IMG a.png", "a.png"), ("？翻译 a.png", "a.png"), ("?img", "")] {
            let found = matches(&plugins, text);
            assert_eq!((found[0].index, found[0].exact), (1, true), "{text}");
            assert_eq!(rest_of(&plugins, text), rest, "{text}");
        }
        assert_eq!(matches(&plugins, "?imgs a")[0].index, 0);
        assert_eq!(rest_of(&plugins, "?imgs a"), "imgs a");
    }

    #[test]
    fn an_amount_opens_the_plugin_for_its_unit_with_the_whole_line() {
        let money = Plugin { amounts: vec!["usd".into(), "$".into()], ..plugin("fx", &["hl"]) };
        for text in ["100 usd", "$99 jpy"] {
            let mut h = scripted_among(vec![plugin("img", &["img"]), money.clone()], Box::new(|_, _| Ok(vec![])));
            let hit = &h.p.matches(text)[0];
            assert_eq!((hit.index, hit.on, hit.exact), (1, MatchOn::Amount, true), "{text}");
            h.p.text_changed(text);
            assert_eq!(h.p.selected(false), Some(0), "Enter takes it");
            assert_eq!(h.p.open_row(0, &format!(" {text} ")).as_deref(), Some(text));
            h.p.settle();
            assert_eq!(*h.seen.lock().unwrap(), [Got::Open, Got::Input(text.into()), Got::Event(pui::Event::Entered { text: text.into() })]);
        }
        let mut h = scripted_among(vec![Plugin { id: "usd".into(), name: "USD".into(), ..money.clone() }], Box::new(|_, _| Ok(vec![])));
        assert_eq!(h.p.open_row(0, "usd 100").as_deref(), Some("usd 100"), "its name is a unit as well");
        let plugins = [money, plugin("hundred", &["100"])];
        assert_eq!(matches(&plugins, "hl 100 usd")[0].on, MatchOn::Keyword);
        assert_eq!(matches(&plugins, "100 usd")[0].index, 1, "a keyword comes first");
        assert_eq!(matches(&plugins, "100 users"), matches(&plugins, "100"));
    }

    /// 03's REQ-338, K-34, K-37: over what a sum comes to stands no plug-in, though its first number is a keyword.
    #[test]
    fn no_plugin_stands_over_a_sum() {
        let money = Plugin { amounts: vec!["usd".into()], ..plugin("fx", &["hl"]) };
        let plugins = vec![plugin("puzzle", &["24"]), plugin("hash", &["md5"]), money];
        let mut h = scripted_among(plugins, Box::new(|_, _| Ok(vec![])));
        let (mut s, _) = super::super::tests::shown_session();
        for (text, rows) in [("24", 1), ("24 * 3", 0), ("5", 1), ("5 - 3", 0), ("(100+20)*3 usd", 1), ("24 *", 1)] {
            h.p.text_changed(text);
            s.handle(3, ft_launcher_core::session::Event::TextChanged(text.into()));
            assert_eq!(super::super::scene::rows_over(&s, &h.p, 8).shown, rows, "{text}");
            assert_eq!(s.view().leads_with_sum(), rows == 0, "{text}");
        }
    }

    /// The pin of a plug-in is its id's, on its row and back again; what else is pinned is nobody's.
    #[test]
    fn a_plugin_is_pinned_by_its_row_and_has_a_pin_there() {
        let named = |id: &str, name: &str, keyword: &str| Plugin { name: name.into(), ..plugin(id, &[keyword]) };
        let h = scripted_among(vec![named("volume", "音量", "vol"), named("vocab", "生词", "voc")], Box::new(|_, _| Ok(vec![])));
        let all: Vec<_> = h.p.pinnable().into_iter().map(|e| (id_of(&e.key).unwrap().to_string(), e.display.to_string())).collect();
        assert_eq!(all, [("volume".into(), "音量".into()), ("vocab".into(), "生词".into())]);
        let key = h.p.key_of_row(0, "vol").unwrap();
        assert_eq!(id_of(&key), Some("volume"));
        assert_eq!(h.p.key_of_row(1, "vol"), None);
        assert_eq!(id_of(&EntryKey::new("c:\\volume.exe")), None);
        let pins = |pinned: &[EntryKey]| -> Vec<bool> {
            let lines = h.p.lines("vo", MAX_ROWS, None, pinned).into_iter();
            lines.map(|l| matches!(l, SceneLine::Row { pinned: true, .. })).collect()
        };
        assert_eq!((pins(&[]), pins(&[key])), (vec![false, false], vec![true, false]));
    }

    #[test]
    fn a_first_installs_pin_keeps_its_place_until_the_plugin_is_there() {
        LIVE.with(|l| *l.borrow_mut() = None);
        let h = scripted_among(vec![Plugin { name: "音量".into(), ..plugin("volume", &["yl"]) }], Box::new(|_, _| Ok(vec![])));
        let of = |id: &str| h.p.pins().into_iter().find(|e| e.key == pin_key(id));
        let place = |id: &str| h.p.pins().into_iter().find(|e| e.key == place_key(id));
        // Not in the store's list yet, and there all the same: its own name and icon.
        assert_eq!(of("volume").unwrap().display, "音量");
        assert!(place("volume").is_none() && of("display").is_none(), "a pin the person made does not show without its plug-in");
        let gone = place("display").unwrap();
        assert!(gone.display.starts_with("显示器亮度 · "));
        assert_eq!(h.p.pins().last().map(|e| e.key.as_str().to_string()).as_deref(), Some(PIN_PLACE));
        for (id, ..) in &settings::guide::PLUGINS[..settings::guide::PINNED] {
            assert!(first_icon(id).is_some_and(|p| p.size() == (72, 72)), "{id}");
        }
        assert!(matches!(h.p.pin_face(&gone.key), Some(Face::Waits(_))) && matches!(h.p.pin_face(&EntryKey::new(PIN_PLACE)), Some(Face::Place)));
        assert!(h.p.pin_face(&pin_key("volume")).is_none(), "here, without an icon");
        assert!(place("localsend").is_some() && place("tinyimg").is_none() && !h.p.pinnable().iter().any(|e| e.key == gone.key));
        assert!(h.p.is_missing("display") && !h.p.is_missing("volume"));
    }

    #[test]
    fn compression_matches_both_scripts_pinyin_and_english_with_visible_marks() {
        let plugin = Plugin { name: "图片压缩".into(), ..plugin("tinyimg", &["tiny"]) };
        let mut h = scripted_among(vec![plugin], Box::new(|_, _| Ok(vec![])));
        for (q, exact, on) in [
            ("compress", true, MatchOn::Alias),
            ("comp", false, MatchOn::Alias),
            ("壓縮", true, MatchOn::Alias),
            ("压缩", true, MatchOn::Alias),
            ("壓", false, MatchOn::Name),
            ("yasuo", false, MatchOn::Alias),
            ("ys", false, MatchOn::Alias),
            ("tpys", false, MatchOn::Name),
            ("圖片壓縮", true, MatchOn::Name),
            ("image compress", true, MatchOn::Alias),
            ("tinyimg", true, MatchOn::Alias),
            ("nyim", false, MatchOn::Alias),
        ] {
            h.p.text_changed(q);
            assert_eq!(h.p.selected(false), exact.then_some(0), "{q}");
            let hits = h.p.matches(q);
            assert_eq!(hits.len(), 1, "{q}");
            assert_eq!(hits[0].on, on, "{q}");
            let lines = h.p.lines(q, MAX_ROWS, None, &[]);
            let SceneLine::Row { name, second: Some(second), .. } = &lines[0] else { panic!("{q}") };
            assert_eq!(name.text, "图片压缩");
            assert_eq!(name.marks.is_empty(), on != MatchOn::Name);
            assert_eq!(second.marks.is_empty(), on == MatchOn::Name);
            for line in [name, second] {
                assert!(line.marks.iter().all(|&i| (i as usize) < line.text.chars().count()), "{q}");
            }
        }
        assert_eq!(h.p.open_row(0, "image compress").as_deref(), Some(""));
        h.p.settle();
        assert_eq!(*h.seen.lock().unwrap(), [Got::Open]);
    }

    #[test]
    fn a_phrase_for_a_plugin_is_not_its_keyword_and_a_text() {
        let music = Plugin { name: "音乐".into(), ..plugin("roon", &["音乐", "音乐播放器", "听歌", "music", "player", "roon"]) };
        let plugins = [music];
        let given = |q: &str| if matches(&plugins, q)[0].pass_rest { rest_of(&plugins, q) } else { String::new() };
        for q in ["音乐", "音樂", "播放器", "音乐播放器", "听歌", "聽歌", "music", "player", "Music Player", "music  player", "roon", "yinyue", "tingge"] {
            assert_eq!(matches(&plugins, q).len(), 1, "{q}");
            assert_eq!(given(q), "", "{q}");
        }
        for (q, rest) in [("music 林夜", "林夜"), ("music players", "players"), ("音乐 player", "player")] {
            assert_eq!(given(q), rest, "{q}");
        }
    }

    #[test]
    fn localized_keywords_and_names_only_forward_unconsumed_input() {
        let tool = Plugin { name: "Text Assistant".into(), ..plugin("tool", &["翻譯"]) };
        let mut h = scripted_among(vec![tool], Box::new(|_, _| Ok(vec![])));
        for q in ["翻译", "翻譯", "fanyi", "fy", "translate"] {
            assert_eq!(h.p.matches(q).len(), 1, "{q}");
        }
        assert_eq!(h.p.open_row(0, "翻译  hello world").as_deref(), Some("hello world"));
        h.p.settle();
        let entered = |text: &str| Got::Event(pui::Event::Entered { text: text.into() });
        assert_eq!(*h.seen.lock().unwrap(), [Got::Open, Got::Input("hello world".into()), entered("hello world")]);
        // Enter in the box needs no tree, which this plug-in never gave, and comes after what was typed before it.
        h.p.input("a");
        h.p.input("ab");
        h.p.entered();
        h.p.input("abc");
        h.p.settle();
        let last = h.seen.lock().unwrap().split_off(3);
        assert!(last.ends_with(&[Got::Input("ab".into()), entered("ab"), Got::Input("abc".into())]), "{last:?}");
        h.p.close();
        h.p.entered();
        h.p.settle();
        // Nothing comes back from a close to wait for: once its thread has ended, all the plug-in was told is there.
        threads_end(&h.p, Duration::from_secs(5));
        assert_eq!(h.seen.lock().unwrap().last(), Some(&Got::Close));
    }

    #[test]
    fn ctrl_enter_gives_the_whole_text_to_the_plugin_with_a_question_mark() {
        let entered = |text: &str| Got::Event(pui::Event::Entered { text: text.into() });
        // The first word of the third is another plug-in's keyword.
        for (text, given) in [("rust 是什么", "rust 是什么"), (" ?天空 为什么蓝 ", "天空 为什么蓝"), ("音量 为什么没声音", "音量 为什么没声音"), ("什么是 ?", "什么是 ?")] {
            let ask = plugin("ask", &["ask", "?"]);
            let mut h = scripted_among(vec![ask, plugin("volume", &["音量"])], Box::new(|_, _| Ok(vec![])));
            assert_eq!(h.p.asked().map(|p| p.id.as_str()), Some("ask"));
            assert_eq!(h.p.ask(text).as_deref(), Some(given));
            assert_eq!(h.p.open_plugin().map(|p| p.id.as_str()), Some("ask"));
            h.p.settle();
            assert_eq!(*h.seen.lock().unwrap(), [Got::Open, Got::Input(given.into()), entered(given)]);
            assert!(h.p.asked().is_none(), "its panel is open");
            assert_eq!(h.p.ask("again"), None);
        }
        // Either mark goes, whichever of the two the plug-in has.
        let mut h = scripted_among(vec![plugin("half", &["?"]), plugin("full", &["？"])], Box::new(|_, _| Ok(vec![])));
        assert_eq!(h.p.ask("？ 天空").as_deref(), Some("天空"));
        assert_eq!(h.p.open_plugin().map(|p| p.id.as_str()), Some("half"));
        let mut none = scripted_among(vec![plugin("volume", &["音量"])], Box::new(|_, _| Ok(vec![])));
        assert!(none.p.asked().is_none());
        assert_eq!(none.p.ask("rust"), None);
        assert!(!none.p.is_open());
    }

    #[test]
    fn a_multiword_name_or_its_beginning_selects_the_plugin_and_consumes_the_line() {
        let tool = Plugin { name: "Text Assistant".into(), ..plugin("tool", &["helper"]) };
        let mut h = scripted_among(vec![tool], Box::new(|_, _| Ok(vec![])));
        for (query, exact) in [("text assist", false), ("Text Assistant", true)] {
            let hit = &h.p.matches(query)[0];
            assert_eq!(hit.on, MatchOn::Name);
            assert_eq!(hit.exact, exact);
            assert!(!hit.pass_rest);
            assert!(hit.begins);
            h.p.text_changed(query);
            assert_eq!(h.p.selected(false), Some(0));
            assert_eq!(h.p.selected(true), exact.then_some(0));
        }
        assert_eq!(h.p.open_row(0, "Text Assistant").as_deref(), Some(""));
        h.p.settle();
        assert_eq!(*h.seen.lock().unwrap(), [Got::Open]);
    }

    #[test]
    fn the_arrow_keys_walk_the_rows_and_the_picks_as_one_column() {
        // Two rows over three picks.
        assert_eq!(move_selection(Arrow::Down, Some(0), 2, 3, Some(0)), Move::Select(Some(1)));
        assert_eq!(move_selection(Arrow::Down, Some(1), 2, 3, Some(0)), Move::Select(None), "into the first pick");
        assert_eq!(move_selection(Arrow::Down, None, 2, 3, Some(0)), Move::Session);
        assert_eq!(move_selection(Arrow::Down, None, 2, 3, Some(2)), Move::SessionThen(Some(0)), "round to the first row");
        assert_eq!(move_selection(Arrow::Up, None, 2, 3, Some(1)), Move::Session);
        assert_eq!(move_selection(Arrow::Up, None, 2, 3, Some(0)), Move::Select(Some(1)), "up into the last row");
        assert_eq!(move_selection(Arrow::Up, Some(1), 2, 3, Some(0)), Move::Select(Some(0)));
        assert_eq!(move_selection(Arrow::Up, Some(0), 2, 3, Some(0)), Move::SessionThen(None), "round to the last pick");
        // After the first pick: down from it, round, and up again, with the session's keys going round its own picks.
        for (rows, picks) in [(1, 1), (2, 1), (1, 2), (2, 3)] {
            let column: Vec<(Option<usize>, usize)> = std::iter::once((None, 0)).chain((0..rows).map(|r| (Some(r), 0))).chain((1..picks).map(|p| (None, p))).collect();
            let n = column.len();
            for (arrow, step) in [(Arrow::Down, 1), (Arrow::Up, n - 1)] {
                for (k, (row, pick)) in column.iter().enumerate() {
                    let session = if arrow == Arrow::Down { (pick + 1) % picks } else { (pick + picks - 1) % picks };
                    let to = match move_selection_under(arrow, *row, rows, picks, Some(*pick)) {
                        Move::Select(s) => (s, *pick),
                        Move::Session => (None, session),
                        Move::SessionThen(s) => (s, session),
                    };
                    assert_eq!(to, column[(k + step) % n], "{arrow:?} from {k} of {rows} and {picks}");
                }
            }
        }
        // Rows alone.
        assert_eq!(move_selection(Arrow::Down, Some(1), 2, 0, None), Move::Select(Some(0)));
        assert_eq!(move_selection(Arrow::Up, Some(0), 2, 0, None), Move::Select(Some(1)));
        assert_eq!(move_selection(Arrow::Up, None, 2, 0, None), Move::Select(Some(1)));
        assert_eq!(move_selection(Arrow::Down, None, 1, 0, None), Move::SessionThen(Some(0)));
        // No rows: the session's.
        assert_eq!(move_selection(Arrow::Down, None, 0, 3, Some(0)), Move::Session);
    }

    /// One card after another is as high as the panel was before it, also where it was a card that made it higher.
    #[test]
    fn a_tree_that_stays_is_as_high_as_the_one_before_it() {
        let mut p = Plugins::new(Box::new(mock::MockRuntime::new()), quiet());
        p.text_changed("mock x");
        assert!(p.open_row(0, "mock x").is_some());
        p.settle();
        let mut high = |bars: usize, stays| {
            let mut children: Vec<pui::Node> = (0..bars).map(|k| pui::Node { id: format!("b{k}"), kind: Kind::Progress { value: None } }).collect();
            children.push(pui::Node { id: "d".into(), kind: Kind::Dials { dials: vec![pui::Dial { id: "a".into(), title: "x".into(), ..pui::Dial::default() }], rest: vec![], stays } });
            p.open.as_mut().unwrap().tree = Some(Rc::new(Tree { root: pui::Node { id: "c".into(), kind: Kind::Column { children } } }));
            p.stand();
            p.panel_height(None, 760.0).unwrap()
        };
        let (three, nine) = (high(3, false), high(9, true));
        assert!(nine > three);
        assert_eq!((high(0, true), high(3, true)), (nine, nine));
        assert_eq!((high(3, false), high(0, true)), (three, three), "one that does not is as high as it is");
    }

    /// The mock plug-in through the whole path: opened by its keyword with a first input on its own thread, its tree
    /// drawn, a dropped file numbered and read back, a notice shown, a row button acted on, a sent picture, and its
    /// own close.
    #[test]
    fn the_mock_opens_takes_a_drop_reads_it_and_closes() {
        let mut p = Plugins::new(Box::new(mock::MockRuntime::new()), quiet());
        assert_eq!(p.lines("mo", MAX_ROWS, None, &[]).len(), 1);
        assert_eq!(p.selected(false), None, "nothing typed yet");
        p.text_changed("mock 你好");
        assert_eq!(p.selected(false), Some(0), "the whole keyword selects the row");
        assert!(p.open_row(0, "mock 你好").is_some());
        assert!(p.is_open());
        assert_eq!(p.open_plugin().map(|x| x.id.as_str()), Some(mock::ID));
        p.settle();
        let scene = p.panel_scene().expect("a tree");
        assert!(scene.tree.find("input").is_some_and(|n| matches!(&n.kind, Kind::Text { text, .. } if text.contains("你好"))), "{:?}", scene.tree);
        assert!(p.panel_height(None, 760.0).unwrap() > 0.0);

        let dir = temp_dir("mock");
        let png = dir.join("one.png");
        let mut bytes = Vec::new();
        image_png(&mut bytes);
        std::fs::write(&png, &bytes).unwrap();
        let missing = dir.join("gone.png");
        let out = p.panel_event(PanelEvent::Dropped { id: "drop".into(), paths: vec![png.clone(), missing, dir.clone()] });
        assert!(!out.closed);
        assert!(p.panel_scene().unwrap().pictures.is_empty(), "nothing is read or decoded on the window's thread");
        assert!(!p.settle().closed);
        let scene = p.panel_scene().unwrap();
        let Some(Kind::List { rows }) = scene.tree.find("files").map(|n| &n.kind) else { panic!("{:?}", scene.tree) };
        assert_eq!(rows.len(), 1, "the missing file and the folder were not handed over");
        assert_eq!(rows[0].title, "one.png");
        assert_eq!(rows[0].subtitle, format!("{} 字节", bytes.len()));
        assert_eq!(scene.notice, Some(Notice { text: format!("读到 {} 字节", bytes.len()), level: Level::Info }), "the mock read the file back through the program");
        assert_eq!(scene.pictures.len(), 1, "the dropped picture is decoded for the preview: {:?}", scene.pictures);

        assert!(p.open.as_ref().unwrap().count(Hold::Picture) > 0);
        p.panel_event(PanelEvent::Component(pui::Event::RowButton { list: "files".into(), row: rows[0].id.clone(), button: "remove".into() }));
        p.settle();
        let scene = p.panel_scene().unwrap();
        assert!(matches!(scene.tree.find("files").map(|n| &n.kind), Some(Kind::List { rows }) if rows.is_empty()));
        let o = p.open.as_ref().unwrap();
        assert!(o.decoded.is_empty() && o.count(Hold::Picture) == 0, "the removed file's picture is let go at once");

        p.panel_event(PanelEvent::Component(pui::Event::Clicked { id: "picture".into() }));
        p.settle();
        let scene = p.panel_scene().unwrap();
        assert!(scene.pictures.iter().any(|(k, _)| *k == pui::Picture::Sent { picture: PictureId(1) }), "the picture the mock sent is decoded");

        p.panel_event(PanelEvent::Component(pui::Event::Clicked { id: "close".into() }));
        assert!(p.settle().closed && !p.is_open(), "the plug-in closed itself");
        threads_end(&p, Duration::from_secs(5));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_text_for_the_window_before_is_handed_over_once_and_the_panel_stays_until_then() {
        let mut h = scripted(Box::new(|got, _| match got {
            Got::Event(pui::Event::Entered { text }) => Ok(vec![Action::Paste { text: text.clone() }]),
            _ => Ok(Vec::new()),
        }));
        assert!(h.p.open_row(0, "p").is_some());
        h.p.settle();
        // What was typed while the plug-in was at it is not thrown away for the text before it.
        h.p.input("ubiquit");
        h.p.entered();
        h.p.input("ubiquitous");
        assert!(!h.p.settle().paste && h.p.take_paste().is_none());
        h.p.entered();
        // The same text again is nothing new.
        h.p.input("ubiquitous");
        let out = h.p.settle();
        assert!(out.paste && !out.closed && h.p.is_open());
        let text = h.p.take_paste().expect("a text");
        assert_eq!((text.as_str(), h.p.take_paste()), ("ubiquitous", None));
        // Written first, with all as it was; pasted once the window has gone, into the one it came up over.
        let gives = crate::give::Gives::with_keys(|origin, paste, _, _| {
            assert!(paste && origin == Some(7));
            ft_clip_win::paste::Delivered::Sent
        }, || 5);
        assert!(gives.start(text, 1, (0, 0), |text| {
            assert_eq!(text, "ubiquitous");
            (ft_actions_core::action::Outcome::Done, Some(5))
        }));
        let until = Instant::now() + Duration::from_secs(20);
        let next = || loop {
            if let Some(news) = gives.news().pop() {
                return news;
            }
            assert!(Instant::now() < until, "no news of the text");
            std::thread::sleep(Duration::from_millis(1));
        };
        let crate::give::News::Written(written) = next() else { panic!("not written") };
        let (mut session, _) = crate::app::tests::shown_session();
        assert!(crate::app::is_still_there(written.showing, 1, session.visible()) && h.p.is_open());
        let hidden = session.handle(9, ft_launcher_core::session::Event::ToolOpened { hand_back: true });
        assert_eq!(hidden, [ft_launcher_core::session::Effect::Hide { restore_previous: true }]);
        h.p.close();
        written.paste(Some(7), || true);
        assert!(matches!(next(), crate::give::News::Ended(crate::give::Given::Pasted)));
        assert!(!crate::app::is_still_there(1, 1, session.visible()) && !crate::app::is_still_there(1, 2, true), "nothing is pasted once the person went on");
    }

    /// A plug-in that faults (other than running out of time) is stopped and its panel is gone.
    #[test]
    fn a_fault_stops_the_plugin() {
        let mut h = scripted_among(
            vec![plugin("bad", &["bad"])],
            Box::new(|m, _| match m {
                Got::Open => Ok(vec![ui(node("r", Kind::Divider))]),
                Got::Input(_) => Err(Fault::Host(ft_plugin_host::Fault::Replies)),
                _ => Ok(Vec::new()),
            }),
        );
        assert!(h.p.open_row(0, "bad").is_some());
        h.p.settle();
        assert!(h.p.panel_scene().is_some());
        h.p.input("x");
        assert_eq!(h.p.settle(), Outcome { closed: true, ..Outcome::default() });
        assert!(!h.p.is_open());
        assert_eq!(h.p.lines("bad", MAX_ROWS, None, &[]).len(), 1, "the rows are back");
        threads_end(&h.p, Duration::from_secs(5));
    }

    /// Until its first tree comes, the panel says it is starting; the plug-in starts on its own thread, so the
    /// window's thread does not wait for it.
    #[test]
    fn the_panel_says_it_is_starting_until_the_first_tree() {
        let (go, wait) = mpsc::channel::<()>();
        let wait = Mutex::new(wait);
        let mut h = scripted(Box::new(move |m, _| {
            if *m == Got::Open {
                let _ = wait.lock().unwrap().recv_timeout(Duration::from_secs(20));
            }
            Ok(vec![ui(node("r", Kind::Divider))])
        }));
        assert!(h.p.open_row(0, "p").is_some());
        let scene = h.p.panel_scene().expect("a panel");
        assert!(matches!(&scene.tree.root.kind, Kind::Text { text, .. } if text == STARTING), "{:?}", scene.tree);
        go.send(()).unwrap();
        h.p.settle();
        assert_eq!(h.p.panel_scene().unwrap().tree.root.id, "r");
        h.p.close();
    }

    /// Fix round 1, item 3: with tinyimg and tiny installed, `tiny` puts tiny's row (the exact keyword) first and
    /// selects it, so Enter opens tiny; the order inside each group stays the plug-ins' own.
    #[test]
    fn an_exact_keyword_comes_first_whatever_the_order() {
        let plugins = [plugin("tinyimg", &["tinyimg"]), plugin("tiny", &["tiny"]), plugin("tinted", &["tinted"]), plugin("ti", &["ti"])];
        let found: Vec<usize> = matches(&plugins, "tiny").iter().map(|m| m.index).collect();
        assert_eq!(found, [1, 0], "the exact one first");
        let found: Vec<(usize, bool)> = matches(&plugins, "ti").iter().map(|m| (m.index, m.exact)).collect();
        assert_eq!(found, [(3, true), (0, false), (1, false), (2, false)], "the others keep their order");
        let mut h = scripted_among(plugins.to_vec(), Box::new(|_, _| Ok(vec![ui(node("r", Kind::Divider))])));
        h.p.text_changed("tiny");
        assert_eq!(h.p.selected(false), Some(0));
        assert!(h.p.open_row(0, "tiny").is_some());
        assert_eq!(h.p.open_plugin().map(|x| x.id.as_str()), Some("tiny"));
        h.p.close();
    }

    /// A text that begins a keyword or the name selects the row, and gives way to a settled first pick of the
    /// session's; an exact one does not.
    #[test]
    fn a_beginning_selects_the_row_unless_the_first_pick_is_settled() {
        let browser = Plugin { name: "浏览历史".into(), ..plugin("history", &["历史", "浏览记录", "history", "ls"]) };
        let mut h = scripted_among(vec![browser], Box::new(|_, _| Ok(vec![ui(node("r", Kind::Divider))])));
        for (text, plain, settled) in [
            ("histo", true, false),
            ("HI", true, false),
            ("histo ", true, false),
            ("浏览", true, false),
            ("歷史", true, true),
            ("history", true, true),
            ("history rust", true, true),
            ("历史", true, true),
            // One character, a word with more behind it, the inside of a keyword, initials.
            ("h", false, false),
            ("浏", false, false),
            ("histo rust", false, false),
            ("story", false, false),
            ("lljl", false, false),
        ] {
            h.p.text_changed(text);
            assert_eq!(h.p.matches(text).len(), 1, "{text}");
            assert_eq!(h.p.selected(false), plain.then_some(0), "{text}");
            assert_eq!(h.p.selected(true), settled.then_some(0), "{text}");
        }
        // What the person selects with the arrows stays.
        h.p.text_changed("histo");
        h.p.set_selected(Some(0));
        assert_eq!(h.p.selected(true), Some(0));
        assert_eq!(h.p.open_row(0, "histo").as_deref(), Some(""), "nothing of the beginning goes to the plug-in");
        h.p.close();
    }

    /// The row a beginning selects is the first: it stands before a plug-in whose keyword only holds the text.
    #[test]
    fn a_beginning_comes_before_a_keyword_that_holds_the_text() {
        let notes = Plugin { name: "Notes".into(), ..plugin("n", &["memo"]) };
        let plugins = [plugin("a", &["my-notes"]), notes];
        let found: Vec<(usize, bool)> = matches(&plugins, "not").iter().map(|m| (m.index, m.begins)).collect();
        assert_eq!(found, [(1, true), (0, false)]);
    }

    /// Of two plug-ins the text begins, the one whose keyword it begins is first and selected, in either order of
    /// installation; two keywords keep that order.
    #[test]
    fn a_keyword_the_text_begins_comes_before_such_a_name_whatever_the_order() {
        let named = Plugin { name: "Notes".into(), ..plugin("n", &["memo"]) };
        let keyed = plugin("k", &["notebook"]);
        let first = |plugins: &[Plugin]| {
            let found = matches(plugins, "not");
            assert!(found.len() == 2 && found.iter().all(|m| m.begins), "{found:?}");
            plugins[found[0].index].id.clone()
        };
        assert_eq!(first(&[named.clone(), keyed.clone()]), "k");
        assert_eq!(first(&[keyed.clone(), named]), "k");
        let other = plugin("o", &["notepads"]);
        assert_eq!(first(&[other.clone(), keyed.clone()]), "o");
        assert_eq!(first(&[keyed, other]), "k");
    }

    /// Fix round 1, item 2: at most three plug-in rows, and the session always keeps a line.
    #[test]
    fn the_rows_are_capped_and_leave_the_session_a_line() {
        assert_eq!(rows_shown(1, 8), 1);
        assert_eq!(rows_shown(8, 8), MAX_ROWS);
        assert_eq!(rows_shown(5, 3), 2);
        assert_eq!(rows_shown(2, 1), 0);
        assert_eq!(rows_shown(0, 8), 0);
        let many: Vec<Plugin> = (0..6).map(|i| plugin(&format!("p{i}"), &[&format!("kw{i}")])).collect();
        let h = scripted_among(many, Box::new(|_, _| Ok(Vec::new())));
        assert_eq!(h.p.lines("kw", rows_shown(6, 8), None, &[]).len(), MAX_ROWS);
    }

    /// A name of 我的扩展, however it is written, lists every plug-in; a part of one, or one with more behind it, does not.
    #[test]
    fn a_word_for_plugins_lists_them_all() {
        let named = |id: &str, name: &str, keywords: &[&str]| Plugin { name: name.into(), ..plugin(id, keywords) };
        let mut h = scripted_among(vec![named("volume", "音量", &["vol", "yl"]), named("ask", "问答", &["?", "ext"]), named("img", "图片", &["img"])], Box::new(|_, _| Ok(vec![])));
        for text in ["插件", "我的扩展", "chajian", "扩展", "外掛", "擴充功能", "plugin", "Plugins", "plug-in", "my plug-ins", "EXTENSION", " extensions ", "add-on", "addon"] {
            let ids: Vec<usize> = h.p.matches(text).iter().map(|m| m.index).collect();
            assert_eq!(ids, [0, 1, 2], "{text}");
            h.p.text_changed(text);
            assert_eq!(h.p.selected(false), Some(0), "{text}");
            assert_eq!(h.p.selected(true), None, "{text}: a result learned for it stays selected");
        }
        for text in ["", "插", "cj", "chajia", "chajianx", "plug", "exten", "插件 音量", "extension vol", "plugin manager"] {
            assert!(!h.p.matches(text).iter().any(|m| m.on == MatchOn::All), "{text}");
        }
        let SceneLine::Row { name, second: Some(second), .. } = &h.p.lines("插件", 3, None, &[])[0] else { panic!() };
        assert_eq!((name.text.as_str(), second.text.as_str(), second.marks.len()), ("音量", "扩展 · vol", 0));
        assert_eq!(h.p.open_row(2, "插件").as_deref(), Some(""), "nothing typed for the plug-in");
        h.p.settle();
        assert_eq!(*h.seen.lock().unwrap(), [Got::Open]);
    }

    /// The one that has the very word as its keyword is what Enter opens, as without the list.
    #[test]
    fn a_keyword_comes_before_the_others_of_the_list() {
        let mut h = scripted_among(vec![plugin("a", &["a"]), plugin("shop", &["extension"]), plugin("my", &["my"])], Box::new(|_, _| Ok(vec![])));
        h.p.text_changed("extension");
        assert_eq!(h.p.matches("extension").iter().map(|m| m.index).collect::<Vec<_>>(), [1, 0, 2]);
        assert_eq!(h.p.selected(true), Some(0));
        assert_eq!(h.p.matches("my plugins").iter().map(|m| (m.index, m.on)).collect::<Vec<_>>(), [(0, MatchOn::All), (1, MatchOn::All), (2, MatchOn::All)]);
    }

    /// More plug-ins than lines: the arrows and the wheel bring the others in, and the session keeps its line.
    #[test]
    fn the_list_of_all_scrolls() {
        let many: Vec<Plugin> = (0..12).map(|i| plugin(&format!("p{i}"), &[&format!("kw{i}")])).collect();
        let mut h = scripted_among(many, Box::new(|_, _| Ok(Vec::new())));
        let rows = |h: &Harness| h.p.rows("插件", 8);
        let first = |h: &Harness| h.p.key_of_row(rows(h).top, "插件").and_then(|k| id_of(&k).map(str::to_string));
        h.p.text_changed("插件");
        assert_eq!(rows(&h), Rows { top: 0, shown: 7, reach: 12, under: 0 });
        assert_eq!(h.p.rows("插件", 1), Rows::default(), "no room beside the session's line");
        assert_eq!(h.p.rows("kw", 8), Rows { top: 0, shown: MAX_ROWS, reach: MAX_ROWS, under: 0 });
        for (to, top) in [(6, 0), (7, 1), (11, 5), (5, 5), (4, 4), (0, 0), (11, 5)] {
            h.p.move_to(Some(to), 7);
            assert_eq!(rows(&h).top, top, "row {to}");
            assert_eq!(h.p.lines("插件", 7, Some(to), &[]).iter().position(|l| matches!(l, SceneLine::Row { selected: true, .. })), Some(to - top));
        }
        assert_eq!(first(&h).as_deref(), Some("p5"));
        assert!(!h.p.scroll(rows(&h), 3, 0), "at the end the turn is the session's");
        assert!(!h.p.scroll(rows(&h), -3, 1), "the session's lines go back first");
        assert!(h.p.scroll(rows(&h), -3, 0));
        assert_eq!((rows(&h).top, h.p.selected(false)), (2, Some(8)), "the selection stays in sight");
        assert!(h.p.scroll(rows(&h), 9, 0));
        assert_eq!((rows(&h).top, h.p.selected(false)), (5, Some(8)));
        for room in [0, 1] {
            let none = h.p.rows("插件", room);
            assert_eq!(none, Rows::default(), "scrolled, and then no room beside the session's line");
            assert!(!h.p.scroll(none, 1, 0) && !h.p.scroll(none, -1, 0));
            assert_eq!((rows(&h).top, h.p.selected(false)), (5, Some(8)), "it is where it was once there is room again");
        }
        h.p.text_changed("插件");
        assert_eq!((rows(&h).top, h.p.selected(false)), (0, Some(0)));
        assert!(!h.p.scroll(h.p.rows("kw", 8), 1, 0));
    }

    /// Fix round 1, item 4: the program putting a text in the box (Esc clearing it) forgets a row selected for the
    /// text before.
    #[test]
    fn a_text_set_by_the_program_forgets_the_rows_selection() {
        let mut p = Plugins::new(Box::new(mock::MockRuntime::new()), quiet());
        p.text_changed("mock");
        assert_eq!(p.selected(false), Some(0));
        p.text_changed("");
        assert_eq!(p.selected(false), None);
    }

    /// A slice that went, or that is many things together now, is not pressed, and the middle only where it leads back.
    #[test]
    fn a_press_on_rings_fits_what_they_are_by_then() {
        let rings = |rest, back| {
            let slices = vec![pui::Slice { id: "a".into(), share: 1, rest, ..pui::Slice::default() }];
            Tree { root: node("r", Kind::Rings(Box::new(pui::Rings { slices, back, ..pui::Rings::default() }))) }
        };
        let slice = |id: &str, slice: &str| pui::Event::SliceClicked { id: id.into(), slice: slice.into() };
        let fits = |tree: Tree| [slice("r", "a"), slice("r", "b"), slice("x", "a"), pui::Event::Clicked { id: "r".into() }, pui::Event::Clicked { id: "a".into() }].map(|e| event_fits(&tree, &e));
        assert_eq!(fits(rings(false, true)), [true, false, false, true, false]);
        assert_eq!(fits(rings(true, false)), [false; 5]);
        assert_eq!(fits(Tree { root: node("r", Kind::Divider) }), [false; 5]);
    }

    /// Fix round 1, item 7: two events queued behind each other, the first of which changed the tree: the second is
    /// checked against the tree on screen and dropped when its button went, was disabled, its row or row button
    /// went, its field became something else, or its drop zone went (no file is handed over then).
    #[test]
    fn an_event_that_no_longer_fits_the_tree_is_dropped() {
        let slider = |max, enabled| Kind::Slider { value: 0, min: 0, max, step: 1, shown: false, unit: String::new(), enabled, sounds: None, muted: false };
        let slid = |value| pui::Event::Slid { id: "s".into(), value, done: true };
        let one = |enabled| Tree { root: node("s", slider(50, enabled)) };
        let line = Tree { root: node("s", Kind::TextField { value: String::new(), placeholder: String::new(), masked: false }) };
        let typed = |value: &str| pui::Event::Changed { id: "s".into(), value: value.into() };
        assert!(event_fits(&line, &typed("a")) && !event_fits(&line, &typed("a\nb")), "typed when it was a text area");
        assert!(event_fits(&one(true), &slid(50)) && !event_fits(&one(true), &slid(51)) && !event_fits(&one(false), &slid(50)));
        let full = move || {
            node(
                "root",
                Kind::Column {
                    children: vec![
                        node("go", Kind::Button { label: "go".into(), enabled: true, strong: false }),
                        node("f", Kind::TextField { value: String::new(), placeholder: String::new(), masked: false }),
                        node("s", slider(100, true)),
                        node(
                            "l",
                            Kind::List {
                                rows: vec![pui::ListRow {
                                    id: "a".into(),
                                    icon: None,
                                    title: "a".into(),
                                    subtitle: String::new(),
                                    right: String::new(),
                                    buttons: vec![pui::RowButton { id: "rm".into(), label: "rm".into() }],
                                }],
                            },
                        ),
                        node("drop", Kind::DropZone { label: "d".into(), accept: vec!["png".into()], multiple: false, slim: false }),
                    ],
                },
            )
        };
        let bare = move || {
            node(
                "root",
                Kind::Column {
                    children: vec![
                        node("go", Kind::Button { label: "go".into(), enabled: false, strong: false }),
                        node("f", Kind::Text { text: String::new(), style: TextStyle::Body }),
                        node("s", slider(50, true)),
                        node("l", Kind::List { rows: vec![] }),
                    ],
                },
            )
        };
        let mut h = scripted(Box::new(move |m, _| match m {
            Got::Open => Ok(vec![ui(full())]),
            Got::Event(pui::Event::Clicked { .. }) => Ok(vec![ui(bare())]),
            _ => Ok(Vec::new()),
        }));
        assert!(h.p.open_row(0, "p").is_some());
        h.p.settle();
        let events = |seen: &Seen| seen.lock().unwrap().iter().filter(|m| matches!(m, Got::Event(_))).count();
        // Round 2, item 1: no settle between them. Every event below is made on the tree on screen, where go is
        // enabled and every component is there, so the window's own check passes each; they queue behind the first
        // click, which disables go, and the plug-in's thread checks each against the tree the session gave since.
        h.p.panel_event(PanelEvent::Component(pui::Event::Clicked { id: "go".into() }));
        let stale = [
            pui::Event::Clicked { id: "go".into() },
            pui::Event::Clicked { id: "gone".into() },
            pui::Event::Changed { id: "f".into(), value: "x".into() },
            pui::Event::Submitted { id: "f".into(), value: "x".into() },
            slid(60),
            pui::Event::RowClicked { list: "l".into(), row: "a".into() },
            pui::Event::RowButton { list: "l".into(), row: "a".into(), button: "rm".into() },
        ];
        for e in stale {
            h.p.panel_event(PanelEvent::Component(e));
        }
        let dir = temp_dir("stale");
        let png = dir.join("a.png");
        std::fs::write(&png, b"x").unwrap();
        h.p.panel_event(PanelEvent::Dropped { id: "drop".into(), paths: vec![png] });
        assert_eq!(h.p.open.as_ref().unwrap().tree_number, 1, "all of it made on the first tree");
        h.p.settle();
        assert_eq!(events(&h.seen), 1, "only the first click reached the plug-in: {:?}", h.seen.lock().unwrap());
        assert_eq!(h.p.open.as_ref().unwrap().tree_number, 2);
        assert!(h.files.lock().unwrap().is_empty(), "no file was handed over");
        h.p.close();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Of what waits the newest number of each slider is handed on, two sliders' by turns too, and none is taken past
    /// something else the person did.
    #[test]
    fn a_waiting_number_gives_way_to_a_newer_one_of_its_slider() {
        let slid = |id: &str, value| Call::Event { event: pui::Event::Slid { id: id.into(), value, done: true }, tree: 1, typed: 0 };
        let click = || Call::Event { event: pui::Event::Clicked { id: "go".into() }, tree: 1, typed: 0 };
        let mut waiting = VecDeque::from([slid("a", 10), slid("b", 20), slid("a", 30), slid("a", 31), click(), slid("a", 40), slid("b", 50), Call::Input("x".into()), Call::Input("y".into()), slid("b", 60)]);
        let mut handed = Vec::new();
        while let Some(call) = waiting.pop_front() {
            if !gives_way(&call, &waiting) {
                handed.push(match call {
                    Call::Event { event: pui::Event::Slid { id, value, .. }, .. } => format!("{id}{value}"),
                    Call::Input(text) => text,
                    _ => "click".into(),
                });
            }
        }
        assert_eq!(handed, ["b20", "a31", "click", "a40", "b50", "y", "b60"]);
    }

    /// A slider dragged while the plug-in is at work: the numbers do not pile up, and the last ones get there.
    #[test]
    fn a_dragged_sliders_numbers_do_not_pile_up() {
        let slider = |id: &str| node(id, Kind::Slider { value: 0, min: 0, max: 100, step: 1, shown: false, unit: String::new(), enabled: true, sounds: None, muted: false });
        let tree = move || node("root", Kind::Column { children: vec![slider("a"), slider("b")] });
        let (begun, at_work) = std::sync::mpsc::channel();
        let (go_on, wait) = std::sync::mpsc::channel::<()>();
        let mut h = scripted(Box::new(move |m, _| {
            if let Got::Open = m {
                return Ok(vec![ui(tree())]);
            }
            if let Got::Event(pui::Event::Slid { value: 1, .. }) = m {
                begun.send(()).unwrap();
                wait.recv_timeout(Duration::from_secs(20)).unwrap();
            }
            Ok(Vec::new())
        }));
        assert!(h.p.open_row(0, "p").is_some());
        h.p.settle();
        let slid = |id: &str, value, done| pui::Event::Slid { id: id.into(), value, done };
        h.p.panel_event(PanelEvent::Component(slid("a", 1, false)));
        at_work.recv_timeout(Duration::from_secs(20)).unwrap();
        for value in 2..40 {
            h.p.panel_event(PanelEvent::Component(slid("a", value, false)));
        }
        h.p.panel_event(PanelEvent::Component(slid("a", 40, true)));
        h.p.panel_event(PanelEvent::Component(slid("b", 3, true)));
        go_on.send(()).unwrap();
        h.p.settle();
        let got: Vec<_> = h.seen.lock().unwrap().iter().filter_map(|m| if let Got::Event(e) = m { Some(e.clone()) } else { None }).collect();
        assert_eq!(got, [slid("a", 1, false), slid("a", 40, true), slid("b", 3, true)]);
        h.p.close();
    }

    /// Round 2, item 2: a drop's paths are looked at on the I/O thread: the ones the zone's extensions do not take,
    /// gone paths and folders out first, and only then the first of the rest for a zone that takes one file, so a
    /// gone or unaccepted first path does not push out a good second one.
    #[test]
    fn a_drop_filters_before_it_takes_the_one_file() {
        let dir = temp_dir("drop");
        let folder = dir.join("folder.png");
        std::fs::create_dir_all(&folder).unwrap();
        let (txt, png, png2) = (dir.join("b.txt"), dir.join("c.png"), dir.join("d.PNG"));
        std::fs::write(&txt, b"t").unwrap();
        std::fs::write(&png, b"pp").unwrap();
        std::fs::write(&png2, b"ppp").unwrap();
        let paths = vec![folder.clone(), dir.join("gone.png"), txt.clone(), png.clone(), png2.clone()];
        let one = |p: &PathBuf, size| Dropped { path: p.clone(), name: p.file_name().unwrap().to_string_lossy().into_owned(), size };
        assert_eq!(dropped_files(&paths, &["png".into()], false), [one(&png, 2)]);
        assert_eq!(dropped_files(&paths, &["png".into()], true), [one(&png, 2), one(&png2, 3)]);
        assert_eq!(dropped_files(&paths, &[], false), [one(&txt, 1)], "no list: the first file, past the folder and the gone one");
        assert_eq!(dropped_files(&paths, &["gif".into()], true), []);
        let many: Vec<PathBuf> = std::iter::repeat_n(png.clone(), MAX_LOOKED + 10).collect();
        assert_eq!(dropped_files(&many, &[], true).len(), MAX_DROPPED, "at most this many handed on");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_read_reserves_for_the_current_file_and_checks_both_limits() {
        let dir = temp_dir("read-file");
        let path = dir.join("dropped.bin");
        assert_eq!(read_file(&path, 0), (FileOutcome::Missing, Vec::new()));
        for len in [0, 5, 8193, 1 << 20] {
            let contents = vec![0xa5; len];
            std::fs::write(&path, &contents).unwrap();
            for budget in [len as u64, MAX_READING] {
                let (outcome, bytes) = read_file(&path, budget);
                assert_eq!(outcome, FileOutcome::Data { size: len as u64 });
                assert_eq!(bytes, contents);
                assert!(bytes.capacity() <= len + 1);
            }
        }
        assert_eq!(read_file(&path, (1 << 20) - 1), (FileOutcome::Failed, Vec::new()));
        let size = MAX_PAYLOAD as u64 + 1;
        std::fs::File::create(&path).unwrap().set_len(size).unwrap();
        assert_eq!(read_file(&path, MAX_READING), (FileOutcome::TooLarge { size }, Vec::new()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_file_can_change_after_the_length_check() {
        let dir = temp_dir("read-changed");
        let path = dir.join("dropped.bin");
        std::fs::write(&path, b"abcde").unwrap();
        let read = |len, budget| read_file_bytes(std::fs::File::open(&path).unwrap(), len, budget);
        assert_eq!(read(2, 5), (FileOutcome::Data { size: 5 }, b"abcde".to_vec()));
        assert_eq!(read(2, 4), (FileOutcome::Failed, Vec::new()));
        let (outcome, bytes) = read(1 << 20, 1 << 20);
        assert_eq!(outcome, FileOutcome::Data { size: 5 });
        assert_eq!(bytes, b"abcde");
        assert!(bytes.capacity() <= 6);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Fix round 1, item 5: reads go to the I/O thread; while their bytes are on their way, a read past the
    /// program's limit (in bytes, or in reads) is answered `failed` at once instead of waiting with them.
    #[test]
    fn reads_on_their_way_are_bounded() {
        let dir = temp_dir("reads");
        let small = dir.join("s.bin");
        std::fs::write(&small, b"12345").unwrap();
        let mut h = scripted(Box::new(|m, ctx| {
            let read = |request: u32, file: u32| Action::Read { request: RequestId(request), file: FileId(file), path: ctx.files[&FileId(file)].path.clone() };
            Ok(match m {
                Got::Open => vec![ui(node("r", Kind::Divider))],
                Got::Input(text) if text == "big" => vec![read(1, 50), read(2, 50)],
                Got::Input(text) if text == "many" => (10..10 + MAX_READS as u32 + 1).map(|r| read(r, 51)).collect(),
                _ => Vec::new(),
            })
        }));
        // Counted by its size when dropped: a file that was as large as the limit then.
        h.files.lock().unwrap().insert(FileId(50), Dropped { path: small.clone(), name: "s.bin".into(), size: MAX_READING });
        h.files.lock().unwrap().insert(FileId(51), Dropped { path: small.clone(), name: "s.bin".into(), size: 5 });
        assert!(h.p.open_row(0, "p").is_some());
        h.p.settle();
        let answers = |seen: &Seen| seen.lock().unwrap().iter().filter_map(|m| if let Got::File { request, outcome, len } = m { Some((request.0, outcome.clone(), *len)) } else { None }).collect::<Vec<_>>();
        h.p.input("big");
        answered(&mut h.p);
        assert_eq!(h.p.pending, 1, "the first read went to the I/O thread");
        h.p.settle();
        assert_eq!(answers(&h.seen), [(2, FileOutcome::Failed, 0), (1, FileOutcome::Data { size: 5 }, 5)], "the second would have gone past the bytes on their way");
        assert_eq!(h.p.open.as_ref().unwrap().count(Hold::Read), 0, "nothing is counted once answered");
        h.seen.lock().unwrap().clear();
        h.p.input("many");
        h.p.settle();
        let now = answers(&h.seen);
        assert_eq!(now[0], (10 + MAX_READS as u32, FileOutcome::Failed, 0), "one more than the reads on their way, answered first");
        assert_eq!(now.len(), MAX_READS + 1);
        h.p.close();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Fix round 1, item 5: hundreds of dropped pictures are decoded on the I/O thread a few at a time and within the
    /// pictures' limit; pictures the plug-in sends past the limit are not kept; what the tree stops showing is let
    /// go at once.
    #[test]
    fn pictures_are_decoded_off_the_thread_within_the_limit_and_let_go() {
        let dir = temp_dir("pictures");
        let mut png = Vec::new();
        image_png(&mut png);
        let paths: Vec<PathBuf> = (0..200)
            .map(|i| {
                let path = dir.join(format!("{i}.png"));
                std::fs::write(&path, &png).unwrap();
                path
            })
            .collect();
        let mut shown = true;
        let mut dropped: Vec<FileId> = Vec::new();
        let pictures: Pictures = Pictures::default();
        let sent_pictures = pictures.clone();
        let mut h = scripted(Box::new(move |m, _| {
            let mut out = Vec::new();
            match m {
                Got::Event(pui::Event::Dropped { files, .. }) => dropped.extend(files.iter().map(|f| f.file)),
                Got::Event(pui::Event::Clicked { id }) if id == "clear" => shown = false,
                Got::Event(pui::Event::Clicked { id }) if id == "send" => {
                    let mut big = Vec::new();
                    image_png(&mut big);
                    for i in 1..=40 {
                        sent_pictures.lock().unwrap().insert(PictureId(i), big.clone());
                        out.push(Action::Picture(PictureId(i)));
                    }
                }
                _ => {}
            }
            let rows = if shown {
                dropped.iter().map(|f| pui::ListRow { id: format!("f{}", f.0), icon: Some(pui::Picture::File { file: *f }), title: "x".into(), subtitle: String::new(), right: String::new(), buttons: vec![] }).collect()
            } else {
                Vec::new()
            };
            let sent: Vec<Node> = (1..=40).map(|i| node(&format!("s{i}"), Kind::Picture { picture: pui::Picture::Sent { picture: PictureId(i) }, caption: String::new(), large: false, spots: vec![] })).collect();
            let mut children = vec![
                node("drop", Kind::DropZone { label: "d".into(), accept: vec![], multiple: true, slim: false }),
                node("clear", Kind::Button { label: "c".into(), enabled: true, strong: false }),
                node("send", Kind::Button { label: "s".into(), enabled: true, strong: false }),
                node("l", Kind::List { rows }),
            ];
            if shown {
                children.extend(sent);
            }
            out.push(ui(node("root", Kind::Column { children })));
            Ok(out)
        }));
        h.pictures = pictures;
        assert!(h.p.open_row(0, "p").is_some());
        h.p.settle();
        drop_on(&mut h.p, "drop", paths);
        let o = h.p.open.as_ref().unwrap();
        assert_eq!(o.files.len(), 200, "the tree's files, as the plug-in numbered them");
        assert!(o.decoding.len() <= MAX_DECODING && h.p.pending <= MAX_DECODING, "a few at a time: {} {}", o.decoding.len(), h.p.pending);
        assert!(o.decoded.is_empty(), "nothing decoded on the window's thread");
        // As the results come back, more start, until every one is decoded.
        while h.p.pending > 0 {
            one(&mut h.p);
            let o = h.p.open.as_ref().unwrap();
            assert!(o.decoding.len() <= MAX_DECODING && o.count(Hold::Picture) <= MAX_PICTURE_BYTES);
        }
        assert_eq!(h.p.panel_scene().unwrap().pictures.len(), 200);
        h.p.panel_event(PanelEvent::Component(pui::Event::Clicked { id: "send".into() }));
        answered(&mut h.p);
        let o = h.p.open.as_ref().unwrap();
        assert!(o.count(Hold::Picture) <= MAX_PICTURE_BYTES, "{}", o.count(Hold::Picture));
        assert!(o.newest.len() < 40, "the ones past the limit are not kept: {}", o.newest.len());
        h.p.settle();
        assert!(h.p.open.as_ref().unwrap().count(Hold::Picture) <= MAX_PICTURE_BYTES);
        h.p.panel_event(PanelEvent::Component(pui::Event::Clicked { id: "clear".into() }));
        answered(&mut h.p);
        let o = h.p.open.as_ref().unwrap();
        assert!(o.decoded.is_empty() && o.sent.is_empty(), "let go with the tree that stopped showing them");
        assert_eq!(o.count(Hold::Picture), 0);
        h.p.close();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// #61, Stop: closing the panel (Esc, the ×) while the plug-in is at work stops it at once; its
    /// thread ends within moments, not when the work would have.
    #[test]
    fn closing_a_plugin_at_work_stops_it() {
        let mut p = Plugins::new(Box::new(mock::MockRuntime::new()), quiet());
        assert!(p.open_row(0, "mock").is_some());
        p.settle();
        p.panel_event(PanelEvent::Component(pui::Event::Clicked { id: "busy".into() }));
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(p.alive.load(Ordering::Acquire), 1, "at work");
        assert!(p.open.as_ref().unwrap().busy > 0);
        p.close();
        assert!(!p.is_open());
        let took = threads_end(&p, Duration::from_secs(5));
        assert!(took < Duration::from_secs(2), "{took:?}");
    }

    /// Esc does the action that has it while that is enabled and the plug-in runs, and closes the panel otherwise.
    #[test]
    fn esc_does_the_action_that_has_it() {
        let bar = |enabled| node("do", Kind::Actions { actions: vec![pui::Action { id: "out".into(), label: "x".into(), shortcut: pui::ESC.into(), enabled, danger: false }] });
        let mut h = scripted(Box::new(move |m, _| match m {
            Got::Event(pui::Event::Acted { .. }) => Ok(vec![ui(bar(false))]),
            _ => Ok(vec![ui(bar(true))]),
        }));
        assert_eq!(h.p.on_esc(), None, "no panel");
        assert!(h.p.open_row(0, "p").is_some());
        assert_eq!(h.p.on_esc(), None, "no tree yet");
        h.p.settle();
        assert!(!super::super::scene::esc_closes(h.p.panel_scene().as_ref()));
        let out = pui::Event::Acted { id: "do".into(), action: "out".into() };
        let does = h.p.on_esc();
        assert_eq!(does, Some(PanelEvent::Component(out.clone())));
        h.p.panel_event(does.unwrap());
        h.p.settle();
        assert_eq!(h.seen.lock().unwrap().last(), Some(&Got::Event(out)));
        assert_eq!((h.p.on_esc(), super::super::scene::esc_closes(h.p.panel_scene().as_ref())), (None, true), "outermost");
    }

    /// Once the plug-in stopped, Esc closes the panel and the bar says so: the action that had it is off with it.
    #[test]
    fn esc_closes_the_panel_of_a_plugin_that_stopped() {
        let out = |enabled| node("do", Kind::Actions { actions: vec![pui::Action { id: "out".into(), label: "x".into(), shortcut: pui::ESC.into(), enabled, danger: false }] });
        let all = move || node("all", Kind::Column { children: vec![node("d", Kind::Divider), out(true)] });
        let mut h = scripted(Box::new(move |m, _| match m {
            Got::Event(pui::Event::Acted { .. }) => Err(Fault::Exited),
            _ => Ok(vec![ui(all())]),
        }));
        assert!(h.p.open_row(0, "p").is_some());
        h.p.settle();
        let does = h.p.on_esc().expect("it runs");
        h.p.panel_event(does);
        h.p.settle();
        let scene = h.p.panel_scene().expect("what it showed stays");
        assert!(scene.tree.find("do").is_some());
        assert_eq!((h.p.on_esc(), scene.tree.esc_action(), super::super::scene::esc_closes(Some(&scene))), (None, None, true));
    }

    /// #61, Stop: an idle plug-in is told `Close`; one that does not finish its `Close` is stopped after the grace,
    /// and its thread ends then.
    #[test]
    fn a_plugin_that_hangs_in_its_close_is_stopped_after_the_grace() {
        let mut h = scripted(Box::new(|m, ctx| match m {
            Got::Close => loop {
                if ctx.stop.is_stopped() {
                    return Err(Fault::Cancelled);
                }
                std::thread::sleep(Duration::from_millis(5));
            },
            _ => Ok(vec![ui(node("r", Kind::Divider))]),
        }));
        assert!(h.p.open_row(0, "p").is_some());
        h.p.settle();
        h.p.close();
        let took = threads_end(&h.p, CLOSE_GRACE + Duration::from_secs(5));
        assert!(took >= CLOSE_GRACE - Duration::from_millis(200), "stopped only after the grace: {took:?}");
        assert_eq!(h.seen.lock().unwrap().last(), Some(&Got::Close), "it was told");

        // A plug-in that closes at once ends at once.
        let mut h = scripted(Box::new(|_, _| Ok(vec![ui(node("r", Kind::Divider))])));
        assert!(h.p.open_row(0, "p").is_some());
        h.p.settle();
        h.p.close();
        let took = threads_end(&h.p, Duration::from_secs(5));
        assert!(took < Duration::from_secs(1), "{took:?}");
        assert_eq!(h.seen.lock().unwrap().last(), Some(&Got::Close));
    }

    /// #61, `Trap::Time`: a plug-in out of time leaves its panel up saying so; it takes nothing more, and the person
    /// closes the panel.
    #[test]
    fn a_plugin_out_of_time_says_so_on_its_panel() {
        let mut p = Plugins::new(Box::new(mock::MockRuntime::new()), quiet());
        assert!(p.open_row(0, "mock").is_some());
        p.settle();
        p.panel_event(PanelEvent::Component(pui::Event::Clicked { id: "timeout".into() }));
        assert!(!p.settle().closed, "the panel stays");
        assert!(p.is_open());
        let scene = p.panel_scene().unwrap();
        assert_eq!(scene.notice, Some(Notice { text: TIMED_OUT.into(), level: Level::Error }));
        assert!(scene.tree.find("busy").is_some(), "the last tree stays under it");
        p.input("more");
        assert_eq!(p.open.as_ref().unwrap().busy, 0, "nothing more goes to it");
        threads_end(&p, Duration::from_secs(5));
        p.close();
        assert!(!p.is_open());
    }

    /// #61: a written file goes beside the dropped one or into Downloads, under its name or the next free one, never
    /// over a file that is there, and carries the mark of the web.
    #[test]
    fn writes_never_overwrite_and_carry_the_mark_of_the_web() {
        let dir = temp_dir("write");
        let (dropped, downloads) = (dir.join("in"), dir.join("downloads"));
        std::fs::create_dir_all(&dropped).unwrap();
        std::fs::create_dir_all(&downloads).unwrap();
        let original = dropped.join("a.png");
        std::fs::write(&original, b"original").unwrap();
        let mark = |p: &Path| {
            let mut s = p.as_os_str().to_owned();
            s.push(":Zone.Identifier");
            std::fs::read_to_string(PathBuf::from(s)).ok()
        };
        let none = || -> Option<PathBuf> { panic!("Downloads is not asked for a write beside a file") };
        let first = write_out("a.png", b"one", Some(&original), none).unwrap();
        assert_eq!(first, dropped.join("a (1).png"), "the dropped file's own name is taken");
        assert_eq!(std::fs::read(&original).unwrap(), b"original", "the dropped file is untouched");
        let second = write_out("a.png", b"two", Some(&original), none).unwrap();
        assert_eq!(second, dropped.join("a (2).png"));
        assert_eq!(std::fs::read(&first).unwrap(), b"one", "nor is the one written before");
        assert_eq!(mark(&first).as_deref(), Some(ZONE_MARK));
        assert_eq!(mark(&second).as_deref(), Some(ZONE_MARK));
        let other = write_out("a (compressed).png", b"c", Some(&original), none).unwrap();
        assert_eq!(other, dropped.join("a (compressed).png"));

        let out = write_out("out.txt", b"x", None, || Some(downloads.clone())).unwrap();
        assert_eq!(out, downloads.join("out.txt"));
        assert_eq!(mark(&out).as_deref(), Some(ZONE_MARK));
        assert_eq!(write_out("README", b"1", None, || Some(downloads.clone())).unwrap(), downloads.join("README"));
        assert_eq!(write_out("README", b"2", None, || Some(downloads.clone())).unwrap(), downloads.join("README (1)"));
        // A folder of that name is not written over either.
        std::fs::create_dir_all(downloads.join("d.txt")).unwrap();
        assert_eq!(write_out("d.txt", b"3", None, || Some(downloads.clone())).unwrap(), downloads.join("d (1).txt"));
        assert_eq!(write_out("x.txt", b"4", None, || None), Err(WriteOutcome::Failed), "no Downloads folder");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// #61: the mock writes through the program, beside the file dropped on it (写文件 waits for one), and
    /// 打开所在文件夹 shows the file it wrote, on the I/O thread.
    #[test]
    fn a_written_file_is_answered_and_its_folder_shown() {
        let dir = temp_dir("written");
        let downloads = dir.join("downloads");
        std::fs::create_dir_all(&downloads).unwrap();
        let shown: Arc<Mutex<Vec<PathBuf>>> = Arc::default();
        let (dl, record) = (downloads.clone(), shown.clone());
        let system = System {
            downloads: Arc::new(move || Some(dl.clone())),
            reveal: Arc::new(move |p: &Path| record.lock().unwrap().push(p.to_path_buf())),
            http: Arc::new(|_: &HttpJob, _: &dyn Fn() -> bool| None),
            services: None,
        };
        let mut p = Plugins::with_system(Box::new(mock::MockRuntime::new()), quiet(), system);
        assert!(p.open_row(0, "mock").is_some());
        p.settle();
        let enabled = |p: &Plugins, id: &str| matches!(p.panel_scene().unwrap().tree.find(id).map(|n| &n.kind), Some(Kind::Button { enabled: true, .. }));
        assert!(!enabled(&p, "write") && !enabled(&p, "reveal"), "nothing dropped, nothing written yet");
        let png = dir.join("one.png");
        let mut bytes = Vec::new();
        image_png(&mut bytes);
        std::fs::write(&png, &bytes).unwrap();
        p.panel_event(PanelEvent::Dropped { id: "drop".into(), paths: vec![png] });
        p.settle();
        assert!(enabled(&p, "write"));
        p.panel_event(PanelEvent::Component(pui::Event::Clicked { id: "write".into() }));
        p.settle();
        let written = dir.join(mock::WRITE_NAME);
        assert!(written.is_file(), "beside the dropped file");
        assert!(std::fs::read_dir(&downloads).unwrap().next().is_none(), "not in Downloads");
        assert!(enabled(&p, "reveal"));
        assert_eq!(p.panel_scene().unwrap().notice.map(|n| n.text), Some(format!("已写出 {}", mock::WRITE_NAME)));
        p.panel_event(PanelEvent::Component(pui::Event::Clicked { id: "reveal".into() }));
        p.settle();
        assert_eq!(*shown.lock().unwrap(), vec![written.clone()]);
        // A second write takes the next name; the first stays.
        p.panel_event(PanelEvent::Component(pui::Event::Clicked { id: "write".into() }));
        p.settle();
        assert!(dir.join("回声 (1).txt").is_file());
        p.close();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn installed_lookup_keeps_the_first_matching_plugin_and_its_folder() {
        let (plugins, found) = ["a", "aa", "aa", "c"]
            .into_iter()
            .enumerate()
            .map(|(i, id)| {
                let p = plugin(id, &[&format!("key{i}")]);
                let f = Found { id: id.into(), plugin: Ok(p.clone()), mark: Some(i.to_string()), kept: None, place: None, removal: None, outdated: false, outdated_version: None };
                (p, f)
            })
            .unzip();
        let installed = Installed { limits: Limits::default(), plugins, found, listed: BTreeSet::new(), data_dir: PathBuf::new() };
        for id in ["", "A", "a", "aa", "b", "c", "d"] {
            let expected = installed.plugins.iter().zip(&installed.found).find(|(p, _)| p.id == id);
            assert_eq!(installed.of(id), expected, "{id}");
        }
    }

    /// The installed plug-ins: each folder's checked manifest, its id the folder's name, its program there, none
    /// switched off or put there by hand; the others are left out (one whose program is missing among them, as the store
    /// shows it).
    #[test]
    fn the_installed_plugins_are_read_from_the_data_folder() {
        let data = temp_dir("installed");
        let root = data.join("plugins");
        let manifest = |id: &str, extra: &str| format!(r#"{{"api":2,"id":"{id}","name":"N","version":"0.1.0","author":"t","keywords":["{id}"],"entry":"p.exe"{extra}}}"#);
        for (folder, text) in [("ok", manifest("ok", r#","icon":"icon.png""#)), ("named", manifest("other", "")), ("off", manifest("off", "")), ("bad", "{".to_string())] {
            std::fs::create_dir_all(root.join(folder)).unwrap();
            std::fs::write(root.join(folder).join("plugin.json"), text).unwrap();
        }
        let mut icon = Vec::new();
        image_png(&mut icon);
        std::fs::write(root.join("ok").join("icon.png"), &icon).unwrap();
        std::fs::create_dir_all(root.join("by-hand")).unwrap();
        std::fs::write(root.join("by-hand").join("plugin.json"), manifest("by-hand", "")).unwrap();
        std::fs::write(root.join("by-hand").join("p.exe"), b"MZ").unwrap();
        for folder in ["ok", "named", "off"] {
            std::fs::write(root.join(folder).join(install::MARK), b"1").unwrap();
            std::fs::write(root.join(folder).join("p.exe"), b"MZ").unwrap();
            by_store(&data, folder, "1");
        }
        // The store's mark, in a folder the store knows nothing of.
        std::fs::create_dir_all(root.join("copied")).unwrap();
        for (name, bytes) in [("plugin.json", manifest("copied", "").as_bytes()), ("p.exe", b"MZ"), (install::MARK, b"1")] {
            std::fs::write(root.join("copied").join(name), bytes).unwrap();
        }
        let gone = root.join("gone");
        std::fs::create_dir_all(&gone).unwrap();
        std::fs::write(gone.join("plugin.json"), manifest("gone", "")).unwrap();
        std::fs::write(root.join("stray.json"), "{}").unwrap();
        std::fs::write(root.join(DISABLED_FILE), "  off \n\n").unwrap();
        let installed = Installed::scan(&data, Limits::default());
        assert_eq!(installed.plugins().iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), ["ok"]);
        assert_eq!(installed.icon("ok"), Some(icon));
        assert!(installed.opener("ok").is_some() && installed.opener("off").is_none());
        assert!(installed.listed("ok") && !installed.listed("copied"));
        assert_eq!(read_switched_off(&root), Ok(BTreeSet::from(["off".to_string()])));
        assert!(Installed::scan(&data.join("none"), Limits::default()).plugins().is_empty(), "no plug-ins folder");
        let _ = std::fs::remove_dir_all(&data);
    }

    /// Round 2: a list of the plug-ins switched off that cannot be read (here, past its limit) leaves the last list
    /// read in force rather than switching every plug-in on; no file at all is no plug-in switched off.
    #[test]
    fn a_program_that_is_held_stays_what_and_where_it_is() {
        let data = temp_dir("held");
        install(&data, "spin");
        let folder = data.join("plugins").join("spin");
        let held = hold(&folder.join("p.exe")).unwrap();
        assert!(std::fs::rename(&folder, data.join("away")).is_err() && std::fs::remove_file(folder.join("p.exe")).is_err());
        assert!(std::fs::OpenOptions::new().write(true).open(folder.join("p.exe")).is_err());
        drop(held);
        std::fs::rename(&folder, data.join("away")).unwrap();
        let _ = std::fs::remove_dir_all(&data);
    }

    /// Without the settings nobody knows what the store put there: nothing is started, unless they were read before.
    #[test]
    fn settings_that_cannot_be_read_start_nothing_new() {
        let data = temp_dir("no-settings");
        install(&data, "spin");
        let file = data.join(record::FILE);
        let good = std::fs::read(&file).unwrap();
        let last = LastRead::default();
        let listed = |last: &LastRead| Installed::scan_with(&data, Limits::default(), last).plugins().len();
        assert_eq!(listed(&last), 1);
        std::fs::write(&file, b"{").unwrap();
        assert_eq!((listed(&last), listed(&LastRead::default())), (1, 0));
        let was = install::look(&StdFs, &data.join("plugins"), "spin").unwrap();
        assert!(!still_let_through(&data, &was), "though the row is there");
        std::fs::write(&file, good).unwrap();
        assert!(still_let_through(&data, &was));
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn an_unreadable_switched_off_list_keeps_the_last_one() {
        let data = temp_dir("disabled");
        let root = data.join("plugins");
        std::fs::create_dir_all(&root).unwrap();
        let off = LastRead::default();
        assert_eq!(off.switched_off(&root), BTreeSet::new(), "no file");
        std::fs::write(root.join(DISABLED_FILE), "a\nb\n").unwrap();
        assert_eq!(off.switched_off(&root), BTreeSet::from(["a".to_string(), "b".to_string()]));
        std::fs::write(root.join(DISABLED_FILE), vec![b'x'; MAX_MANIFEST as usize + 1]).unwrap();
        assert!(read_switched_off(&root).is_err());
        assert_eq!(off.switched_off(&root), BTreeSet::from(["a".to_string(), "b".to_string()]), "the last list read");
        std::fs::write(root.join(DISABLED_FILE), "c").unwrap();
        assert_eq!(off.switched_off(&root), BTreeSet::from(["c".to_string()]));
        std::fs::remove_file(root.join(DISABLED_FILE)).unwrap();
        assert_eq!(off.switched_off(&root), BTreeSet::new(), "removed: none switched off");
        let _ = std::fs::remove_dir_all(&data);
    }

    /// A program that reads its input and says nothing: a plug-in that never gets ready, at work until it is stopped.
    pub(super) fn silent_program() -> Vec<u8> {
        static EXE: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
        std::fs::read(EXE.get_or_init(|| built("silent-plugin"))).unwrap()
    }

    include!("../../../../examples/plugins/echo/built.rs");

    /// The example plug-in's program, built once per test run.
    pub(super) fn echo_program() -> &'static Path {
        static EXE: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
        EXE.get_or_init(|| built("echo-plugin"))
    }

    /// The example plug-in installed as `echo` in a data folder of the test's own.
    pub(super) fn echo_installed(name: &str) -> PathBuf {
        let data = temp_dir(name);
        install_program(&data, "echo", &std::fs::read(echo_program()).unwrap());
        data
    }

    pub(super) fn native(data: &Path, limits: Limits) -> Plugins {
        Plugins::new(Box::new(Installed::scan(data, limits)), quiet())
    }

    /// What the example plug-in shows where the typed text is.
    pub(super) fn echoed(p: &Plugins) -> String {
        match p.panel_scene().unwrap().tree.find("typed").map(|n| n.kind.clone()) {
            Some(Kind::Text { text, .. }) => text,
            other => panic!("{other:?}"),
        }
    }

    pub(super) fn notice(p: &Plugins) -> Option<String> {
        p.panel_scene().unwrap().notice.map(|n| n.text)
    }

    /// Takes results until `done` holds.
    pub(super) fn until(p: &mut Plugins, done: impl Fn(&Plugins) -> bool) {
        while !done(p) {
            one(p);
        }
    }

    /// The whole way through a real process: it opens with what was typed, takes a dropped file, reads it through the
    /// program, sends trees nobody asked for, ends by itself when its panel closes, and finds what it saved again.
    #[test]
    fn a_native_plugin_runs_in_its_panel_and_ends_with_it() {
        let data = echo_installed("native-panel");
        let mut p = native(&data, Limits::default());
        assert!(p.open_row(0, "echo hello").is_some());
        p.settle();
        assert_eq!(echoed(&p), "hello");
        let file = data.join("a.txt");
        std::fs::write(&file, b"12345").unwrap();
        drop_on(&mut p, "drop", vec![file.clone()]);
        p.settle();
        let Some(Kind::List { rows }) = p.panel_scene().unwrap().tree.find("files").map(|n| n.kind.clone()) else { panic!() };
        assert!(rows.len() == 1 && rows[0].title == "a.txt" && rows[0].subtitle.contains('5'), "{rows:?}");
        p.input("!where");
        p.settle();
        let own = data.join(kept::FOLDER).join("echo").display().to_string();
        assert_eq!(echoed(&p), format!("{}|{own}|{own}|false", file.display()), "it works in a folder of its own");
        p.set_dark(true);
        p.input("!where");
        p.settle();
        assert!(echoed(&p).ends_with("|true"), "told of the theme");
        p.input("!language");
        p.settle();
        assert_eq!(echoed(&p), "zh-CN", "what the interface was in as it started");
        p.set_language(Lang::En);
        p.input("!language");
        p.settle();
        assert_eq!(echoed(&p), "en|told en");
        p.input("!tick 3");
        p.settle();
        until(&mut p, |p| p.panel_scene().unwrap().tree.root.id == "ticked");
        p.input("!save a key ;");
        p.settle();
        assert!(echoed(&p).ends_with("Saved"), "{}", echoed(&p));
        p.close();
        let took = threads_end(&p, Duration::from_secs(10));
        assert!(took < CLOSE_GRACE, "it ended by itself: {took:?}");
        assert!(p.closing.iter().all(|c| !still_there(c)));

        assert!(p.open_row(0, "echo").is_some());
        p.settle();
        assert_eq!(echoed(&p), "record of 5: a key");
        drop(p);
        gone(&data);
    }

    /// Only a plug-in whose own window is the panel has the input window come to the front.
    #[test]
    fn only_a_window_of_the_plug_in_s_own_is_shown_and_asks_for_the_front() {
        use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, WINDOW_EX_STYLE, WS_POPUP};
        // SAFETY: a class of Windows' own, and a window that is destroyed below, on this thread.
        let made = unsafe { CreateWindowExW(WINDOW_EX_STYLE(0), windows::core::w!("STATIC"), None, WS_POPUP, 0, 0, 10, 10, None, None, None, None) }.unwrap();
        let own = made.0 as usize as u64;
        let tree = |window| Action::Ui(Tree { root: Node { id: "w".into(), kind: Kind::Window { window, height: 300, back: false, keys: false, action: None } } });
        let mut h = scripted(Box::new(move |got, _| {
            Ok(match got {
                Got::Open => vec![tree(own)],
                Got::Input(text) if text == "other" => vec![tree(u64::from(u32::MAX) - 1), Action::Front],
                Got::Input(text) if text == "front" => vec![Action::Front],
                Got::Input(_) => vec![tree(own), Action::Front],
                _ => vec![],
            })
        }));
        assert!(h.p.open_row(0, "p").is_some());
        h.p.settle();
        assert_eq!(h.p.window(), Hosted::of(own, std::process::id()));
        let mut asks = |text: &str| {
            let told = h.p.input(text);
            let front = told.and(h.p.settle()).front.is_some();
            (front, h.p.window().is_some())
        };
        assert_eq!(asks("own"), (true, true));
        assert_eq!(asks("other"), (false, false));
        assert_eq!(asks("own again"), (true, true));
        assert!(h.p.panel_scene().unwrap().tree.is_window());
        // Gone while its tree is still the last: the keys are the box's again.
        // SAFETY: made above.
        unsafe { DestroyWindow(made) }.unwrap();
        assert!(h.p.window().is_none() && !h.p.panel_scene().unwrap().tree.is_window());
        let told = h.p.input("front");
        assert_eq!(told.and(h.p.settle()).front, None);
    }

    /// A plug-in that is an app is told how its service stands, has its tool called for it and no other, hears that the
    /// sign-in is gone, and has the person shown where to connect it.
    #[test]
    fn an_app_has_its_tools_called_and_is_told_how_its_service_stands() {
        let (apps, _dir, asked) = crate::composio::tests::with_site(&[(200, r#"{"result_type":"completed","data":{"n":1}}"#), (401, "{}")], true);
        let data = temp_dir("native-app");
        install_kind(&data, "echo", &std::fs::read(echo_program()).unwrap(), r#","app":{"service":"gmail","tools":["GMAIL_FETCH_EMAILS"]}"#);
        let mut p = Plugins::with_system(Box::new(Installed::scan(&data, Limits::default())), quiet(), System::with(Some(apps)));
        let stands = |p: &Plugins| match p.panel_scene().unwrap().tree.find("app").map(|n| n.kind.clone()) {
            Some(Kind::Text { text, .. }) => text,
            other => panic!("{other:?}"),
        };
        assert!(p.open_row(0, "echo").is_some());
        p.settle();
        assert_eq!((stands(&p).as_str(), p.open_app().as_deref()), ("app: Ready", Some("echo")));
        p.input(r#"!tool GMAIL_FETCH_EMAILS {"q":"x"} ;"#);
        until(&mut p, |p| echoed(p).starts_with("tool #0: Done"));
        assert!(echoed(&p).ends_with(r#"{"n":1}"#), "{}", echoed(&p));
        p.input("!tool GMAIL_SEND_EMAIL {} ;");
        until(&mut p, |p| echoed(p).starts_with("tool #1: Refused"));
        p.input("!tool GMAIL_FETCH_EMAILS {} ;");
        until(&mut p, |p| echoed(p).starts_with("tool #2: Out") && stands(p) == "app: Out");
        p.input("!tool GMAIL_FETCH_EMAILS [] ;");
        until(&mut p, |p| echoed(p).starts_with("not a tool"));
        let clicked = p.panel_event(PanelEvent::Component(pui::Event::Clicked { id: "connect".into() }));
        assert!(clicked.and(p.settle()).connect);
        drop(p);
        gone(&data);
        let asked = asked.join().unwrap();
        assert!(asked.len() == 2 && asked[0].contains(r#""arguments":{"q":"x"}"#), "the tool it does not name is asked of nobody: {asked:?}");
    }

    #[test]
    fn a_long_name_is_cut_to_the_question_s_line() {
        assert_eq!(in_width("发链接", 6), "发链接");
        assert_eq!(in_width("发链接吧", 7), "发链接…");
        assert_eq!(in_width("发链接吧", 6), "发链…");
        assert_eq!(in_width("Send a Link", 6), "Send…");
    }

    /// A plug-in that uses the account gets a pass once the person let it, who is asked for what they did in its panel, with no as
    /// the answer of Enter; it hears of every change, and is asked about again once that was taken back or they signed out.
    #[test]
    fn the_person_is_asked_before_a_plugin_uses_their_account() {
        const PASS: &str = "ysp_0123.1798761600.0123456789abcdef";
        let good = format!(r#"{{"pass":"{PASS}","seconds":3600}}"#);
        let (site, asked) = crate::account::Site::that_answers(&[(200, &good), (200, &good), (403, r#"{"error":"signInAgain"}"#), (200, &good), (200, "{}")]);
        let _account = settings::account::signed_in_for_tests(site);
        let data = temp_dir("native-account");
        install_kind(&data, "echo", &std::fs::read(echo_program()).unwrap(), r#","account":"send""#);
        let mut p = native(&data, Limits::default());
        let stands = |p: &Plugins| match p.panel_scene().unwrap().tree.find("account").map(|n| n.kind.clone()) {
            Some(Kind::Text { text, .. }) => text,
            _ => String::new(),
        };
        let asks = |p: &Plugins| p.panel_scene().unwrap().tree.find(ALLOW).is_some();
        let press = |p: &mut Plugins, id: &str| p.panel_event(PanelEvent::Component(pui::Event::Clicked { id: id.into() }));
        let granted = |n: u32| {
            let sum = PASS.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3));
            format!("pass #{n}: Granted {{ seconds: 3600 }}, FNV {sum:016x}")
        };
        assert!(p.open_row(0, "echo").is_some());
        p.settle();
        assert_eq!(stands(&p), "account: Ask");
        p.input("!pass");
        until(&mut p, |p| echoed(p).starts_with("pass #0: Declined"));
        assert!(!asks(&p), "nobody is asked for what the plug-in does by itself");

        press(&mut p, "pass");
        until(&mut p, asks);
        let question = p.panel_scene().unwrap().tree;
        let Some(Kind::Text { text, .. }) = question.find("account/title").map(|n| &n.kind) else { panic!() };
        assert!(text.contains("echo 插件"), "{text}");
        let Some(Kind::Text { text, .. }) = question.find("account/may").map(|n| &n.kind) else { panic!() };
        assert!(text.contains("夜羽"), "{text}");
        assert!(p.open_tree().is_none() && question.check().is_err(), "no plug-in has a panel with these ids");
        press(&mut p, "pass");
        assert!(asks(&p) && p.entered(), "the plug-in's own buttons are not there");
        until(&mut p, |p| !asks(p) && echoed(p).starts_with("pass #1: Declined"));

        press(&mut p, "pass");
        until(&mut p, asks);
        press(&mut p, ALLOW);
        assert!(asks(&p), "too soon to have been read");
        p.open.as_mut().unwrap().asking.as_mut().unwrap().since = Instant::now() - READ_FIRST;
        press(&mut p, ALLOW);
        until(&mut p, |p| !asks(p) && echoed(p) == granted(2) && stands(p) == "account: Ready");
        p.close();
        assert!(p.open_row(0, "echo").is_some());
        p.settle();
        assert_eq!(stands(&p), "account: Ready");
        press(&mut p, "pass");
        until(&mut p, |p| echoed(p) == granted(0));
        p.input("!pass");
        until(&mut p, |p| echoed(p).starts_with("pass #1: Again"));

        press(&mut p, "pass");
        until(&mut p, |p| p.pending == 1);
        settings::forbid_account("echo");
        // The site gives it, and the plug-in does not get it.
        until(&mut p, |p| echoed(p).starts_with("pass #2: Declined") && stands(p) == "account: Ask");
        press(&mut p, "pass");
        until(&mut p, asks);
        settings::account::sign_out_for_tests();
        until(&mut p, |p| !asks(p) && echoed(p).starts_with("pass #3: Out") && stands(p) == "account: Out");
        drop(p);
        gone(&data);
        let asked = asked.join().unwrap();
        assert!(asked[..4].iter().all(|a| a.starts_with("POST /api/app-login/send [Bearer ")) && asked[4].starts_with("POST /api/app-login/sign-out"), "nothing for what was not allowed: {asked:?}");
    }

    /// The data folder of a test goes, once the processes that worked in it have.
    pub(super) fn gone(data: &Path) {
        let t = Instant::now();
        while std::fs::remove_dir_all(data).is_err() && t.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// A plug-in past the time for one message is ended by the host; one that ends by itself, and one that does not get
    /// as far as its first answer, are said to have: each time the panel stays to say so.
    #[test]
    fn the_panel_says_how_a_native_plugin_ended() {
        let data = echo_installed("native-ends");
        install_program(&data, "no-program", b"MZ not one");
        install_program(&data, "silent", &silent_program());
        let short = Limits { time_per_message: Duration::from_secs(1), ..Limits::default() };
        for (typed, limits, said) in [
            ("echo !spin", short, TIMED_OUT),
            ("echo !exit", Limits::default(), EXITED),
            ("echo !trap", Limits::default(), EXITED),
            ("no-program", Limits::default(), NOT_STARTED),
            ("silent", Limits { time_to_start: Duration::from_millis(100), ..Limits::default() }, NOT_STARTED),
        ] {
            let mut p = native(&data, limits);
            assert!(p.open_row(0, typed).is_some(), "{typed}");
            assert!(!p.settle().closed && p.is_open(), "{typed}");
            assert_eq!(notice(&p).as_deref(), Some(said.s()), "{typed}");
            assert_eq!(p.take_opened().len(), usize::from(said != NOT_STARTED), "{typed}: recent only once it opened");
            threads_end(&p, Duration::from_secs(5));
            p.close();
            assert!(!p.is_open());
        }
        // What breaks the host's rules closes the panel.
        let mut p = native(&data, Limits::default());
        assert!(p.open_row(0, "echo !bad").is_some());
        assert!(p.settle().closed && !p.is_open());
        gone(&data);
    }

    /// Closing the panel of a plug-in at work ends its process at once, however long the host would have waited. One
    /// opened again right away waits for the one before to be gone: they share a folder.
    #[test]
    fn closing_stops_a_spinning_plugin_and_the_next_one_waits_for_it() {
        let data = echo_installed("native-stop");
        let mut p = native(&data, Limits::default());
        assert!(p.open_row(0, "echo").is_some());
        p.settle();
        p.input("!spin");
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(p.alive.load(Ordering::Acquire), 1, "still spinning");
        let stop = p.open.as_ref().unwrap().stop.clone();
        assert!(!stop.is_gone(Duration::ZERO));
        assert!(p.open_row(0, "echo").is_none(), "a panel is open");
        assert!(p.open_index(0, "again"));
        p.settle();
        assert!(stop.is_gone(Duration::ZERO), "before the next one started");
        assert_eq!(echoed(&p), "again");
        p.close();
        threads_end(&p, Duration::from_secs(5));
        gone(&data);
    }

    /// A plug-in that sends without end holds up neither the window nor its own end.
    #[test]
    fn a_native_plugin_that_goes_on_sending_is_taken_as_fast_as_the_window_takes_it() {
        let data = echo_installed("native-chatter");
        let mut p = native(&data, Limits::default());
        assert!(p.open_row(0, "echo !chatter").is_some());
        p.settle();
        std::thread::sleep(Duration::from_millis(300));
        let came: Vec<Back> = std::iter::from_fn(|| p.results.try_recv().ok()).collect();
        assert!(came.len() <= 1, "{} waiting for the window", came.len());
        came.into_iter().for_each(|b| {
            p.take(b);
        });
        // What is typed meanwhile gets there.
        p.input("!tick 1");
        until(&mut p, |p| p.panel_scene().unwrap().notice.is_some());
        p.close();
        let took = threads_end(&p, Duration::from_secs(10));
        assert!(took < Duration::from_secs(5), "{took:?}");
        gone(&data);
    }

    /// A folder put there by hand runs once it was allowed, and no longer once it is another: replaced after the list was
    /// read, it is neither started nor marked.
    #[test]
    fn a_folder_replaced_since_it_was_let_through_is_not_started() {
        let data = echo_installed("native-replaced");
        let folder = data.join("plugins").join("echo");
        std::fs::remove_file(folder.join(install::MARK)).unwrap();
        let allow = |allowance: Option<String>| {
            let mut record = Record::default();
            if let Some(a) = allowance {
                record.allow("echo", a);
            }
            install::write_record(&StdFs, &data.join(record::FILE), &record).unwrap();
        };
        kept::marked(&data, "echo").unwrap();
        allow(install::look(&StdFs, &data.join("plugins"), "echo").unwrap().allowance());
        let opens = |p: &mut Plugins| {
            assert!(p.open_row(0, "echo").is_some());
            p.settle();
            let said = notice(p);
            p.close();
            threads_end(p, Duration::from_secs(10));
            said
        };
        assert_eq!(opens(&mut native(&data, Limits::default())), None, "it runs");
        // Another folder in its place, the same but for the mark.
        let mut p = native(&data, Limits::default());
        let (mark, before) = (std::fs::read(folder.join(install::KEPT)).unwrap(), told());
        std::fs::remove_file(folder.join(install::KEPT)).unwrap();
        std::fs::remove_dir_all(data.join(kept::FOLDER)).unwrap();
        assert_eq!(opens(&mut p).as_deref(), Some(NOT_STARTED.s()));
        assert!(!folder.join(install::KEPT).exists() && !data.join(kept::FOLDER).exists(), "left as it is");
        assert_eq!(told(), before, "asked for on the plug-in's thread");
        std::fs::write(folder.join(install::KEPT), mark).unwrap();
        let mut p = native(&data, Limits::default());
        // A copy of it, mark and all, in its place.
        let away = data.join("away");
        let copy = |from: &Path, to: &Path| {
            std::fs::create_dir(to).unwrap();
            for f in std::fs::read_dir(from).unwrap().flatten() {
                std::fs::copy(f.path(), to.join(f.file_name())).unwrap();
            }
        };
        std::fs::rename(&folder, &away).unwrap();
        copy(&away, &folder);
        assert_eq!(opens(&mut p).as_deref(), Some(NOT_STARTED.s()));
        std::fs::remove_dir_all(&folder).unwrap();
        std::fs::rename(&away, &folder).unwrap();
        // The one that was allowed, and no longer is.
        let mut p = native(&data, Limits::default());
        allow(None);
        assert_eq!(opens(&mut p).as_deref(), Some(NOT_STARTED.s()));
        gone(&data);
    }

    /// Two processes of one plug-in never work in its folder at once: one that outlasts its grace is ended first, and
    /// where that does not come about the new one is not started.
    #[test]
    fn a_plugin_is_not_started_beside_one_that_does_not_end() {
        let data = echo_installed("native-beside");
        let installed = Installed::scan(&data, Limits::default());
        let start = |stop: &Stop, before: Vec<Stop>| installed.opener("echo").unwrap()(Start { stop: stop.clone(), open: true, keeper: None, wake: Arc::new(|| {}), dark: false, app: None, account: None, stays: None, before });
        let (first, second, third) = (Stop::default(), Stop::default(), Stop::default());
        let _running = start(&first, Vec::new()).unwrap();
        assert!(!first.is_gone(Duration::ZERO));
        let running = start(&second, vec![first.clone()]).unwrap();
        assert!(first.is_gone(Duration::ZERO) && !second.is_gone(Duration::ZERO));
        assert!(matches!(start(&third, vec![Stop::stuck()]), Err(Fault::Launch(_))));
        assert!(third.is_gone(Duration::ZERO), "never started");
        drop(running);
        gone(&data);
    }

    /// What a removed installation left and could not be put away is not the next one's: it is not started before.
    #[test]
    fn a_plugin_does_not_start_in_the_folder_of_a_removed_one() {
        let data = echo_installed("native-stale");
        let old = kept::folder_of(&data, "echo");
        std::fs::create_dir_all(&old).unwrap();
        std::fs::write(old.join("db"), b"old").unwrap();
        let held = std::fs::File::open(old.join("db")).unwrap();
        assert!(kept::set_aside(&data, "echo").is_err());
        let mut p = native(&data, Limits::default());
        assert!(p.open_row(0, "echo").is_some());
        p.settle();
        assert_eq!(notice(&p).as_deref(), Some(NOT_STARTED.s()));
        p.close();
        drop(held);
        assert!(p.open_row(0, "echo").is_some());
        p.settle();
        assert_eq!(notice(&p), None);
        assert!(old.is_dir() && !old.join("db").exists());
        p.close();
        threads_end(&p, Duration::from_secs(10));
        gone(&data);
    }

    /// 在后台运行 is on until it is switched off, which the rows' list follows; one that could not be written is as it was.
    #[test]
    fn whether_a_plugin_runs_in_the_background_is_written_down() {
        let data = temp_dir("store-background");
        install_kind(&data, "spin", &silent_program(), r#","background":true"#);
        store_over(&data);
        rescan();
        let stays = || current().unwrap().installed[0].stays;
        let listed = || app_scan(&data)().plugins()[0].background;
        assert!(stays() && listed());
        let before = told();
        act(PluginsAct::Background("spin".into(), false));
        assert!(!stays() && !listed() && told() > before);
        assert!(current().unwrap().installed[0].background, "it is still made to");
        // Held, the file cannot be written.
        use std::os::windows::fs::OpenOptionsExt;
        let held = std::fs::OpenOptions::new().read(true).share_mode(1).open(data.join(record::FILE)).unwrap();
        act(PluginsAct::Background("spin".into(), true));
        assert!(!stays() && current().unwrap().line().contains(text::NOT_SAVED.s()));
        drop(held);
        act(PluginsAct::Background("spin".into(), true));
        assert!(stays() && listed() && current().unwrap().line().is_empty());
        LIVE.with(|l| *l.borrow_mut() = None);
        let _ = std::fs::remove_dir_all(&data);
    }

    /// One that may run in the background is off until the person turns that on, in it or on the page. Nothing is written for one
    /// that may not, or is another by now. The list is read again whatever came of it, for the plug-in waits to hear that.
    #[test]
    fn what_a_plugin_asks_for_is_written_down_like_the_switch() {
        let data = temp_dir("store-stay");
        install_kind(&data, "may", &silent_program(), r#","panel":false,"may_stay":true"#);
        install_kind(&data, "spin", &silent_program(), "");
        store_over(&data);
        rescan();
        let shown = || current().unwrap().installed.iter().map(|p| (p.may_stay, p.may_stay && p.stays)).collect::<Vec<_>>();
        let listed = || app_scan(&data)().plugins().iter().map(|p| p.background).collect::<Vec<_>>();
        assert_eq!((shown(), listed()), (vec![(true, false), (false, false)], vec![false, false]));
        let plugins = app_scan(&data)().plugins().to_vec();
        let mark = app_scan(&data)().mark("may");
        let asks = |plugin: &Plugin, on: bool| {
            let before = told();
            stay(&Asked { plugin: plugin.clone(), mark: mark.clone(), on });
            assert!(told() > before, "{} {on}", plugin.id);
        };
        asks(&plugins[0], false);
        asks(&plugins[1], true);
        asks(&Plugin { name: "another".into(), ..plugins[0].clone() }, true);
        // The same version put there anew.
        stay(&Asked { plugin: plugins[0].clone(), mark: Some("0123456789abcdef".into()), on: true });
        assert_eq!((shown(), listed()), (vec![(true, false), (false, false)], vec![false, false]));
        asks(&plugins[0], true);
        assert_eq!((shown(), listed()), (vec![(true, true), (false, false)], vec![true, false]));
        asks(&plugins[0], true);
        assert!(shown()[0].1, "as it was");
        act(PluginsAct::Background("may".into(), false));
        assert_eq!((shown()[0], listed()), ((true, false), vec![false, false]));
        // One that cannot be written down stays as it was, and the page says so.
        use std::os::windows::fs::OpenOptionsExt;
        let held = std::fs::OpenOptions::new().read(true).share_mode(1).open(data.join(record::FILE)).unwrap();
        asks(&plugins[0], true);
        assert!(!shown()[0].1 && current().unwrap().line().contains(text::NOT_SAVED.s()));
        drop(held);
        LIVE.with(|l| *l.borrow_mut() = None);
        let _ = std::fs::remove_dir_all(&data);
    }

    /// 在输入栏显示 is offered for a plug-in made to show there, on until it is switched off; it goes on running.
    #[test]
    fn whether_a_plugin_shows_in_the_input_row_is_written_down() {
        let data = temp_dir("store-input-row");
        install_kind(&data, "spin", &silent_program(), r#","background":true,"gauges":true"#);
        install_kind(&data, "unit", &silent_program(), "");
        store_over(&data);
        rescan();
        let in_row = || current().unwrap().installed.iter().map(|p| p.in_row).collect::<Vec<_>>();
        let listed = || app_scan(&data)().plugins().iter().map(|p| (p.background, p.gauges)).collect::<Vec<_>>();
        assert_eq!((in_row(), listed()), (vec![Some(true), None], vec![(true, true), (false, false)]));
        act(PluginsAct::InRow("spin".into(), false));
        assert_eq!((in_row(), listed()), (vec![Some(false), None], vec![(true, false), (false, false)]));
        act(PluginsAct::InRow("spin".into(), true));
        assert_eq!((in_row(), listed()[0]), (vec![Some(true), None], (true, true)));
        LIVE.with(|l| *l.borrow_mut() = None);
        let _ = std::fs::remove_dir_all(&data);
    }

    /// The store changes nothing of a plug-in whose process will not go, and says so; the next try does it.
    #[test]
    fn the_store_leaves_a_plugin_alone_whose_process_does_not_end() {
        let data = temp_dir("store-still-runs");
        store_over(&data);
        install_package(&spinning_package("spin", "0.1.0", "Spin"), "Spin");
        let mut p = Plugins::scanned_with(app_scan(&data), quiet(), loopback_system());
        p.closing.push(("spin".into(), Stop::stuck()));
        let p = Rc::new(RefCell::new(p));
        let line = || current().unwrap().line();
        let version = || with_live(|l| l.found[0].plugin.as_ref().unwrap().version.to_string()).unwrap();
        let _seen = window_withdraws(&p, String::new);
        install_package(&spinning_package("spin", "0.2.0", "Spin"), "Spin");
        assert_eq!((line(), version()), (text::install_failed(text::STILL_RUNS.s()), "0.1.0".into()));
        act(PluginsAct::Remove("spin".into()));
        assert_eq!((line(), version()), (text::remove_failed(text::STILL_RUNS.s()), "0.1.0".into()));
        act(PluginsAct::Enable("spin".into(), false));
        assert_eq!(line(), text::OFF_STILL_RUNS);
        assert_eq!(read_switched_off(&data.join("plugins")), Ok(BTreeSet::from(["spin".to_string()])), "off all the same");
        act(PluginsAct::Enable("spin".into(), true));
        assert_eq!(line(), "");
        p.borrow_mut().closing.clear();
        install_package(&spinning_package("spin", "0.2.0", "Spin"), "Spin");
        assert_eq!(version(), "0.2.0");
        // Installed anew, nothing of the one before may be in the way.
        let folder = kept::folder_of(&data, "spin");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("db"), b"old").unwrap();
        let held = std::fs::File::open(folder.join("db")).unwrap();
        act(PluginsAct::Remove("spin".into()));
        install_package(&spinning_package("spin", "0.2.0", "Spin"), "Spin");
        assert_eq!(line(), text::install_failed(text::DATA_HELD.s()));
        assert!(!data.join("plugins").join("spin").exists());
        // Nor over a folder that was put there by hand meanwhile.
        install_program(&data, "spin", &silent_program());
        install_package(&spinning_package("spin", "0.2.0", "Spin"), "Spin");
        assert_eq!((line(), version()), (text::install_failed(text::DATA_HELD.s()), "0.1.0".into()));
        drop(held);
        install_package(&spinning_package("spin", "0.2.0", "Spin"), "Spin");
        assert!(version() == "0.2.0" && !folder.exists());
        no_withdraw();
        LIVE.with(|l| *l.borrow_mut() = None);
        gone(&data);
    }

    /// While the window has not taken what came, nothing more is asked of the plug-in, whatever the window sent.
    #[test]
    fn the_windows_calls_wait_until_it_took_what_came() {
        let (seen, files, pictures): (Seen, FileMap, Pictures) = Default::default();
        let script: Script = Box::new(|_, _| Ok(vec![ui(node("r", Kind::Divider))]));
        let runtime = Box::new(Once(vec![plugin("p", &["p"])], RefCell::new(Some(script)), seen.clone(), files, pictures));
        let (mut p, tasks) = Plugins::stepped(runtime, System::real(), None);
        assert!(p.open_row(0, "p").is_some());
        let turns = || (0..5).for_each(|_| {
            turn_at(&tasks, 0);
        });
        turns();
        p.input("a");
        p.set_dark(true);
        turns();
        assert_eq!(*seen.lock().unwrap(), [Got::Open], "its first tree is not taken yet");
        let back = p.results.try_recv().unwrap();
        assert!(matches!(back, Back::Opened { .. }));
        p.take(back);
        turns();
        assert_eq!(*seen.lock().unwrap(), [Got::Open], "nor is it with that it opened");
        let back = p.results.try_recv().unwrap();
        p.take(back);
        turns();
        assert_eq!(seen.lock().unwrap().len(), 2, "one more, and what came of it waits");
        run_dry(&mut p, &tasks, &mut |_, _| {});
        assert_eq!(seen.lock().unwrap()[1], Got::Input("a".into()));
        p.input("b");
        p.close();
        run_dry(&mut p, &tasks, &mut |_, _| {});
        assert!(tasks.borrow().is_empty(), "a panel that closed waits for nothing");
    }

    /// What no longer fits what the plug-in shows is not handed on, and is nothing it did.
    #[test]
    fn an_event_that_no_longer_fits_is_nothing_the_plugin_did() {
        let (seen, files, pictures): (Seen, FileMap, Pictures) = Default::default();
        let script: Script = Box::new(|_, _| Ok(vec![ui(node("r", Kind::Divider))]));
        let runtime = Box::new(Once(vec![plugin("p", &["p"])], RefCell::new(Some(script)), seen.clone(), files, pictures));
        let (mut p, tasks) = Plugins::stepped(runtime, System::real(), None);
        assert!(p.open_row(0, "p").is_some());
        run_dry(&mut p, &tasks, &mut |_, _| {});
        let send = |p: &Plugins, call| p.open.as_ref().unwrap().calls.as_ref().unwrap().send(call).unwrap();
        send(&p, Call::Event { event: pui::Event::Clicked { id: "gone".into() }, tree: 1, typed: 0 });
        send(&p, Call::Drop { zone: "gone".into(), files: Vec::new(), tree: 1, typed: 0 });
        send(&p, Call::Input("a".into()));
        run_dry(&mut p, &tasks, &mut |_, _| {});
        assert_eq!(*seen.lock().unwrap(), [Got::Open, Got::Input("a".into())]);
        let jobs = p.open.as_ref().unwrap().calls.as_ref().unwrap().status.watch.jobs();
        assert_eq!(jobs, [(health::Job::Input, 1)]);
    }

    /// A plug-in that does something all the time is told what the window has for it all the same.
    #[test]
    fn a_plugin_with_something_new_all_the_time_still_gets_the_windows_calls() {
        let (seen, files, pictures): (Seen, FileMap, Pictures) = Default::default();
        let script: Script = Box::new(|_, _| Ok(vec![ui(node("r", Kind::Divider))]));
        let runtime = Box::new(Once(vec![plugin("p", &["p"])], RefCell::new(Some(script)), seen.clone(), files, pictures));
        let (mut p, tasks) = Plugins::stepped(runtime, System::real(), None);
        assert!(p.open_row(0, "p").is_some());
        run_dry(&mut p, &tasks, &mut |_, _| {});
        let look = |p: &Plugins| p.open.as_ref().unwrap().calls.as_ref().unwrap().send(Call::Look).unwrap();
        p.input("a");
        for _ in 0..2 {
            look(&p);
            turn_at(&tasks, 0);
        }
        assert_eq!(*seen.lock().unwrap(), [Got::Open, Got::Input("a".into())]);
        // Nor when the next comes each time before the window took the last.
        look(&p);
        p.input("b");
        turn_at(&tasks, 0);
        let back = p.results.try_recv().unwrap();
        p.take(back);
        turn_at(&tasks, 0);
        for _ in 0..2 {
            p.open.as_ref().unwrap().calls.as_ref().unwrap().send(Call::Look).unwrap();
            turn_at(&tasks, 0);
        }
        assert_eq!(seen.lock().unwrap().last(), Some(&Got::Input("b".into())));
        p.close();
        run_dry(&mut p, &tasks, &mut |_, _| {});
    }

    /// Before the store changes a plug-in's files its process is gone, whatever it was at.
    #[test]
    fn a_withdrawn_native_plugins_process_is_gone_at_once() {
        let data = echo_installed("native-withdraw");
        for typed in ["echo", "echo !spin"] {
            let mut p = native(&data, Limits::default());
            assert!(p.open_row(0, typed).is_some());
            until(&mut p, |p| p.panel_scene().is_some_and(|s| s.tree.find("typed").is_some()));
            let stop = p.open.as_ref().unwrap().stop.clone();
            assert!(!stop.is_gone(Duration::ZERO));
            let (out, ended) = p.withdraw("echo");
            assert!(out.closed && ended);
            assert!(stop.is_gone(Duration::ZERO), "{typed}");
            std::fs::rename(data.join("plugins").join("echo"), data.join("moved")).unwrap();
            std::fs::rename(data.join("moved"), data.join("plugins").join("echo")).unwrap();
            threads_end(&p, Duration::from_secs(5));
        }
        gone(&data);
    }

    /// Moving over (`docs/08-plugins/native.md`, section 8): a plug-in made for the sandbox with a record of its own, a
    /// start of this program, the store's update, and the record is there when the new one opens.
    #[test]
    fn a_record_from_before_the_plugins_were_programs_is_there_after_the_update() {
        let data = temp_dir("native-move");
        let folder = data.join("plugins").join("echo");
        std::fs::create_dir_all(&folder).unwrap();
        let old = r#"{"api":1,"id":"echo","name":"Echo","version":"0.1.0","author":"t","keywords":["echo"],"entry":"echo.wasm","permissions":{"files":["read"]}}"#;
        std::fs::write(folder.join("plugin.json"), old).unwrap();
        std::fs::write(folder.join("echo.wasm"), b"\0asm\x01\0\0\0").unwrap();
        std::fs::write(folder.join(install::MARK), b"17").unwrap();
        let mut keeper = Keeper::new(&data, "echo");
        keeper.load();
        assert_eq!(keeper.save(b"key", &|| true), SaveOutcome::Saved);

        start("0.0.0", true, &data, true, HWND::default());
        let (loaded, broken) = with_live(|l| installed_now(l)).unwrap();
        assert!(loaded.is_empty() && broken.len() == 1 && broken[0].outdated, "{broken:?}");
        assert!(Installed::scan(&data, Limits::default()).plugins().is_empty(), "it is not started");
        install_package(&package_of("echo", "0.2.0", "Echo", &std::fs::read(echo_program()).unwrap()), "Echo");
        let mut p = native(&data, Limits::default());
        assert!(p.open_row(0, "echo").is_some());
        p.settle();
        assert_eq!(echoed(&p), "record of 3: key");
        drop(p);
        LIVE.with(|l| *l.borrow_mut() = None);
        gone(&data);
    }

    /// 打开 is offered for one that opens a window of its own as for one with a panel.
    #[test]
    fn one_with_its_own_window_is_opened_from_the_centre_too() {
        let data = temp_dir("native-own-window");
        install(&data, "own");
        let file = data.join("plugins").join("own").join("plugin.json");
        let mut manifest: serde_json::Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        manifest["panel"] = false.into();
        std::fs::write(&file, manifest.to_string()).unwrap();
        assert!(!Installed::scan(&data, Limits::default()).plugins()[0].opens_panel());
        store_over(&data);
        assert_eq!(with_live(|l| installed_now(l).0.iter().map(|p| (p.id.clone(), p.opens())).collect::<Vec<_>>()).unwrap(), [("own".to_string(), true)]);
        LIVE.with(|l| *l.borrow_mut() = None);
        gone(&data);
    }

    /// A folder put there by hand is shown and not started, until the person allows it; the answer is kept.
    #[test]
    fn a_folder_put_there_by_hand_is_started_once_the_person_allows_it() {
        let data = temp_dir("native-hand");
        install(&data, "hand");
        std::fs::remove_file(data.join("plugins").join("hand").join(install::MARK)).unwrap();
        store_over(&data);
        let shown = || with_live(|l| installed_now(l).0.iter().map(|p| (p.hand_made, p.may_run)).collect::<Vec<_>>()).unwrap();
        let listed = || Installed::scan(&data, Limits::default()).plugins().len();
        assert_eq!((shown(), listed()), (vec![(true, false)], 0));
        let before = told();
        allow_shown("hand");
        assert!(told() > before);
        assert_eq!((shown(), listed()), (vec![(true, true)], 1));
        // Another folder in its place is not the one allowed.
        std::fs::remove_dir_all(data.join("plugins").join("hand")).unwrap();
        install(&data, "hand");
        std::fs::remove_file(data.join("plugins").join("hand").join(install::MARK)).unwrap();
        assert_eq!(listed(), 0);
        // Allowing the one the page showed allows no other, and marks none.
        let folder = data.join("plugins").join("hand");
        rescan();
        let place = current().unwrap().installed[0].place.clone();
        for changed in ["another folder", "another program"] {
            if changed == "another folder" {
                std::fs::rename(&folder, data.join("away")).unwrap();
                install(&data, "hand");
                std::fs::remove_file(folder.join(install::MARK)).unwrap();
            } else {
                std::fs::write(folder.join("plugin.json"), std::fs::read_to_string(folder.join("plugin.json")).unwrap().replace("0.1.0", "0.1.1")).unwrap();
            }
            let place = if changed == "another folder" { place.clone() } else { current().unwrap().installed[0].place.clone() };
            act(PluginsAct::Allow { id: "hand".into(), place });
            assert_eq!(current().unwrap().line(), text::FOLDER_CHANGED, "{changed}");
            assert_eq!((shown(), listed()), (vec![(true, false)], 0), "{changed}");
            assert!(!folder.join(install::KEPT).exists(), "{changed}");
        }
        // One with a mark of the store's that the store did not put there is asked about as well.
        std::fs::write(folder.join(install::MARK), b"99").unwrap();
        rescan();
        assert_eq!((shown(), listed()), (vec![(true, false)], 0));
        allow_shown("hand");
        assert_eq!((shown(), listed()), (vec![(true, true)], 1));
        assert!(!Installed::scan(&data, Limits::default()).listed("hand"), "no record about another calls it by its name");
        LIVE.with(|l| *l.borrow_mut() = None);
        gone(&data);
    }

    /// The folder a plug-in's program works in goes with the plug-in, and a start takes away what is left of those gone.
    #[test]
    fn a_plugins_own_folder_goes_with_it() {
        let data = temp_dir("native-folder");
        store_over(&data);
        let of = |id: &str| {
            let folder = kept::folder_of(&data, id);
            std::fs::create_dir_all(folder.join("deep")).unwrap();
            std::fs::write(folder.join("deep").join("db"), b"x").unwrap();
            folder
        };
        install_package(&spinning_package("spin", "0.1.0", "Spin"), "Spin");
        install_package(&spinning_package("stay", "0.1.0", "Stay"), "Stay");
        let (spin, stay, stray) = (of("spin"), of("stay"), of("stray"));
        install_package(&spinning_package("spin", "0.2.0", "Spin"), "Spin");
        assert!(spin.join("deep").join("db").exists(), "an update leaves it");
        act(PluginsAct::Remove("spin".into()));
        assert!(!spin.exists(), "at once, so that one installed again starts with nothing");
        LIVE.with(|l| *l.borrow_mut() = None);
        start("0.0.0", true, &data, true, HWND::default());
        let left = || std::fs::read_dir(data.join(kept::FOLDER)).unwrap().count();
        let t = Instant::now();
        while left() > 1 {
            assert!(t.elapsed() < Duration::from_secs(10), "deleted on a thread of its own");
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(stay.join("deep").join("db").exists() && !stray.exists());
        LIVE.with(|l| *l.borrow_mut() = None);
        gone(&data);
    }

    /// The test builds list the installed plug-ins and then the mock; an id listed already is not listed twice, and
    /// each opens from its own runtime.
    #[test]
    fn a_chain_lists_each_runtimes_plugins_once() {
        let data = temp_dir("chain");
        install(&data, "spin");
        let chain = Chain::new(vec![Box::new(Installed::scan(&data, Limits::default())), Box::new(mock::MockRuntime::new()), Box::new(mock::MockRuntime::new())]);
        assert_eq!(chain.plugins().iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), ["spin", mock::ID]);
        assert!(chain.opener("spin").is_some() && chain.opener(mock::ID).is_some() && chain.opener("none").is_none());
        let _ = std::fs::remove_dir_all(&data);
    }

    /// The system's HTTP as the program has it, but for an address of any kind: the tests' server is plain `http` on
    /// the loopback, which the session never lets a plug-in name. No Downloads folder, no Explorer.
    fn loopback_system() -> System {
        System {
            downloads: Arc::new(|| None),
            reveal: Arc::new(|_: &Path| {}),
            http: Arc::new(|job: &HttpJob, cancelled: &dyn Fn() -> bool| send_http(job, "FinalTools/0.0.0-test", &Arriving::default(), cancelled)),
            services: None,
        }
    }

    /// A server of the test's own on 127.0.0.1: each connection's request (head and body) is read and kept, then
    /// `reply` answers on the stream.
    /// The requests a test's server read: each one's head and body.
    pub(super) type Requests = Arc<Mutex<Vec<(String, Vec<u8>)>>>;

    pub(super) fn local_server(reply: impl Fn(&str, &[u8], &mut std::net::TcpStream) + Send + Sync + 'static) -> (u16, Requests) {
        use std::io::Read as _;
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a loopback port");
        let port = listener.local_addr().unwrap().port();
        let seen: Requests = Arc::default();
        let (kept, reply) = (seen.clone(), Arc::new(reply));
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { break };
                let (kept, reply) = (kept.clone(), reply.clone());
                std::thread::spawn(move || {
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
                    let mut data = Vec::new();
                    let mut buf = [0u8; 4096];
                    let end = loop {
                        if let Some(i) = data.windows(4).position(|w| w == b"\r\n\r\n") {
                            break i + 4;
                        }
                        match stream.read(&mut buf) {
                            Ok(n) if n > 0 => data.extend_from_slice(&buf[..n]),
                            _ => return,
                        }
                    };
                    let head = String::from_utf8_lossy(&data[..end]).to_string();
                    let want: usize = head
                        .lines()
                        .find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse().unwrap_or(0)))
                        .unwrap_or(0);
                    let mut body = data[end..].to_vec();
                    while body.len() < want {
                        match stream.read(&mut buf) {
                            Ok(n) if n > 0 => body.extend_from_slice(&buf[..n]),
                            _ => break,
                        }
                    }
                    kept.lock().unwrap().push((head.clone(), body.clone()));
                    reply(&head, &body, &mut stream);
                });
            }
        });
        (port, seen)
    }

    /// What the tests' requests wait: the protocol's default.
    const WAIT: Duration = Duration::from_secs(ft_plugin_core::protocol::DEFAULT_WAIT as u64);

    fn http_action(request: u32, method: Method, port: u16, path: &str, body: &[u8]) -> Action {
        let url = format!("http://127.0.0.1:{port}{path}");
        let target = ft_plugin_core::url::parse(&url).unwrap();
        Action::Http { request: RequestId(request), method, url, target, headers: vec![Header { name: "X-Plugin".into(), value: "p".into() }], body: body.to_vec(), wait: WAIT, after: Duration::ZERO }
    }

    /// #61: a plug-in's request goes out on the HTTP thread through the update module's WinHTTP, to a server of the
    /// test's own, and the answer (status, headers, body) reaches the plug-in; a redirect comes back as it is.
    #[test]
    fn a_request_goes_out_on_the_http_thread_and_its_answer_reaches_the_plugin() {
        use std::io::Write as _;
        let (port, seen) = local_server(|head, body, s| {
            let (status, extra, out): (&str, String, Vec<u8>) = if head.starts_with("GET /moved ") {
                ("302 Found", "Location: /elsewhere\r\n".into(), Vec::new())
            } else {
                ("200 OK", format!("X-Got: {}\r\n", body.len()), b"shrunk!".to_vec())
            };
            let _ = write!(s, "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n{extra}\r\n", out.len());
            let _ = s.write_all(&out);
        });
        let script: Script = Box::new(move |got, _| {
            Ok(match got {
                Got::Open => vec![ui(node("t", Kind::Text { text: "t".into(), style: TextStyle::Body }))],
                Got::Input(t) if t == "go" => vec![http_action(1, Method::Post, port, "/shrink?k=1", &[9u8; 70_000]), http_action(2, Method::Get, port, "/moved", &[])],
                _ => vec![],
            })
        });
        let (seen_by_plugin, files, pictures): (Seen, FileMap, Pictures) = Default::default();
        let mut p = Plugins::with_system(Box::new(Once(vec![plugin("p", &["p"])], RefCell::new(Some(script)), seen_by_plugin.clone(), files, pictures)), quiet(), loopback_system());
        assert!(p.open_row(0, "p go").is_some());
        p.settle();
        // They go out side by side, so either may be first.
        let mut answers: Vec<Got> = seen_by_plugin.lock().unwrap().iter().filter(|g| matches!(g, Got::Http { .. })).cloned().collect();
        answers.sort_by_key(|g| if let Got::Http { request, .. } = g { request.0 } else { 0 });
        assert_eq!(answers.len(), 2, "both answered: {answers:?}");
        match &answers[0] {
            Got::Http { request, outcome: HttpOutcome::Response { status: 200, headers }, len: 7 } => {
                assert_eq!(*request, RequestId(1));
                assert!(headers.iter().any(|h| h.name == "X-Got" && h.value == "70000"), "{headers:?}");
            }
            other => panic!("the first answer: {other:?}"),
        }
        match &answers[1] {
            Got::Http { request, outcome: HttpOutcome::Response { status: 302, headers }, len: 0 } => {
                assert_eq!(*request, RequestId(2));
                assert!(headers.iter().any(|h| h.name.eq_ignore_ascii_case("location") && h.value == "/elsewhere"));
            }
            other => panic!("the redirect: {other:?}"),
        }
        let mut seen = seen.lock().unwrap().clone();
        seen.sort_by_key(|(head, _)| !head.starts_with("POST "));
        assert_eq!(seen.len(), 2, "the redirect was not followed");
        assert!(seen[0].0.starts_with("POST /shrink?k=1 HTTP/1.1") && seen[0].0.contains("X-Plugin: p"), "{}", seen[0].0);
        assert_eq!(seen[0].1.len(), 70_000);
        assert!(p.open.as_ref().unwrap().pieces(Hold::Send) == 0 && p.open.as_ref().unwrap().count(Hold::Send) == 0, "the count comes off");
        p.close();
    }

    /// #61: the program's own system refuses an address that is not `https` (the session let none through; this is
    /// the second look) without a connection.
    #[test]
    fn the_program_refuses_a_request_that_is_not_https() {
        let job = HttpJob { method: Method::Get, target: ft_plugin_core::url::parse("http://127.0.0.1:9/").unwrap(), headers: vec![], body: vec![], wait: WAIT, after: Duration::ZERO };
        assert_eq!((System::real().http)(&job, &|| false), Some((HttpOutcome::Refused, Vec::new())));
    }

    /// #61: closing the panel cancels its request on the way: the body stops being read, and nothing is answered.
    #[test]
    fn closing_the_panel_cancels_its_request() {
        use std::io::Write as _;
        let sent = Arc::new(AtomicUsize::new(0));
        let (began_tx, began) = mpsc::channel::<()>();
        let began_tx = Mutex::new(began_tx);
        let counted = sent.clone();
        let total = 64 * 1024 * 200;
        let (port, _) = local_server(move |_, _, s| {
            if write!(s, "HTTP/1.1 200 OK\r\nContent-Length: {total}\r\nConnection: close\r\n\r\n").is_err() {
                return;
            }
            let chunk = vec![0u8; 64 * 1024];
            for i in 0..200 {
                if s.write_all(&chunk).and_then(|_| s.flush()).is_err() {
                    return;
                }
                counted.fetch_add(chunk.len(), Ordering::SeqCst);
                if i == 0 {
                    let _ = began_tx.lock().unwrap().send(());
                }
                std::thread::sleep(Duration::from_millis(25));
            }
        });
        let script: Script = Box::new(move |got, _| {
            Ok(match got {
                Got::Open => vec![ui(node("t", Kind::Text { text: "t".into(), style: TextStyle::Body })), http_action(1, Method::Get, port, "/slow", &[])],
                _ => vec![],
            })
        });
        let (seen_by_plugin, files, pictures): (Seen, FileMap, Pictures) = Default::default();
        let mut p = Plugins::with_system(Box::new(Once(vec![plugin("p", &["p"])], RefCell::new(Some(script)), seen_by_plugin.clone(), files, pictures)), quiet(), loopback_system());
        assert!(p.open_row(0, "p").is_some());
        answered(&mut p);
        began.recv_timeout(Duration::from_secs(20)).expect("the answer began");
        p.close();
        let t = Instant::now();
        p.settle();
        assert!(t.elapsed() < Duration::from_secs(5), "the request ended within a round or two: {:?}", t.elapsed());
        std::thread::sleep(Duration::from_millis(500));
        assert!(sent.load(Ordering::SeqCst) < total, "the server could not send it all: {}", sent.load(Ordering::SeqCst));
        assert!(!seen_by_plugin.lock().unwrap().iter().any(|g| matches!(g, Got::Http { .. })), "nothing answered to a closed panel");
    }

    /// #61: requests on their way are bounded: one past the limit is answered `unreachable` at once, and the others
    /// are answered when the system's HTTP comes back.
    #[test]
    fn requests_on_their_way_are_bounded() {
        let release = Arc::new(AtomicBool::new(false));
        let held = release.clone();
        let system = System {
            downloads: Arc::new(|| None),
            reveal: Arc::new(|_: &Path| {}),
            http: Arc::new(move |_: &HttpJob, _: &dyn Fn() -> bool| {
                while !held.load(Ordering::SeqCst) {
                    std::thread::sleep(Duration::from_millis(5));
                }
                Some((HttpOutcome::Response { status: 204, headers: vec![] }, Vec::new()))
            }),
            services: None,
        };
        let script: Script = Box::new(move |got, _| {
            Ok(match got {
                Got::Open => vec![ui(node("t", Kind::Text { text: "t".into(), style: TextStyle::Body }))],
                Got::Input(t) if t == "many" => (1..=MAX_REQUESTS as u32 + 1).map(|r| http_action(r, Method::Get, 9, "/", &[])).collect(),
                _ => vec![],
            })
        });
        let (seen_by_plugin, files, pictures): (Seen, FileMap, Pictures) = Default::default();
        let mut p = Plugins::with_system(Box::new(Once(vec![plugin("p", &["p"])], RefCell::new(Some(script)), seen_by_plugin.clone(), files, pictures)), quiet(), system);
        assert!(p.open_row(0, "p many").is_some());
        answered(&mut p);
        let http = |s: &Seen| s.lock().unwrap().iter().filter_map(|g| if let Got::Http { request, outcome, .. } = g { Some((request.0, outcome.clone())) } else { None }).collect::<Vec<_>>();
        assert_eq!(http(&seen_by_plugin), [(MAX_REQUESTS as u32 + 1, HttpOutcome::Unreachable)], "the one past the limit, at once");
        release.store(true, Ordering::SeqCst);
        p.settle();
        assert_eq!(http(&seen_by_plugin).len(), MAX_REQUESTS + 1);
        p.close();
    }

    /// As many requests as a plug-in may have on their way are at the server together: each answer waits here until all
    /// of them are asked for.
    #[test]
    fn a_plugins_requests_go_out_side_by_side() {
        let (waiting, most) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
        let (w, m) = (waiting.clone(), most.clone());
        let system = System {
            downloads: Arc::new(|| None),
            reveal: Arc::new(|_: &Path| {}),
            http: Arc::new(move |_: &HttpJob, _: &dyn Fn() -> bool| {
                m.fetch_max(w.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
                let until = Instant::now() + Duration::from_secs(20);
                while m.load(Ordering::SeqCst) < MAX_REQUESTS && Instant::now() < until {
                    std::thread::sleep(Duration::from_millis(1));
                }
                w.fetch_sub(1, Ordering::SeqCst);
                Some((HttpOutcome::Response { status: 204, headers: vec![] }, Vec::new()))
            }),
            services: None,
        };
        let script: Script = Box::new(move |got, _| {
            Ok(match got {
                Got::Open => vec![ui(node("t", Kind::Divider))],
                Got::Input(_) => (1..=MAX_REQUESTS as u32).map(|r| http_action(r, Method::Get, 9, "/", &[])).collect(),
                _ => vec![],
            })
        });
        let (seen, files, pictures): (Seen, FileMap, Pictures) = Default::default();
        let mut p = Plugins::with_system(Box::new(Once(vec![plugin("p", &["p"])], RefCell::new(Some(script)), seen.clone(), files, pictures)), quiet(), system);
        assert!(p.open_row(0, "p go").is_some());
        p.settle();
        assert_eq!(most.load(Ordering::SeqCst), MAX_REQUESTS);
        assert_eq!(http_answers(&seen).len(), MAX_REQUESTS);
        assert_eq!(p.http.as_ref().unwrap().started, MAX_REQUESTS);
        p.input("again");
        p.settle();
        assert_eq!(http_answers(&seen).len(), 2 * MAX_REQUESTS);
        assert_eq!(p.http.as_ref().unwrap().started, MAX_REQUESTS, "the loops there are serve the next");
        p.close();
    }

    /// A request held back is sent once its time is over, and not at all once its panel closed.
    #[test]
    fn a_request_held_back_is_sent_after_its_time_unless_cancelled() {
        let after = Duration::from_millis(120);
        let t = Instant::now();
        assert!(held_back(after, &|| false) && t.elapsed() >= after);
        assert!(held_back(Duration::ZERO, &|| false));
        let (t, asked) = (Instant::now(), std::cell::Cell::new(0));
        assert!(!held_back(Duration::from_secs(300), &|| asked.replace(asked.get() + 1) == 2));
        assert!(t.elapsed() < Duration::from_secs(20));
    }

    /// The answers being received side by side share one limit, and each gives its part back when it ends.
    #[test]
    fn answers_arriving_together_share_one_limit() {
        let arriving = Arriving::default();
        let arrival = || Arrival { all: &arriving.0, taken: Default::default() };
        let (a, b) = (arrival(), arrival());
        assert!(a.grow(4, 10) && a.grow(6, 10) && b.grow(4, 10));
        assert!(!b.grow(5, 10) && !a.grow(7, 10), "one byte past it");
        drop(a);
        assert!(b.grow(10, 10));
        drop(b);
        assert_eq!(arriving.0.load(Ordering::SeqCst), 0);
    }

    /// The scripted plug-in, with a place for its record.
    struct Kept(Once, Keeper);

    impl Runtime for Kept {
        fn plugins(&self) -> &[Plugin] {
            self.0.plugins()
        }
        fn icon(&self, id: &str) -> Option<Vec<u8>> {
            self.0.icon(id)
        }
        fn opener(&self, id: &str) -> Option<Opener> {
            self.0.opener(id)
        }
        fn keeper(&self, _: &str) -> Option<Keeper> {
            Some(self.1.clone())
        }
    }

    /// The place of plug-in `p`'s record, read once as at an `Open`, which the scripted plug-in has none of.
    fn opened(data: &Path) -> Keeper {
        kept::put(data, "p", "1");
        let mut keeper = Keeper::new(data, "p");
        assert_eq!(keeper.load(), ft_plugin_host::Record::Empty);
        keeper
    }

    /// A plug-in that saves what is typed, to be opened once.
    fn saver(keeper: Option<Keeper>) -> (Box<dyn Runtime>, Seen) {
        let script: Script = Box::new(|got, _| {
            Ok(match got {
                Got::Open => vec![ui(node("t", Kind::Divider))],
                Got::Input(t) => vec![Action::Save { request: RequestId(1), bytes: t.clone().into_bytes() }],
                _ => vec![],
            })
        });
        let (seen, files, pictures): (Seen, FileMap, Pictures) = Default::default();
        let once = Once(vec![plugin("p", &["p"])], RefCell::new(Some(script)), seen.clone(), files, pictures);
        match keeper {
            Some(k) => (Box::new(Kept(once, k)), seen),
            None => (Box::new(once), seen),
        }
    }

    /// The same, opened.
    fn saving(keeper: Option<Keeper>) -> (Plugins, Rc<RefCell<Vec<Task>>>, Seen) {
        let (runtime, seen) = saver(keeper);
        let (mut p, tasks) = Plugins::stepped(runtime, loopback_system(), None);
        assert!(p.open_row(0, "p").is_some());
        run_dry(&mut p, &tasks, &mut |_, _| {});
        (p, tasks, seen)
    }

    /// A record is saved where the plug-in's next panel finds it, and answered; a plug-in nothing is kept for is told
    /// `failed`.
    #[test]
    fn a_plugins_record_is_saved_and_answered() {
        let data = temp_dir("saved");
        let mut keeper = opened(&data);
        for (k, outcome, kept) in [(Some(keeper.clone()), SaveOutcome::Saved, ft_plugin_host::Record::Data(b"abc".to_vec())), (None, SaveOutcome::Failed, ft_plugin_host::Record::Empty)] {
            let _ = std::fs::remove_dir_all(data.join(kept::FOLDER));
            let (mut p, tasks, seen) = saving(k);
            p.input("abc");
            run_dry(&mut p, &tasks, &mut |_, _| {});
            assert_eq!(seen.lock().unwrap().last(), Some(&Got::Saved { request: RequestId(1), outcome }));
            assert_eq!(keeper.load(), kept);
        }
        let _ = std::fs::remove_dir_all(&data);
    }

    /// The record is on disk before the window hears of it, so closing the panel then loses nothing; a plug-in the
    /// store withdrew, or one whose panel another took over, writes nothing any more.
    #[test]
    fn a_record_outlives_a_panel_closed_at_once_and_nothing_is_saved_after_a_stop() {
        let data = temp_dir("saved-late");
        let mut keeper = opened(&data);
        let (mut p, tasks, _) = saving(Some(keeper.clone()));
        p.input("kept");
        assert_eq!(turn_at(&tasks, 0), Turn::Did);
        p.close();
        assert_eq!(keeper.load(), ft_plugin_host::Record::Data(b"kept".to_vec()));

        let (stop, newest, edited, some) = (Stop::default(), AtomicU64::new(3), AtomicU64::new(0), Some(keeper.clone()));
        assert_eq!(keeping(&some, &stop, (&newest, 3), (&edited, None))(b"closed since"), SaveOutcome::Saved);
        newest.store(4, Ordering::SeqCst);
        assert_eq!(keeping(&some, &stop, (&newest, 3), (&edited, None))(b"another panel"), SaveOutcome::Failed);
        newest.store(3, Ordering::SeqCst);
        stop.stop();
        assert_eq!(keeping(&some, &stop, (&newest, 3), (&edited, None))(b"stopped"), SaveOutcome::Failed);
        assert_eq!(keeper.load(), ft_plugin_host::Record::Data(b"closed since".to_vec()));
        // For its settings only as long as they were not opened again, nor another process of it started: looked at as it is saved.
        let (stop, for_settings) = (Stop::default(), Some(7));
        let save = keeping(&some, &stop, (&newest, 0), (&edited, for_settings));
        assert_eq!(save(b"not open"), SaveOutcome::Failed);
        edited.store(8, Ordering::SeqCst);
        assert_eq!(save(b"set"), SaveOutcome::Saved);
        for other in [9, 0] {
            edited.store(other, Ordering::SeqCst);
            assert_eq!(save(b"late"), SaveOutcome::Failed, "{other}");
        }
        assert_eq!(keeper.load(), ft_plugin_host::Record::Data(b"set".to_vec()));
        let _ = std::fs::remove_dir_all(&data);
    }

    /// A save that comes late, once the plug-in's next panel saved and closed too, does not write over that one's.
    #[test]
    fn a_late_save_of_an_earlier_panel_does_not_replace_a_newer_record() {
        let data = temp_dir("saved-twice");
        let mut keeper = opened(&data);
        let (mut p, tasks, _) = saving(Some(keeper.clone()));
        let (first, newest) = (p.open.as_ref().unwrap().gen, p.newest["p"].clone());
        p.close();
        assert_eq!(newest.load(Ordering::SeqCst), first, "closed, and still the newest: its save would be done");
        p.runtime = saver(Some(keeper.clone())).0;
        assert!(p.open_row(0, "p").is_some());
        p.input("newer");
        run_dry(&mut p, &tasks, &mut |_, _| {});
        p.close();
        run_dry(&mut p, &tasks, &mut |_, _| {});
        assert_eq!(p.live.load(Ordering::SeqCst), 0, "no panel is open");
        assert_eq!(keeping(&Some(keeper.clone()), &Stop::default(), (&newest, first), (&AtomicU64::new(0), None))(b"older"), SaveOutcome::Failed);
        assert_eq!(keeper.load(), ft_plugin_host::Record::Data(b"newer".to_vec()));
        let _ = std::fs::remove_dir_all(&data);
    }

    /// A mark the disk does not give is not taken for none: nothing is kept under it.
    #[test]
    fn a_mark_that_cannot_be_read_keeps_nothing() {
        for mark in [ft_plugin_store::install::MARK, ft_plugin_store::install::KEPT] {
            let data = temp_dir("saved-mark");
            install(&data, "spin");
            std::fs::remove_file(data.join("plugins").join("spin").join(ft_plugin_store::install::MARK)).unwrap();
            let file = data.join("plugins").join("spin").join(mark);
            std::fs::create_dir(&file).unwrap();
            let keeper = || Keeper::new(&data, "spin");
            let mut unread = keeper();
            assert_eq!(unread.load(), ft_plugin_host::Record::Failed, "{mark}");
            assert_eq!(unread.save(b"x", &|| true), SaveOutcome::Failed, "{mark}");
            std::fs::remove_dir(&file).unwrap();
            assert_eq!(keeper().load(), ft_plugin_host::Record::Empty, "a folder not made by the installer has none");
            let _ = std::fs::remove_dir_all(&data);
        }
    }

    /// Each panel has its own word on which installation it is of: one opened late does not change another's.
    #[test]
    fn each_panel_has_a_keeper_of_its_own() {
        let data = temp_dir("saved-own");
        install(&data, "spin");
        kept::put(&data, "spin", "17");
        by_store(&data, "spin", "17");
        let installed = Installed::scan(&data, Limits::default());
        let (mut one, mut other) = (installed.keeper("spin").unwrap(), installed.keeper("spin").unwrap());
        assert_eq!(one.load(), ft_plugin_host::Record::Empty);
        kept::put(&data, "spin", "18");
        assert_eq!(other.load(), ft_plugin_host::Record::Empty);
        assert_eq!(one.save(b"x", &|| true), SaveOutcome::Failed);
        assert_eq!(other.save(b"y", &|| true), SaveOutcome::Saved);
        assert!(!one.in_place() && other.in_place());
        assert!(installed.keeper("none").is_none());
        let _ = std::fs::remove_dir_all(&data);
    }

    /// The store's update of a plug-in put in its folder by hand gives it a mark; its record stays its own, and goes
    /// with it.
    #[test]
    fn a_record_of_a_folder_put_by_hand_stays_through_an_update() {
        let data = temp_dir("saved-hand");
        store_over(&data);
        install(&data, "spin");
        std::fs::remove_file(data.join("plugins").join("spin").join(install::MARK)).unwrap();
        allow_shown("spin");
        let keeper = || Installed::scan(&data, Limits::default()).keeper("spin").expect("installed");
        let mut first = keeper();
        assert_eq!(first.load(), ft_plugin_host::Record::Empty);
        assert_eq!(first.save(b"key", &|| true), SaveOutcome::Saved);
        for version in ["0.2.0", "0.3.0"] {
            install_package(&spinning_package("spin", version, "Spin"), "Spin");
            assert_eq!(keeper().load(), ft_plugin_host::Record::Data(b"key".to_vec()), "{version}");
        }
        act(PluginsAct::Remove("spin".into()));
        let until = Instant::now() + Duration::from_secs(20);
        while std::fs::read_dir(data.join(kept::FOLDER)).unwrap().count() > 0 {
            assert!(Instant::now() < until, "deleted on a thread of its own");
            std::thread::sleep(Duration::from_millis(5));
        }
        LIVE.with(|l| *l.borrow_mut() = None);
        let _ = std::fs::remove_dir_all(&data);
    }

    /// An update keeps the plug-in's record; a removal deletes it.
    #[test]
    fn a_record_stays_through_an_update_and_goes_with_the_plugin() {
        let data = temp_dir("saved-store");
        store_over(&data);
        let keeper = || Installed::scan(&data, Limits::default()).keeper("spin").expect("installed");
        install_package(&spinning_package("spin", "0.1.0", "Spin"), "Spin");
        let mut first = keeper();
        assert_eq!(first.load(), ft_plugin_host::Record::Empty);
        assert_eq!(first.save(b"key", &|| true), SaveOutcome::Saved);
        install_package(&spinning_package("spin", "0.2.0", "Spin"), "Spin");
        assert_eq!(keeper().load(), ft_plugin_host::Record::Data(b"key".to_vec()));
        act(PluginsAct::Remove("spin".into()));
        let until = Instant::now() + Duration::from_secs(20);
        while std::fs::read_dir(data.join(kept::FOLDER)).unwrap().count() > 0 {
            assert!(Instant::now() < until, "deleted on a thread of its own");
            std::thread::sleep(Duration::from_millis(5));
        }
        install_package(&spinning_package("spin", "0.2.0", "Spin"), "Spin");
        assert_eq!(keeper().load(), ft_plugin_host::Record::Empty);
        LIVE.with(|l| *l.borrow_mut() = None);
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn retry_with_only_a_backup_keeps_the_installations_working_folder() {
        for noted in [false, true] {
            let data = temp_dir(&format!("store-backup-{noted}"));
            store_over(&data);
            install_package(&spinning_package("spin", "0.1.0", "Spin"), "Spin");
            let plugins = install::folder(&data);
            let live = install::plugin_dir(&plugins, "spin");
            let mark = std::fs::read(live.join(install::MARK)).unwrap();
            let work = kept::folder_of(&data, "spin");
            std::fs::create_dir_all(&work).unwrap();
            std::fs::write(work.join("db"), b"saved").unwrap();
            if noted {
                // A removal cut short before it moved the installation.
                assert!(kept::leaves(&data, "spin").unwrap());
            }
            let backup = plugins.join(install::STAGING).join(install::staged_name("spin", "1", install::Kind::Backup));
            std::fs::rename(&live, &backup).unwrap();
            install_package(&spinning_package("spin", "0.2.0", "Spin"), "Spin");
            assert!(current().unwrap().outcomes[0].ok);
            assert_eq!(std::fs::read(live.join(install::MARK)).unwrap(), mark);
            assert_eq!(std::fs::read(work.join("db")).unwrap(), b"saved");
            LIVE.with(|l| *l.borrow_mut() = None);
            let _ = std::fs::remove_dir_all(&data);
        }
    }

    fn install(data: &Path, id: &str) {
        install_program(data, id, &silent_program());
    }

    /// Plug-in `id` as the store leaves it, with this program.
    pub(super) fn install_program(data: &Path, id: &str, program: &[u8]) {
        install_kind(data, id, program, "");
    }

    /// With more fields of the manifest: `, "background": true`.
    pub(super) fn install_kind(data: &Path, id: &str, program: &[u8], more: &str) {
        let folder = data.join("plugins").join(id);
        std::fs::create_dir_all(&folder).unwrap();
        let text = format!(r#"{{"api":2,"id":"{id}","name":"{id} 插件","version":"0.1.0","author":"t","keywords":["{id}"],"entry":"p.exe"{more}}}"#);
        std::fs::write(folder.join("plugin.json"), text).unwrap();
        std::fs::write(folder.join("p.exe"), program).unwrap();
        std::fs::write(folder.join(install::MARK), b"1").unwrap();
        by_store(data, id, "1");
    }

    /// `plugins.json` says the store made the installation `mark` of `id`.
    fn by_store(data: &Path, id: &str, mark: &str) {
        let file = data.join(record::FILE);
        let mut record = install::read_record(&StdFs, &file).unwrap().unwrap();
        let place = StdFs.place(&data.join("plugins").join(id)).unwrap();
        record.plugins.entry(id.into()).or_default().placed = Some(install::folder_name(mark, &place));
        install::write_record(&StdFs, &file, &record).unwrap();
    }

    /// The person allows the folder of `id` as the page shows it now.
    fn allow_shown(id: &str) {
        rescan();
        let place = current().unwrap().installed.iter().find(|p| p.id == id).unwrap().place.clone();
        act(PluginsAct::Allow { id: id.into(), place });
    }

    /// Takes results until the rescan's comes (a stopped plug-in's last word may come first); its outcome.
    pub(super) fn rescanned(p: &mut Plugins) -> Outcome {
        loop {
            let out = one(p);
            if out.rows_changed {
                return out;
            }
        }
    }

    fn scan_of(data: &Path, limits: Limits) -> Scan {
        let data = data.to_path_buf();
        Arc::new(move || Box::new(Installed::scan(&data, limits)) as Box<dyn Runtime>)
    }

    /// #61: a plug-in installed after the start shows in the input window's rows once the plug-ins are read again,
    /// with no restart; switched off (`disabled.txt`) and read again, its row goes; removed, it stays gone.
    #[test]
    fn a_rescan_brings_a_newly_installed_plugin_into_the_rows() {
        let data = temp_dir("rescan");
        install(&data, "first");
        let mut p = Plugins::scanned_with(scan_of(&data, Limits::default()), quiet(), loopback_system());
        assert_eq!(p.matches("echo"), []);
        install(&data, "echo");
        assert_eq!(p.matches("echo"), [], "not before the rescan");
        assert!(p.rescan());
        assert!(rescanned(&mut p).rows_changed);
        assert_eq!(p.matches("ech").len(), 1);
        let row_names = |p: &Plugins, text: &str| {
            p.lines(text, MAX_ROWS, None, &[])
                .into_iter()
                .filter_map(|l| if let SceneLine::Row { name, .. } = l { Some(name.text) } else { None })
                .collect::<Vec<_>>()
        };
        assert_eq!(row_names(&p, "echo"), ["echo 插件"], "its row in the input window");
        p.text_changed("echo");
        assert_eq!(p.selected(false), Some(0), "its exact keyword selects it");

        std::fs::write(data.join("plugins").join(DISABLED_FILE), "echo
").unwrap();
        assert!(p.rescan());
        let out = rescanned(&mut p);
        assert!(out.rows_changed && !out.closed);
        assert_eq!(row_names(&p, "echo"), Vec::<String>::new(), "switched off");
        assert_eq!(p.selected(false), None);
        assert_eq!(row_names(&p, "first"), ["first 插件"]);

        std::fs::remove_file(data.join("plugins").join(DISABLED_FILE)).unwrap();
        std::fs::remove_dir_all(data.join("plugins").join("echo")).unwrap();
        assert!(p.rescan());
        rescanned(&mut p);
        assert_eq!(row_names(&p, "echo"), Vec::<String>::new(), "removed");
        assert!(!Plugins::new(Box::new(mock::MockRuntime::new()), quiet()).rescan(), "a fixed list is not read again");
        let _ = std::fs::remove_dir_all(&data);
    }

    /// #61: a plug-in switched off or removed while its panel is open: the panel closes and the plug-in is stopped
    /// (this one spins in the host); another plug-in's open panel stays through a rescan.
    #[test]
    fn a_plugin_switched_off_while_its_panel_is_open_is_stopped() {
        let data = temp_dir("rescan-open");
        install(&data, "spin");
        install(&data, "stay");
        let mut p = Plugins::scanned_with(scan_of(&data, Limits::default()), quiet(), loopback_system());
        assert!(p.open_row(0, "stay").is_some());
        std::thread::sleep(Duration::from_millis(200));
        install(&data, "new");
        assert!(p.rescan());
        let out = rescanned(&mut p);
        assert!(out.rows_changed && !out.closed, "another plug-in's change leaves the panel");
        assert_eq!(p.open_plugin().map(|q| q.id.as_str()), Some("stay"), "the open one found again in the new list");
        p.close();
        threads_end(&p, Duration::from_secs(10));

        assert!(p.open_row(0, "spin").is_some());
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(p.alive.load(Ordering::Acquire), 1, "spinning");
        std::fs::write(data.join("plugins").join(DISABLED_FILE), "spin
").unwrap();
        assert!(p.rescan());
        let out = rescanned(&mut p);
        assert!(out.closed && out.rows_changed);
        assert!(!p.is_open());
        let took = threads_end(&p, Duration::from_secs(10));
        assert!(took < Duration::from_secs(5), "stopped at once: {took:?}");
        let _ = std::fs::remove_dir_all(&data);
    }

    // The store's steps (#60) and the input window: each step that changes the installed plug-ins tells the window,
    // which reads them again; no restart.

    /// The store's state over the data folder `data`, as its start leaves it (no network, nothing fetched).
    pub(super) fn store_over(data: &Path) {
        let live = Live {
            releases: None,
            user_agent: "FinalTools/0.0.0".into(),
            key: None,
            plugins_dir: ft_plugin_store::install::folder(data),
            record_file: data.join(record::FILE),
            record: read_record(&data.join(record::FILE)).0,
            record_known: true,
            record_unsaved: false,
            found: Vec::new(),
            disabled: Some(Vec::new()),
            index: None,
            index_failed: None,
            job: None,
            outcomes: Vec::new(),
            getting: Vec::new(),
            getters: Vec::new(),
            hwnd: 0,
            mailbox: Arc::new(Mutex::new(Vec::new())),
            worker: None,
            job_stop: Arc::new(AtomicBool::new(false)),
            cancel: Arc::new(AtomicBool::new(false)),
            wanted: Wanted::default(),
            pictures: StorePictures::default(),
            auto: auto::Unasked::default(),
            together: together::Together::default(),
            farewell: None,
            handed: handed::Handed::default(),
        };
        LIVE.with(|l| *l.borrow_mut() = Some(live));
        rescan();
    }

    /// A verified package of plug-in `id` at `version`, named `name`, whose program is at work until it is stopped.
    fn spinning_package(id: &str, version: &str, name: &str) -> Package {
        package_of(id, version, name, &silent_program())
    }

    fn package_of(id: &str, version: &str, name: &str, program: &[u8]) -> Package {
        let text = format!(r#"{{"api":2,"id":"{id}","name":"{name}","version":"{version}","author":"t","keywords":["{id}"],"entry":"p.exe"}}"#);
        let bytes = ft_plugin_store::zip::write(&[("plugin.json", text.as_bytes()), ("p.exe", program)], false);
        package::read(&bytes).unwrap()
    }

    /// How often the store told the input window on this thread.
    fn told() -> usize {
        INSTALLED_CHANGED.with(|c| c.get())
    }

    /// The window's part once the store told it (it must have, since `before`): the plug-ins read again, as the
    /// window does on `plugins_changed`; the outcome of taking the new list.
    fn window_follows(p: &mut Plugins, before: usize) -> Outcome {
        assert!(told() > before, "the store told the input window");
        assert!(p.rescan());
        rescanned(p)
    }

    /// The names on the input window's plug-in rows for `text`.
    fn row_names(p: &Plugins, text: &str) -> Vec<String> {
        p.lines(text, MAX_ROWS, None, &[]).into_iter().filter_map(|l| if let SceneLine::Row { name, .. } = l { Some(name.text) } else { None }).collect()
    }

    /// The plug-ins as the app reads them (the list of the ones switched off kept between reads).
    pub(super) fn app_scan(data: &Path) -> Scan {
        let (data, off) = (data.to_path_buf(), Arc::new(LastRead::default()));
        Arc::new(move || Box::new(Installed::scan_with(&data, Limits::default(), &off)) as Box<dyn Runtime>)
    }

    /// #60 wiring: a plug-in the store installed shows in the input window's rows, with no restart.
    #[test]
    fn a_plugin_the_store_installs_gets_its_row_without_a_restart() {
        let data = temp_dir("store-install");
        store_over(&data);
        let mut p = Plugins::scanned_with(app_scan(&data), quiet(), loopback_system());
        assert_eq!(row_names(&p, "echo"), Vec::<String>::new());
        let before = told();
        install_package(&spinning_package("echo", "0.1.0", "Echo"), "Echo");
        assert!(data.join("plugins").join("echo").join("plugin.json").exists());
        let out = window_follows(&mut p, before);
        assert!(out.rows_changed && !out.closed);
        assert_eq!(row_names(&p, "ech"), ["Echo"]);
        LIVE.with(|l| *l.borrow_mut() = None);
        let _ = std::fs::remove_dir_all(&data);
    }

    /// #60 wiring: 停用 on the 我的扩展 page takes the row away and, the plug-in's panel being open, closes it with the
    /// plug-in (spinning in the host) stopped at once; 启用 brings the row back; 移除 while its panel is open does the
    /// same as 停用, and the row stays gone.
    #[test]
    fn a_plugin_the_store_switches_off_or_removes_loses_its_row_and_its_open_panel() {
        let data = temp_dir("store-off");
        store_over(&data);
        install_package(&spinning_package("spin", "0.1.0", "Spin"), "Spin");
        let mut p = Plugins::scanned_with(app_scan(&data), quiet(), loopback_system());
        assert_eq!(row_names(&p, "spin"), ["Spin"]);

        assert!(p.open_row(0, "spin").is_some());
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(p.alive.load(Ordering::Acquire), 1, "spinning");
        let before = told();
        act(PluginsAct::Enable("spin".into(), false));
        let out = window_follows(&mut p, before);
        assert!(out.closed && out.rows_changed, "{out:?}");
        assert!(!p.is_open());
        assert!(threads_end(&p, Duration::from_secs(10)) < Duration::from_secs(5), "stopped at once");
        assert_eq!(row_names(&p, "spin"), Vec::<String>::new(), "switched off");

        let before = told();
        act(PluginsAct::Enable("spin".into(), true));
        window_follows(&mut p, before);
        assert_eq!(row_names(&p, "spin"), ["Spin"], "switched on again");

        assert!(p.open_row(0, "spin").is_some());
        std::thread::sleep(Duration::from_millis(300));
        let before = told();
        act(PluginsAct::Remove("spin".into()));
        let out = window_follows(&mut p, before);
        assert!(out.closed && out.rows_changed, "{out:?}");
        assert!(threads_end(&p, Duration::from_secs(10)) < Duration::from_secs(5), "stopped at once");
        assert_eq!(row_names(&p, "spin"), Vec::<String>::new(), "removed");
        LIVE.with(|l| *l.borrow_mut() = None);
        let _ = std::fs::remove_dir_all(&data);
    }

    /// #60 wiring: 更新 of the plug-in whose panel is open stops it and closes the panel (the old module does not run
    /// on); the row is the new version's, and the next open starts the new one.
    #[test]
    fn a_plugin_the_store_updates_stops_its_open_panel_and_its_row_is_the_new_version() {
        let data = temp_dir("store-update");
        store_over(&data);
        install_package(&spinning_package("spin", "0.1.0", "Spin 1"), "Spin 1");
        let mut p = Plugins::scanned_with(app_scan(&data), quiet(), loopback_system());
        assert!(p.open_row(0, "spin").is_some());
        std::thread::sleep(Duration::from_millis(300));
        let before = told();
        install_package(&spinning_package("spin", "0.2.0", "Spin 2"), "Spin 2");
        let out = window_follows(&mut p, before);
        assert!(out.closed && out.rows_changed, "{out:?}");
        assert!(threads_end(&p, Duration::from_secs(10)) < Duration::from_secs(5), "the old one stopped at once");
        assert_eq!(row_names(&p, "spin"), ["Spin 2"]);
        assert_eq!(p.runtime.plugins().iter().find(|q| q.id == "spin").map(|q| q.version.to_string()), Some("0.2.0".to_string()));
        assert!(p.open_row(0, "spin").is_some(), "the new version opens");
        assert_eq!(p.open_plugin().map(|q| q.name.clone()), Some("Spin 2".to_string()));
        p.close();
        threads_end(&p, Duration::from_secs(10));
        LIVE.with(|l| *l.borrow_mut() = None);
        let _ = std::fs::remove_dir_all(&data);
    }

    /// #60 wiring: a folder the 我的扩展 page shows as one that does not load (`BrokenNow`: here its program is missing)
    /// has no row; the others do.
    #[test]
    fn a_folder_the_store_shows_as_broken_has_no_row() {
        let data = temp_dir("store-broken");
        store_over(&data);
        install_package(&spinning_package("fine", "0.1.0", "Fine"), "Fine");
        let broken = data.join("plugins").join("broken");
        std::fs::create_dir_all(&broken).unwrap();
        std::fs::write(broken.join("plugin.json"), r#"{"api":2,"id":"broken","name":"Broken","version":"0.1.0","author":"t","keywords":["broken"],"entry":"gone.exe"}"#).unwrap();
        rescan();
        let shown_broken: Vec<String> = with_live(|l| installed_now(l).1.into_iter().map(|b| b.id).collect()).unwrap();
        assert_eq!(shown_broken, ["broken"], "the page shows it as one that does not load");
        let p = Plugins::scanned_with(app_scan(&data), quiet(), loopback_system());
        assert_eq!(row_names(&p, "broken"), Vec::<String>::new());
        assert_eq!(row_names(&p, "fine"), ["Fine"]);
        LIVE.with(|l| *l.borrow_mut() = None);
        let _ = std::fs::remove_dir_all(&data);
    }

    /// #60 wiring: keywords saved on the 我的扩展 page are the row's keywords; the plug-in's open panel stays through
    /// the change (it is the same plug-in); 恢复默认关键字 brings the manifest's back.
    #[test]
    fn keywords_saved_on_the_installed_page_are_the_rows_keywords() {
        let data = temp_dir("store-keywords");
        store_over(&data);
        install_package(&spinning_package("kw", "0.1.0", "Kw"), "Kw");
        let mut p = Plugins::scanned_with(app_scan(&data), quiet(), loopback_system());
        assert!(p.open_row(0, "kw").is_some());
        let before = told();
        act(PluginsAct::Keywords("kw".into(), Some(vec!["zz".into(), "图".into()])));
        let out = window_follows(&mut p, before);
        assert!(out.rows_changed && !out.closed, "the same plug-in: its panel stays");
        assert_eq!(p.open_plugin().map(|q| q.id.as_str()), Some("kw"));
        p.close();
        threads_end(&p, Duration::from_secs(10));
        assert_eq!(row_names(&p, "zz"), ["Kw"]);
        assert_eq!(row_names(&p, "图"), ["Kw"]);
        assert_eq!(p.matches("kw")[0].on, MatchOn::Name, "still searchable by name after replacing the keyword");

        let before = told();
        act(PluginsAct::Keywords("kw".into(), None));
        window_follows(&mut p, before);
        assert_eq!(row_names(&p, "kw"), ["Kw"]);
        assert_eq!(row_names(&p, "zz"), Vec::<String>::new());
        LIVE.with(|l| *l.borrow_mut() = None);
        let _ = std::fs::remove_dir_all(&data);
    }

    // #61 review on #60: the store withdraws a plug-in from the input window before it changes the plug-in's files,
    // on the window's thread; the rows come back only with a list read after the change.

    /// Each withdraw the window was told of: the id, its outcome, how long the plug-in's threads took to end, and what
    /// was on disk then.
    type Withdrawals = Rc<RefCell<Vec<(String, Outcome, Duration, String)>>>;

    /// The input window's part in the store's steps, as the window does it: `withdraw` on `p`, the plug-in's threads
    /// waited for when they run on threads (they end at once, or the test fails), and what was on disk at that
    /// moment, by `on_disk`.
    fn window_withdraws(p: &Rc<RefCell<Plugins>>, on_disk: impl Fn() -> String + 'static) -> Withdrawals {
        let seen: Withdrawals = Rc::default();
        let (p, into) = (p.clone(), seen.clone());
        WITHDRAW.with(|w| {
            *w.borrow_mut() = Some(Box::new(move |id: &str| {
                let (out, gone) = p.borrow_mut().withdraw(id);
                let threads = matches!(p.borrow().runner, Runner::Threads);
                let ended = if threads { threads_end(&p.borrow(), Duration::from_secs(10)) } else { Duration::ZERO };
                into.borrow_mut().push((id.to_string(), out, ended, on_disk()));
                gone
            }))
        });
        seen
    }

    fn no_withdraw() {
        WITHDRAW.with(|w| *w.borrow_mut() = None);
    }

    /// #61 review, item 1: 更新 of the plug-in whose panel is open stops it before the files are replaced: when the
    /// window is told, the panel closes, the plug-in (spinning in the host) has stopped, and the files on disk are
    /// still the old version's.
    #[test]
    fn the_store_stops_an_open_panel_before_it_replaces_the_files() {
        let data = temp_dir("store-before");
        store_over(&data);
        install_package(&spinning_package("spin", "0.1.0", "Spin 1"), "Spin 1");
        let p = Rc::new(RefCell::new(Plugins::scanned_with(app_scan(&data), quiet(), loopback_system())));
        assert!(p.borrow_mut().open_row(0, "spin").is_some());
        let began = Instant::now();
        while p.borrow().alive.load(Ordering::Acquire) == 0 && began.elapsed() < Duration::from_secs(20) {
            std::thread::sleep(Duration::from_millis(5));
        }
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(p.borrow().alive.load(Ordering::Acquire), 1, "spinning");
        let manifest = data.join("plugins").join("spin").join("plugin.json");
        let seen = window_withdraws(&p, move || std::fs::read_to_string(&manifest).unwrap_or_default());
        install_package(&spinning_package("spin", "0.2.0", "Spin 2"), "Spin 2");
        no_withdraw();
        let seen = seen.borrow();
        assert_eq!(seen.len(), 1, "told once");
        let (id, out, ended, on_disk) = &seen[0];
        assert_eq!(id, "spin");
        assert!(out.closed && out.rows_changed, "{out:?}");
        assert!(*ended < Duration::from_secs(5), "stopped at once");
        assert!(on_disk.contains("\"0.1.0\"") && !on_disk.contains("\"0.2.0\""), "the files were still the old version's: {on_disk}");
        assert!(!p.borrow().is_open());
        assert!(std::fs::read_to_string(data.join("plugins").join("spin").join("plugin.json")).unwrap().contains("\"0.2.0\""), "then replaced");
        LIVE.with(|l| *l.borrow_mut() = None);
        let _ = std::fs::remove_dir_all(&data);
    }

    /// #61 review, item 1: between the store's change and the list read after it, the plug-in's row is not shown and
    /// does not open, neither from the typed text (Enter) nor by its place in the list as it was read; a list read by
    /// a rescan started before the change does not bring it back; the list read after it does, and opens the new
    /// version with its own manifest.
    #[test]
    fn between_the_change_and_the_new_list_the_old_row_does_not_open() {
        let data = temp_dir("store-between");
        store_over(&data);
        install_package(&spinning_package("spin", "0.1.0", "Spin 1"), "Spin 1");
        let p = Rc::new(RefCell::new(Plugins::scanned_with(app_scan(&data), quiet(), loopback_system())));
        assert_eq!(row_names(&p.borrow(), "spin"), ["Spin 1"]);
        // A rescan already on its way when the store starts.
        assert!(p.borrow_mut().rescan());
        let _seen = window_withdraws(&p, String::new);
        let before = told();
        install_package(&spinning_package("spin", "0.2.0", "Spin 2"), "Spin 2");
        no_withdraw();
        assert_eq!(row_names(&p.borrow(), "spin"), Vec::<String>::new(), "withheld");
        assert!(p.borrow_mut().open_row(0, "spin").is_none(), "Enter opens nothing");
        assert!(!p.borrow_mut().open_index(0, ""), "nor does its place in the list as it was read");
        assert!(!p.borrow().is_open());
        // The rescan started before the change: its list does not end the withholding.
        rescanned(&mut p.borrow_mut());
        assert_eq!(row_names(&p.borrow(), "spin"), Vec::<String>::new(), "a list read before the change");
        // The window follows the store: the list read after the change.
        window_follows(&mut p.borrow_mut(), before);
        assert_eq!(row_names(&p.borrow(), "spin"), ["Spin 2"]);
        assert!(p.borrow_mut().open_row(0, "spin").is_some());
        assert_eq!(p.borrow().open_plugin().map(|q| q.version.to_string()), Some("0.2.0".to_string()));
        p.borrow_mut().close();
        threads_end(&p.borrow(), Duration::from_secs(10));
        LIVE.with(|l| *l.borrow_mut() = None);
        let _ = std::fs::remove_dir_all(&data);
    }

    /// A runtime that tells how each opener it gave out ended.
    struct Watched(Box<dyn Runtime>, Arc<Mutex<Vec<&'static str>>>);

    impl Runtime for Watched {
        fn plugins(&self) -> &[Plugin] {
            self.0.plugins()
        }
        fn icon(&self, id: &str) -> Option<Vec<u8>> {
            self.0.icon(id)
        }
        fn opener(&self, id: &str) -> Option<Opener> {
            let inner = self.0.opener(id)?;
            let seen = self.1.clone();
            Some(Box::new(move |start: Start| {
                let r = inner(start);
                seen.lock().unwrap().push(match &r {
                    Ok(_) => "opened",
                    Err(Fault::Cancelled) => "cancelled",
                    Err(_) => "failed",
                });
                r
            }))
        }
    }

    /// #61 review, item 1: an opener on its way (the plug-in's loop not yet run) when the store changes the files
    /// opens nothing afterwards: the withdraw ended its generation before the change, so the loop does not run it at
    /// all and ends, and the old manifest never meets the new module.
    #[test]
    fn an_opener_on_its_way_when_the_store_changes_the_files_opens_nothing() {
        let data = temp_dir("store-opener");
        store_over(&data);
        install_package(&spinning_package("spin", "0.1.0", "Spin 1"), "Spin 1");
        let seen: Arc<Mutex<Vec<&'static str>>> = Arc::default();
        let installed = Installed::scan_with(&data, Limits::default(), &LastRead::default());
        let (p, tasks) = Plugins::stepped(Box::new(Watched(Box::new(installed), seen.clone())), System::real(), None);
        let p = Rc::new(RefCell::new(p));
        assert!(p.borrow_mut().open_row(0, "spin").is_some());
        assert!(seen.lock().unwrap().is_empty(), "the opener has not run");
        let told_window = window_withdraws(&p, String::new);
        install_package(&spinning_package("spin", "0.2.0", "Spin 2"), "Spin 2");
        no_withdraw();
        assert!(told_window.borrow()[0].1.closed);
        assert!(!p.borrow().is_open());
        run_dry(&mut p.borrow_mut(), &tasks, &mut |_, _| {});
        assert_eq!(*seen.lock().unwrap(), Vec::<&str>::new(), "the opener was not run after the change");
        assert!(tasks.borrow().is_empty(), "the plug-in's loop ended");
        assert!(!p.borrow().is_open());
        LIVE.with(|l| *l.borrow_mut() = None);
        let _ = std::fs::remove_dir_all(&data);
    }

    /// #61 review, item 1: 停用 and 移除 withdraw the plug-in before they change anything on disk (停用 with its
    /// panel open: stopped at once, while `disabled.txt` does not list it yet; 移除: while its folder is still
    /// there); 启用 changes nothing that runs, and withdraws nothing.
    #[test]
    fn switching_off_and_removing_withdraw_before_they_change_the_disk() {
        let data = temp_dir("store-off-first");
        store_over(&data);
        install_package(&spinning_package("spin", "0.1.0", "Spin"), "Spin");
        let p = Rc::new(RefCell::new(Plugins::scanned_with(app_scan(&data), quiet(), loopback_system())));
        assert!(p.borrow_mut().open_row(0, "spin").is_some());
        std::thread::sleep(Duration::from_millis(300));
        let (list, folder) = (data.join("plugins").join(install::DISABLED), data.join("plugins").join("spin"));
        let seen = window_withdraws(&p, move || format!("listed:{} folder:{}", std::fs::read_to_string(&list).unwrap_or_default().lines().any(|l| l == "spin"), folder.is_dir()));
        act(PluginsAct::Enable("spin".into(), false));
        act(PluginsAct::Enable("spin".into(), true));
        act(PluginsAct::Remove("spin".into()));
        no_withdraw();
        let seen = seen.borrow();
        let said: Vec<(&str, bool, &str)> = seen.iter().map(|(id, out, _, disk)| (id.as_str(), out.closed, disk.as_str())).collect();
        assert_eq!(said, [("spin", true, "listed:false folder:true"), ("spin", false, "listed:false folder:true")]);
        assert!(seen[0].2 < Duration::from_secs(5), "stopped at once");
        assert!(!data.join("plugins").join("spin").exists(), "then removed");
        LIVE.with(|l| *l.borrow_mut() = None);
        let _ = std::fs::remove_dir_all(&data);
    }

    /// #61 review, round 2: a plug-in whose panel was just closed, still in its `Close`'s grace (it spins there), is
    /// stopped at once when the store updates it, removes it or switches it off: when the window is told, before the
    /// change, its thread has ended (well within the grace) and the disk is still as it was.
    #[test]
    fn a_plugin_in_its_close_grace_is_stopped_before_the_store_changes_its_files() {
        for step in ["update", "remove", "off"] {
            let data = temp_dir(&format!("store-grace-{step}"));
            store_over(&data);
            install_package(&spinning_package("p", "0.1.0", "P"), "P");
            let mut h = scripted(Box::new(|m, ctx| match m {
                Got::Close => loop {
                    if ctx.stop.is_stopped() {
                        return Err(Fault::Cancelled);
                    }
                    std::thread::sleep(Duration::from_millis(5));
                },
                _ => Ok(vec![ui(node("r", Kind::Divider))]),
            }));
            assert!(h.p.open_row(0, "p").is_some());
            h.p.settle();
            h.p.close();
            let t = Instant::now();
            while h.seen.lock().unwrap().last() != Some(&Got::Close) {
                assert!(t.elapsed() < Duration::from_secs(5), "{step}: its close began");
                std::thread::sleep(Duration::from_millis(5));
            }
            let p = Rc::new(RefCell::new(h.p));
            let (manifest, list) = (data.join("plugins").join("p").join("plugin.json"), data.join("plugins").join(install::DISABLED));
            let seen = window_withdraws(&p, move || {
                let version = if std::fs::read_to_string(&manifest).unwrap_or_default().contains("\"0.1.0\"") { "0.1.0" } else { "other" };
                let listed = std::fs::read_to_string(&list).unwrap_or_default().lines().any(|l| l == "p");
                format!("version:{version} listed:{listed}")
            });
            match step {
                "update" => install_package(&spinning_package("p", "0.2.0", "P"), "P"),
                "remove" => {
                    act(PluginsAct::Remove("p".into()));
                }
                _ => {
                    act(PluginsAct::Enable("p".into(), false));
                }
            }
            no_withdraw();
            let seen = seen.borrow();
            assert_eq!(seen.len(), 1, "{step}: told once");
            let (id, out, ended, disk) = &seen[0];
            assert_eq!(id, "p");
            assert!(!out.closed, "{step}: no panel was open");
            assert!(*ended < Duration::from_secs(1), "{step}: stopped at once, not after the grace: {ended:?}");
            assert_eq!(disk, "version:0.1.0 listed:false", "{step}: before the change");
            LIVE.with(|l| *l.borrow_mut() = None);
            let _ = std::fs::remove_dir_all(&data);
        }
    }

    /// #61 review, round 2: a `Close` sent and not yet begun (the plug-in's loop not yet run) when the store withdraws
    /// the plug-in is not begun: the plug-in is never told `Close`, and its loop ends.
    #[test]
    fn a_close_not_yet_begun_when_the_store_withdraws_the_plugin_is_not_begun() {
        let (seen, files, pictures): (Seen, FileMap, Pictures) = Default::default();
        let script: Script = Box::new(|_, _| Ok(vec![ui(node("r", Kind::Divider))]));
        let runtime = Box::new(Once(vec![plugin("p", &["p"])], RefCell::new(Some(script)), seen.clone(), files, pictures));
        let (mut p, tasks) = Plugins::stepped(runtime, System::real(), None);
        assert!(p.open_row(0, "p").is_some());
        run_dry(&mut p, &tasks, &mut |_, _| {});
        p.close();
        assert_eq!(*seen.lock().unwrap(), [Got::Open], "the close waits for the plug-in's loop");
        p.withdraw("p");
        run_dry(&mut p, &tasks, &mut |_, _| {});
        assert_eq!(*seen.lock().unwrap(), [Got::Open], "never told Close");
        assert!(tasks.borrow().is_empty(), "the loop ended");
    }

    /// #61 review, round 2: a write the store refuses because it could not be read back says so on the page: 停用
    /// that would make `disabled.txt` longer than its limit shows 设置未保存。 and leaves the list and the plug-in as
    /// they were; settings that would make `plugins.json` longer than its limit show 扩展设置未能写入文件。 and leave
    /// the file as it was.
    #[test]
    fn a_write_past_its_limit_is_refused_and_the_page_says_so() {
        let data = temp_dir("store-write-limit");
        store_over(&data);
        install_package(&spinning_package("p", "0.1.0", "P"), "P");
        let list = data.join("plugins").join(install::DISABLED);
        let full: String = (0..install::MAX_DISABLED / 64).map(|i| format!("x{i:062}\n")).collect();
        assert_eq!(full.len(), install::MAX_DISABLED);
        std::fs::write(&list, &full).unwrap();
        rescan();
        assert_eq!(act(PluginsAct::Enable("p".into(), false)).line(), text::NOT_SAVED);
        assert_eq!(std::fs::read_to_string(&list).unwrap(), full, "the list as it was");
        assert_eq!(current().unwrap().installed.iter().find(|q| q.id == "p").and_then(|q| q.enabled), Some(true), "still on");

        let file = data.join(record::FILE);
        let kept = std::fs::read(&file).unwrap();
        let words: Vec<String> = (0..8).map(|k| format!("{k}{}", "w".repeat(30))).collect();
        with_live(|l| {
            for i in 0..5000 {
                l.record.plugins.insert(format!("q{i:060}"), record::Settings { keywords: Some(words.clone()), install: None, ..Default::default() });
            }
        });
        assert!(record::encode(&with_live(|l| l.record.clone()).unwrap()).len() > record::MAX_FILE);
        assert!(!save_record());
        assert!(current().unwrap().line().contains(text::RECORD_NOT_SAVED.s()));
        assert_eq!(std::fs::read(&file).unwrap(), kept, "plugins.json as it was");
        LIVE.with(|l| *l.borrow_mut() = None);
        let _ = std::fs::remove_dir_all(&data);
    }

    /// #61 review (suggestion): keywords in `plugins.json` bound to the installation that do not pass the store's
    /// check (written by hand, or by another build) are not the row's keywords; the manifest's are.
    #[test]
    fn saved_keywords_that_do_not_pass_the_check_give_the_manifests() {
        let data = temp_dir("store-bad-keywords");
        store_over(&data);
        install_package(&spinning_package("kw", "0.1.0", "Kw"), "Kw");
        let mark = std::fs::read_to_string(data.join("plugins").join("kw").join(ft_plugin_store::install::MARK)).unwrap();
        for bad in [vec!["has space".to_string()], vec!["a".to_string(), "a".to_string()], Vec::new()] {
            let mut r = Record::default();
            let placed = with_live(|l| l.record.settings("kw").placed).unwrap();
            r.plugins.insert("kw".into(), record::Settings { keywords: Some(bad.clone()), install: Some(mark.clone()), placed, ..Default::default() });
            std::fs::write(data.join(record::FILE), record::encode(&r)).unwrap();
            let p = Plugins::scanned_with(app_scan(&data), quiet(), loopback_system());
            assert_eq!(row_names(&p, "kw"), ["Kw"], "{bad:?}: the manifest's keyword");
        }
        LIVE.with(|l| *l.borrow_mut() = None);
        let _ = std::fs::remove_dir_all(&data);
    }

    // Round 2: the session's generation, and the property test of the interleavings.

    /// Gives one turn to the stepped loop at `i`; an ended loop is taken off the list.
    pub(super) fn turn_at(tasks: &Rc<RefCell<Vec<Task>>>, i: usize) -> Turn {
        let mut task = tasks.borrow_mut().remove(i);
        let t = task();
        if t != Turn::Ended {
            let mut list = tasks.borrow_mut();
            let at = i.min(list.len());
            list.insert(at, task);
        }
        t
    }

    /// Turns every stepped loop and takes every result until nothing has anything left to do; `after` sees each
    /// result's outcome.
    pub(super) fn run_dry(p: &mut Plugins, tasks: &Rc<RefCell<Vec<Task>>>, after: &mut dyn FnMut(&mut Plugins, Outcome)) {
        loop {
            let mut did = false;
            let mut i = 0;
            while i < tasks.borrow().len() {
                match turn_at(tasks, i) {
                    Turn::Did => {
                        did = true;
                        i += 1;
                    }
                    // Taken off the list: the next one is at the same place.
                    Turn::Ended => did = true,
                    Turn::Idle => i += 1,
                }
            }
            while let Ok(back) = p.results.try_recv() {
                did = true;
                let o = p.take(back);
                after(p, o);
            }
            if !did {
                return;
            }
        }
    }

    /// Round 2, item 7: a plug-in out of time (or stopped) ends its generation with it: the write, the 打开所在文件夹
    /// and the HTTP request its session asked for just before are not carried out, though the window had handed
    /// them to the I/O and HTTP threads before the plug-in stopped, and what they held is let go.
    #[test]
    fn nothing_queued_is_carried_out_after_the_plugin_stops() {
        for timed in [true, false] {
            let ran: Arc<Mutex<Vec<&'static str>>> = Arc::default();
            let (r1, r2, r3) = (ran.clone(), ran.clone(), ran.clone());
            let dir = temp_dir("gen-stop");
            let into = dir.clone();
            let system = System {
                downloads: Arc::new(move || {
                    r1.lock().unwrap().push("write");
                    Some(into.clone())
                }),
                reveal: Arc::new(move |_: &Path| r2.lock().unwrap().push("reveal")),
                http: Arc::new(move |_: &HttpJob, _: &dyn Fn() -> bool| {
                    r3.lock().unwrap().push("http");
                    Some((HttpOutcome::Unreachable, Vec::new()))
                }),
                services: None,
            };
            let shown = dir.join("a.txt");
            let script: Script = Box::new(move |got, _| match got {
                Got::Open => Ok(vec![ui(node(
                    "root",
                    Kind::Column { children: vec![node("go", Kind::Button { label: "go".into(), enabled: true, strong: false }), node("spin", Kind::Button { label: "s".into(), enabled: true, strong: false })] },
                ))]),
                Got::Event(pui::Event::Clicked { id }) if id == "go" => Ok(vec![
                    Action::Write { request: RequestId(1), name: "a.txt".into(), bytes: b"a".to_vec(), beside: None },
                    Action::Reveal { path: shown.clone() },
                    http_action(2, Method::Post, 9, "/", b"body"),
                ]),
                Got::Event(pui::Event::Clicked { id }) if id == "spin" => Err(if timed { Fault::Time } else { Fault::Cancelled }),
                _ => Ok(vec![]),
            });
            let (seen, files, pictures): (Seen, FileMap, Pictures) = Default::default();
            let runtime = Box::new(Once(vec![plugin("p", &["p"])], RefCell::new(Some(script)), seen, files, pictures));
            let (mut p, tasks) = Plugins::stepped(runtime, system, None);
            assert!(p.open_row(0, "p").is_some());
            run_dry(&mut p, &tasks, &mut |_, _| {});
            assert!(p.open.as_ref().unwrap().tree.is_some());
            p.panel_event(PanelEvent::Component(pui::Event::Clicked { id: "go".into() }));
            p.panel_event(PanelEvent::Component(pui::Event::Clicked { id: "spin".into() }));
            assert_eq!(tasks.borrow().len(), 1, "only the plug-in's loop so far");
            assert_eq!(turn_at(&tasks, 0), Turn::Did, "go");
            assert_eq!(turn_at(&tasks, 0), Turn::Idle, "spin waits until the window took what go asked for");
            // The window hands the write, the folder and the request on before the plug-in stops.
            p.poll();
            assert_eq!(p.pending, 3);
            assert_eq!(turn_at(&tasks, 0), Turn::Ended, "spin: the plug-in stops");
            assert_eq!(p.live.load(Ordering::Acquire), 0, "its generation ended with it, before the window heard");
            run_dry(&mut p, &tasks, &mut |_, _| {});
            assert_eq!(*ran.lock().unwrap(), Vec::<&str>::new(), "timed {timed}");
            let o = p.open.as_ref().unwrap();
            assert_eq!(o.notice.as_ref().unwrap().text, if timed { TIMED_OUT } else { CANCELLED });
            o.settled().unwrap();
            assert_eq!(p.pending, 0);
            assert!(!dir.join("a.txt").exists());
            p.close();
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    /// #61 review P1: a plug-in that asks for 16 more reads for each answer while it takes its time cannot pile the
    /// answers up in the host: a read counts from when it is asked for until the session took its answer, so the
    /// reads on their way and the answers waiting for the session together stay within the limits, and one past
    /// them is answered `failed` (no bytes) at once.
    #[test]
    fn answers_waiting_for_the_plugin_count_until_it_takes_them() {
        let dir = temp_dir("pile");
        let file = dir.join("f.bin");
        std::fs::write(&file, vec![7u8; 4096]).unwrap();
        let mut next = 100u32;
        let mut h = scripted(Box::new(move |m, ctx| {
            let path = ctx.files[&FileId(1)].path.clone();
            let mut reads = |n: u32| {
                (0..n)
                    .map(|_| {
                        next += 1;
                        Action::Read { request: RequestId(next), file: FileId(1), path: path.clone() }
                    })
                    .collect::<Vec<_>>()
            };
            Ok(match m {
                Got::Open => vec![ui(node("r", Kind::Divider))],
                Got::Input(t) if t == "go" => reads(16),
                Got::File { .. } => {
                    std::thread::sleep(Duration::from_millis(5));
                    reads(16)
                }
                _ => vec![],
            })
        }));
        h.files.lock().unwrap().insert(FileId(1), Dropped { path: file.clone(), name: "f.bin".into(), size: 4096 });
        assert!(h.p.open_row(0, "p").is_some());
        h.p.settle();
        h.p.input("go");
        let t = Instant::now();
        let mut most = 0;
        while t.elapsed() < Duration::from_millis(600) {
            if let Ok(back) = h.p.results.recv_timeout(Duration::from_millis(20)) {
                h.p.take(back);
            }
            let o = h.p.open.as_ref().unwrap();
            o.books().unwrap();
            assert!(o.pieces(Hold::Read) <= MAX_READS && o.count(Hold::Read) <= MAX_READING && o.held() <= MAX_HELD);
            most = most.max(o.pieces(Hold::Read));
        }
        assert_eq!(most, MAX_READS, "the plug-in did reach the limit");
        let with_data = h.seen.lock().unwrap().iter().filter(|g| matches!(g, Got::File { len, .. } if *len > 0)).count();
        let refused = h.seen.lock().unwrap().iter().filter(|g| matches!(g, Got::File { outcome: FileOutcome::Failed, .. })).count();
        assert!(with_data > 0 && refused > 0, "answered with data {with_data}, refused {refused}");
        h.p.close();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A plug-in that asks for `requests` requests on "go", each answered with `body` bytes by the system; on the
    /// stepped runner.
    fn asking(requests: u32, body: usize) -> (Plugins, Rc<RefCell<Vec<Task>>>, Seen) {
        let (seen, files, pictures): (Seen, FileMap, Pictures) = Default::default();
        let script: Script = Box::new(move |got, _| {
            Ok(match got {
                Got::Open => vec![ui(node("t", Kind::Divider))],
                Got::Input(t) if t == "go" => (1..=requests).map(|r| http_action(r, Method::Get, 9, "/", &[])).collect(),
                _ => vec![],
            })
        });
        let system = System {
            downloads: Arc::new(|| None),
            reveal: Arc::new(|_: &Path| {}),
            http: Arc::new(move |_: &HttpJob, _: &dyn Fn() -> bool| Some((HttpOutcome::Response { status: 200, headers: vec![] }, vec![0; body]))),
            services: None,
        };
        let runtime = Box::new(Once(vec![plugin("p", &["p"])], RefCell::new(Some(script)), seen.clone(), files, pictures));
        let (mut p, tasks) = Plugins::stepped(runtime, system, None);
        assert!(p.open_row(0, "p").is_some());
        run_dry(&mut p, &tasks, &mut |_, _| {});
        (p, tasks, seen)
    }

    /// The HTTP answers the plug-in was handed: request, outcome, body length.
    fn http_answers(seen: &Seen) -> Vec<(u32, HttpOutcome, usize)> {
        seen.lock().unwrap().iter().filter_map(|g| if let Got::Http { request, outcome, len } = g { Some((request.0, outcome.clone(), *len)) } else { None }).collect()
    }

    /// #61 review P1, round 3 (Astra): an HTTP answer is counted from the moment the HTTP thread has it, before the
    /// window takes it: three answers of 10 bytes waiting in the channel to the window, not yet polled, are 30 bytes
    /// counted, each holding its request's place, until the session took them.
    #[test]
    fn http_answers_waiting_for_the_plugin_are_bounded() {
        let (mut p, tasks, seen) = asking(3, 10);
        p.input("go");
        assert_eq!(turn_at(&tasks, 0), Turn::Did);
        let o = p.open.as_ref().unwrap();
        assert_eq!(o.pieces(Hold::Send), 3, "counted on the plug-in's thread, before the window took the requests");
        p.poll();
        let http = tasks.borrow().len() - 1;
        for i in 1..=3 {
            assert_eq!(turn_at(&tasks, http), Turn::Did);
            let o = p.open.as_ref().unwrap();
            assert_eq!((o.pieces(Hold::Send), o.pieces(Hold::Receive), o.count(Hold::Receive)), (3 - i, i, 10 * i as u64), "the body's count became the answer's, nothing polled");
        }
        p.poll();
        let o = p.open.as_ref().unwrap();
        assert_eq!((o.pieces(Hold::Receive), o.count(Hold::Receive)), (3, 30), "handed to the plug-in's thread, not yet taken");
        o.books().unwrap();
        run_dry(&mut p, &tasks, &mut |p, _| p.open.as_ref().unwrap().books().unwrap());
        assert_eq!(http_answers(&seen), (1..=3).map(|r| (r, HttpOutcome::Response { status: 200, headers: vec![] }, 10)).collect::<Vec<_>>());
        p.open.as_ref().unwrap().settled().unwrap();
    }

    /// Round 3 (Astra): the peak before the window polls. With most of what may wait already waiting, the HTTP thread
    /// finishes request after request while the window takes nothing: the answers waiting never pass
    /// [`MAX_RECEIVING`] (nor the host [`MAX_HELD`]), each request keeps its place from body to answer, and the
    /// answers past it are told `too_large` on the HTTP thread, without their bodies.
    #[test]
    fn the_answers_waiting_before_the_window_polls_stay_within_the_limit() {
        let (mut p, tasks, seen) = asking(MAX_REQUESTS as u32, 10);
        let books = p.open.as_ref().unwrap().books.clone();
        // As if most of what may wait were already waiting (it holds a request's place too).
        let waiting = books.take(Hold::Receive, MAX_RECEIVING - 25).unwrap();
        p.input("go");
        assert_eq!(turn_at(&tasks, 0), Turn::Did);
        let c = books.counts();
        assert_eq!((c.n(Hold::Send), c.n(Hold::Receive)), (MAX_REQUESTS - 1, 1), "the last request past the requests' limit holds nothing");
        p.poll();
        let http = tasks.borrow().len() - 1;
        let mut peak = 0;
        for i in 1..MAX_REQUESTS {
            assert_eq!(turn_at(&tasks, http), Turn::Did);
            let c = books.counts();
            assert!(c.bytes(Hold::Receive) <= MAX_RECEIVING && c.total() <= MAX_HELD, "{c:?}");
            assert_eq!(c.n(Hold::Send) + c.n(Hold::Receive), MAX_REQUESTS, "each keeps its place: {c:?}");
            assert_eq!(c.bytes(Hold::Receive), MAX_RECEIVING - 25 + 10 * i.min(2) as u64, "two fit; the others are kept without their bodies");
            peak = peak.max(c.bytes(Hold::Receive));
        }
        assert_eq!(peak, MAX_RECEIVING - 5);
        assert_eq!(p.pending, MAX_REQUESTS - 1, "the window has taken none of them");
        drop(waiting);
        run_dry(&mut p, &tasks, &mut |p, _| p.open.as_ref().unwrap().books().unwrap());
        let got = http_answers(&seen);
        assert_eq!(got[0], (MAX_REQUESTS as u32, HttpOutcome::Unreachable, 0), "past the requests' limit, answered at once");
        assert_eq!(got[1..3], [(1, HttpOutcome::Response { status: 200, headers: vec![] }, 10), (2, HttpOutcome::Response { status: 200, headers: vec![] }, 10)]);
        assert!(got[3..].iter().all(|(_, o, len)| *o == HttpOutcome::TooLarge && *len == 0), "{got:?}");
        assert_eq!(got.len(), MAX_REQUESTS);
        p.open.as_ref().unwrap().settled().unwrap();
    }

    /// Round 4 (Astra): the host holds at most [`MAX_HELD`] for a plug-in across the kinds: exactly that much, of
    /// three kinds together, is held; one byte more, of any kind, is refused, and an answer one byte past it is told
    /// `too_large`; what is let go can be held again.
    #[test]
    fn the_host_holds_at_most_max_held_across_the_kinds() {
        let books = Arc::new(Books::default());
        let read = books.take(Hold::Read, MAX_READING).unwrap();
        let picture = books.take(Hold::Picture, MAX_PICTURE_BYTES).unwrap();
        let rest = MAX_HELD - MAX_READING - MAX_PICTURE_BYTES;
        assert!(rest < MAX_RECEIVING, "the whole binds before the answers' own limit");
        let (answer, fits) = books.take(Hold::Send, 0).unwrap().into_answer(rest);
        assert!(fits, "an answer that fills the whole exactly");
        assert_eq!(books.counts().total(), MAX_HELD);
        for kind in [Hold::Read, Hold::Send, Hold::Receive, Hold::Write, Hold::Picture] {
            assert!(books.take(kind, 1).is_none(), "one byte more of {kind:?}");
        }
        let (past, fits) = books.take(Hold::Send, 0).unwrap().into_answer(1);
        assert!(!fits && past.bytes == 0, "an answer one byte past the whole is told too_large, without its body");
        drop(past);
        assert_eq!(books.counts().total(), MAX_HELD);
        drop(picture);
        let write = books.take(Hold::Write, MAX_PICTURE_BYTES).expect("what was let go is held again");
        assert_eq!(books.counts().total(), MAX_HELD);
        assert!(books.take(Hold::Write, 1).is_none());
        drop((read, answer, write));
        assert_eq!(books.counts(), Counts::default());
    }

    /// Round 4 (Astra): an answer's count goes as soon as the session took it, before what it asks for in return is
    /// counted: a plug-in that reads one file after another, each asked for in answer to the last and each counted as
    /// most of the reads' limit, gets them all, with nothing else on its way.
    #[test]
    fn one_read_after_another_each_near_the_limit_is_answered() {
        let dir = temp_dir("one-after-another");
        let file = dir.join("f.bin");
        std::fs::write(&file, b"12345").unwrap();
        let (seen, files, pictures): (Seen, FileMap, Pictures) = Default::default();
        let near = MAX_READING / 2 + 1;
        for f in 1..=3 {
            files.lock().unwrap().insert(FileId(f), Dropped { path: file.clone(), name: "f.bin".into(), size: near });
        }
        let script: Script = Box::new(|got, ctx| {
            let read = |r: u32| Action::Read { request: RequestId(r), file: FileId(r), path: ctx.files[&FileId(r)].path.clone() };
            Ok(match got {
                Got::Open => vec![ui(node("t", Kind::Divider))],
                Got::Input(t) if t == "go" => vec![read(1)],
                Got::File { request, .. } if request.0 < 3 => vec![read(request.0 + 1)],
                _ => vec![],
            })
        });
        let runtime = Box::new(Once(vec![plugin("p", &["p"])], RefCell::new(Some(script)), seen.clone(), files, pictures));
        let (mut p, tasks) = Plugins::stepped(runtime, System::real(), None);
        assert!(p.open_row(0, "p").is_some());
        run_dry(&mut p, &tasks, &mut |_, _| {});
        p.input("go");
        run_dry(&mut p, &tasks, &mut |p, _| p.open.as_ref().unwrap().books().unwrap());
        let got: Vec<(u32, FileOutcome)> = seen.lock().unwrap().iter().filter_map(|g| if let Got::File { request, outcome, .. } = g { Some((request.0, outcome.clone())) } else { None }).collect();
        assert_eq!(got, (1..=3).map(|r| (r, FileOutcome::Data { size: 5 })).collect::<Vec<_>>());
        p.open.as_ref().unwrap().settled().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Round 4 (Astra): with every request's place taken, a plug-in that asks for one more as each answer comes has it
    /// sent: the answer it took gave its place back first.
    #[test]
    fn a_request_asked_for_in_answer_to_one_takes_its_place() {
        let (seen, files, pictures): (Seen, FileMap, Pictures) = Default::default();
        let more = MAX_REQUESTS as u32 + 3;
        let script: Script = Box::new(move |got, _| {
            Ok(match got {
                Got::Open => vec![ui(node("t", Kind::Divider))],
                Got::Input(t) if t == "go" => (1..=MAX_REQUESTS as u32).map(|r| http_action(r, Method::Get, 9, "/", &[])).collect(),
                // One more in answer to each of the first answers.
                Got::Http { request, .. } if request.0 <= more - MAX_REQUESTS as u32 => vec![http_action(request.0 + MAX_REQUESTS as u32, Method::Get, 9, "/", &[])],
                _ => vec![],
            })
        });
        let system = System {
            downloads: Arc::new(|| None),
            reveal: Arc::new(|_: &Path| {}),
            http: Arc::new(|_: &HttpJob, _: &dyn Fn() -> bool| Some((HttpOutcome::Response { status: 200, headers: vec![] }, vec![0; 10]))),
            services: None,
        };
        let runtime = Box::new(Once(vec![plugin("p", &["p"])], RefCell::new(Some(script)), seen.clone(), files, pictures));
        let (mut p, tasks) = Plugins::stepped(runtime, system, None);
        assert!(p.open_row(0, "p").is_some());
        run_dry(&mut p, &tasks, &mut |_, _| {});
        p.input("go");
        run_dry(&mut p, &tasks, &mut |p, _| p.open.as_ref().unwrap().books().unwrap());
        let mut got = http_answers(&seen);
        got.sort_by_key(|(r, _, _)| *r);
        assert_eq!(got, (1..=more).map(|r| (r, HttpOutcome::Response { status: 200, headers: vec![] }, 10)).collect::<Vec<_>>(), "none answered unreachable");
        p.open.as_ref().unwrap().settled().unwrap();
    }

    /// Round 4 (Astra): a dropped file the tree shows waits to be decoded while the whole is held; once the session
    /// took the read that held it, the decode starts and the picture is drawn (no placeholder left for good).
    #[test]
    fn a_decode_waiting_for_room_starts_once_a_read_is_taken() {
        let dir = temp_dir("waiting-decode");
        let (png_file, big) = (dir.join("a.png"), dir.join("big.bin"));
        let mut png = Vec::new();
        image_png(&mut png);
        std::fs::write(&png_file, &png).unwrap();
        std::fs::write(&big, b"12345").unwrap();
        let (seen, files, pictures): (Seen, FileMap, Pictures) = Default::default();
        files.lock().unwrap().insert(FileId(1), Dropped { path: png_file.clone(), name: "a.png".into(), size: png.len() as u64 });
        // Counted as the whole of the reads' limit, as it was dropped.
        files.lock().unwrap().insert(FileId(2), Dropped { path: big.clone(), name: "big.bin".into(), size: MAX_READING });
        let script: Script = Box::new(|got, ctx| {
            Ok(match got {
                Got::Open => vec![ui(node("t", Kind::Divider))],
                Got::Input(t) if t == "go" => vec![
                    Action::Read { request: RequestId(1), file: FileId(2), path: ctx.files[&FileId(2)].path.clone() },
                    ui(node("p", Kind::Picture { picture: pui::Picture::File { file: FileId(1) }, caption: String::new(), large: false, spots: vec![] })),
                ],
                _ => vec![],
            })
        });
        let runtime = Box::new(Once(vec![plugin("p", &["p"])], RefCell::new(Some(script)), seen.clone(), files, pictures));
        let (mut p, tasks) = Plugins::stepped(runtime, System::real(), None);
        assert!(p.open_row(0, "p").is_some());
        run_dry(&mut p, &tasks, &mut |_, _| {});
        // As if a write as large as the writes' limit were on its way: with the read, the whole is held.
        let write = p.open.as_ref().unwrap().books.take(Hold::Write, MAX_WRITING).unwrap();
        p.input("go");
        assert_eq!(turn_at(&tasks, 0), Turn::Did);
        p.poll();
        let o = p.open.as_ref().unwrap();
        assert_eq!(o.held(), MAX_HELD);
        assert!(o.decoding.is_empty() && !o.decoded.contains_key(&FileId(1)), "no room to decode: it waits");
        assert_eq!(p.pending, 1, "only the read on its way");
        run_dry(&mut p, &tasks, &mut |p, _| p.open.as_ref().unwrap().books().unwrap());
        assert!(seen.lock().unwrap().iter().any(|g| matches!(g, Got::File { outcome: FileOutcome::Data { size: 5 }, .. })));
        assert_eq!(p.panel_scene().unwrap().pictures.len(), 1, "decoded once the read was taken");
        drop(write);
        p.open.as_ref().unwrap().settled().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Round 3 (Astra): what the session asks for is counted on its plug-in's thread before it is handed on: writes'
    /// bytes and a picture's (with what decoding it takes) waiting for the window are counted before it polls, a
    /// write past the writes' limit holds no bytes on its way, and each count goes once its data does (written,
    /// decoded into the picture kept).
    #[test]
    fn writes_and_pictures_are_counted_before_the_window_takes_them() {
        let (seen, files, pictures): (Seen, FileMap, Pictures) = Default::default();
        let mut png = Vec::new();
        image_png(&mut png);
        let encoded = png.len() as u64;
        pictures.lock().unwrap().insert(PictureId(1), png);
        let script: Script = Box::new(|got, _| {
            let shown = ui(node("p", Kind::Picture { picture: pui::Picture::Sent { picture: PictureId(1) }, caption: String::new(), large: false, spots: vec![] }));
            Ok(match got {
                Got::Open => vec![ui(node("t", Kind::Divider))],
                Got::Input(t) if t == "go" => {
                    let mut out: Vec<Action> = (1..=MAX_WRITES as u32 + 1).map(|r| Action::Write { request: RequestId(r), name: format!("w{r}.txt"), bytes: vec![1; 10], beside: None }).collect();
                    out.push(Action::Picture(PictureId(1)));
                    out.push(shown);
                    out
                }
                _ => vec![],
            })
        });
        // No folder to write into: every write is answered `failed`, its bytes let go all the same.
        let system = System { downloads: Arc::new(|| None), reveal: Arc::new(|_: &Path| {}), http: Arc::new(|_: &HttpJob, _: &dyn Fn() -> bool| None), services: None };
        let runtime = Box::new(Once(vec![plugin("p", &["p"])], RefCell::new(Some(script)), seen.clone(), files, pictures));
        let (mut p, tasks) = Plugins::stepped(runtime, system, None);
        assert!(p.open_row(0, "p").is_some());
        run_dry(&mut p, &tasks, &mut |_, _| {});
        p.input("go");
        assert_eq!(turn_at(&tasks, 0), Turn::Did);
        // Not polled: the batch waits in the channel to the window.
        let o = p.open.as_ref().unwrap();
        assert_eq!((o.pieces(Hold::Write), o.count(Hold::Write)), (MAX_WRITES, 10 * MAX_WRITES as u64));
        assert_eq!(o.count(Hold::Picture), encoded + 3 * 4, "the encoded bytes and what decoding 3 × 1 pixels takes");
        o.books().unwrap();
        run_dry(&mut p, &tasks, &mut |p, _| p.open.as_ref().unwrap().books().unwrap());
        let written = seen.lock().unwrap().iter().filter(|g| matches!(g, Got::Written { outcome: Err(WriteOutcome::Failed), .. })).count();
        assert_eq!(written, MAX_WRITES + 1, "every write answered");
        let o = p.open.as_ref().unwrap();
        o.settled().unwrap();
        assert_eq!((o.pieces(Hold::Write), o.count(Hold::Picture)), (0, 3 * 4), "the writes' bytes gone, the picture kept by its pixels");
    }

    /// Round 2, item 3: a picture sent again and again in one batch is decoded once, and a decode left behind by a
    /// newer one is counted until it comes back, then dropped for the newer: the pictures' count is always what is
    /// held, and comes back to the pictures kept.
    #[test]
    fn a_picture_sent_again_is_decoded_once_a_batch_and_counted_by_its_decodes() {
        let (seen, files, pictures): (Seen, FileMap, Pictures) = Default::default();
        let mut png = Vec::new();
        image_png(&mut png);
        pictures.lock().unwrap().insert(PictureId(1), png);
        let script: Script = Box::new(|got, _| {
            let shown = ui(node("p", Kind::Picture { picture: pui::Picture::Sent { picture: PictureId(1) }, caption: String::new(), large: false, spots: vec![] }));
            Ok(match got {
                Got::Open => vec![shown],
                Got::Input(_) => vec![Action::Picture(PictureId(1)), Action::Picture(PictureId(1)), Action::Picture(PictureId(1)), shown],
                _ => vec![],
            })
        });
        let runtime = Box::new(Once(vec![plugin("p", &["p"])], RefCell::new(Some(script)), seen, files, pictures));
        let (mut p, tasks) = Plugins::stepped(runtime, System::real(), None);
        assert!(p.open_row(0, "p").is_some());
        run_dry(&mut p, &tasks, &mut |_, _| {});
        p.input("a");
        assert_eq!(turn_at(&tasks, 0), Turn::Did);
        p.poll();
        assert_eq!(p.pending, 1, "one decode for the three copies");
        // A second batch while the first decode waits: two decodes on their way, each counted.
        p.input("b");
        assert_eq!(turn_at(&tasks, 0), Turn::Did);
        p.poll();
        let o = p.open.as_ref().unwrap();
        assert_eq!((o.pieces(Hold::Picture), p.pending), (2, 2));
        o.books().unwrap();
        run_dry(&mut p, &tasks, &mut |p, _| p.open.as_ref().unwrap().books().unwrap());
        let o = p.open.as_ref().unwrap();
        o.settled().unwrap();
        assert_eq!(o.sent.len(), 1);
        assert_eq!(o.count(Hold::Picture), 3 * 4, "the one picture kept, 3 × 1 pixels");
        assert_eq!(p.panel_scene().unwrap().pictures.len(), 1);
    }

    /// #61 review B1: a plug-in's picture is counted by what its header says decoding takes, before it is decoded:
    /// a small PNG that says thousands of pixels a side is not decoded at all.
    #[test]
    fn a_picture_that_says_too_many_pixels_is_not_decoded() {
        let (seen, files, pictures): (Seen, FileMap, Pictures) = Default::default();
        let mut bomb = Vec::new();
        png_saying(&mut bomb, 5_000, 5_000);
        assert_eq!(Picture::sent_size(&bomb), Some((5_000, 5_000)));
        pictures.lock().unwrap().insert(PictureId(1), bomb);
        let script: Script = Box::new(|got, _| {
            Ok(match got {
                Got::Open => vec![Action::Picture(PictureId(1)), ui(node("p", Kind::Picture { picture: pui::Picture::Sent { picture: PictureId(1) }, caption: String::new(), large: false, spots: vec![] }))],
                _ => vec![],
            })
        });
        let runtime = Box::new(Once(vec![plugin("p", &["p"])], RefCell::new(Some(script)), seen, files, pictures));
        let (mut p, tasks) = Plugins::stepped(runtime, System::real(), None);
        assert!(p.open_row(0, "p").is_some());
        assert_eq!(turn_at(&tasks, 0), Turn::Did);
        p.poll();
        assert_eq!(p.pending, 0, "no decode started");
        let o = p.open.as_ref().unwrap();
        assert_eq!((o.count(Hold::Picture), o.sent.len()), (0, 0));
        assert!(p.panel_scene().unwrap().pictures.is_empty());
    }

    /// A small seeded generator for the property test (xorshift64*).
    pub(super) struct Rng(pub(super) u64);

    impl Rng {
        fn next(&mut self) -> u64 {
            let mut x = self.0;
            x ^= x >> 12;
            x ^= x << 25;
            x ^= x >> 27;
            self.0 = x;
            x.wrapping_mul(0x2545_F491_4F6C_DD1D)
        }
        pub(super) fn below(&mut self, n: u64) -> u64 {
            self.next() % n
        }
        pub(super) fn chance(&mut self, percent: u64) -> bool {
            self.below(100) < percent
        }
    }

    /// What the property test sees from outside the program: the sessions that stopped (closed by the test, or by
    /// their own fault or close), and what the system was asked to do, by the session that asked. The writes are
    /// files in `out`, named after their session.
    struct World {
        stopped: Mutex<BTreeSet<u32>>,
        done: Mutex<Vec<(String, u32)>>,
        out: PathBuf,
        writes: Mutex<BTreeSet<String>>,
        /// The test's own ledger of HTTP answers, kept apart from the program's books: by session, the answers the
        /// system gave (pieces, bytes), and those the session was handed.
        answers: Mutex<BTreeMap<u32, (usize, u64)>>,
        taken: Mutex<BTreeMap<u32, (usize, u64)>>,
    }

    impl World {
        /// The session stops: the writes made so far are taken as made before, so any file of it found later was
        /// written after its stop.
        fn stop(&self, session: u32) {
            self.new_writes();
            self.stopped.lock().unwrap().insert(session);
        }

        /// The files written since the last look, each checked as carried out for its session.
        fn new_writes(&self) {
            let names: Vec<String> = std::fs::read_dir(&self.out).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
            for name in names {
                if self.writes.lock().unwrap().insert(name.clone()) {
                    self.carry_out("a write", session_in(&name));
                }
            }
        }

        /// The system does `what` for `session`: never once it stopped.
        fn carry_out(&self, what: &str, session: u32) {
            assert!(!self.stopped.lock().unwrap().contains(&session), "{what} carried out for session {session} after it stopped");
            self.done.lock().unwrap().push((what.to_string(), session));
        }

        /// Into the ledger: `bytes` more in `ledger` for `session`.
        fn record(ledger: &Mutex<BTreeMap<u32, (usize, u64)>>, session: u32, bytes: u64) {
            let mut l = ledger.lock().unwrap();
            let e = l.entry(session).or_default();
            e.0 += 1;
            e.1 += bytes;
        }

        /// The answers the system gave `session` and the session was not yet handed, by the ledger.
        fn waiting(&self, session: u32) -> (usize, u64) {
            let given = self.answers.lock().unwrap().get(&session).copied().unwrap_or_default();
            let taken = self.taken.lock().unwrap().get(&session).copied().unwrap_or_default();
            assert!(taken.0 <= given.0 && taken.1 <= given.1, "session {session} was handed answers the system never gave: {taken:?} of {given:?}");
            (given.0 - taken.0, given.1 - taken.1)
        }
    }

    /// The session's number in a name the property test gave: `s<n>` up to the first character that is no digit.
    fn session_in(text: &str) -> u32 {
        let at = text.find('s').expect("a session's name") + 1;
        text[at..].chars().take_while(char::is_ascii_digit).collect::<String>().parse().expect("a session number")
    }

    /// What the property test's plug-in was handed.
    enum Handed {
        Open,
        Input,
        Event(pui::Event),
        Drop,
        Answer,
        Close,
    }

    /// The property test's plug-in: each open is a session of its own, numbered, that draws trees at random and asks
    /// for reads, writes, requests, pictures (the same one twice in a batch at times) and 打开所在文件夹, each named
    /// after it; it stops itself now and then (out of time, stopped, closed). It checks every event and drop it is
    /// handed against the latest tree it gave.
    struct Fuzzed {
        session: u32,
        rng: Rng,
        world: Arc<World>,
        latest: Option<Tree>,
        go: bool,
        zone: bool,
        multiple: bool,
        rows: Vec<String>,
        pictures: Vec<PictureId>,
        files: BTreeMap<FileId, Dropped>,
        next: u32,
        png: Vec<u8>,
    }

    impl Fuzzed {
        fn tree(&self) -> Tree {
            let icon = self.files.keys().next().map(|f| pui::Picture::File { file: *f });
            let rows = self.rows.iter().map(|r| pui::ListRow { id: r.clone(), icon, title: r.clone(), subtitle: String::new(), right: String::new(), buttons: vec![] }).collect();
            let mut children = vec![node("go", Kind::Button { label: "go".into(), enabled: self.go, strong: false }), node("re", Kind::Button { label: "re".into(), enabled: true, strong: false }), node("l", Kind::List { rows })];
            if self.zone {
                children.push(node("drop", Kind::DropZone { label: "d".into(), accept: vec!["png".into(), "txt".into()], multiple: self.multiple, slim: false }));
            }
            for p in &self.pictures {
                children.push(node(&format!("p{}", p.0), Kind::Picture { picture: pui::Picture::Sent { picture: *p }, caption: String::new(), large: false, spots: vec![] }));
            }
            Tree { root: node("root", Kind::Column { children }) }
        }

        fn request(&mut self) -> RequestId {
            self.next += 1;
            RequestId(self.next)
        }

        fn reads(&mut self) -> Vec<Action> {
            let files: Vec<(FileId, PathBuf)> = self.files.iter().map(|(f, d)| (*f, d.path.clone())).collect();
            if files.is_empty() {
                return Vec::new();
            }
            (0..1 + self.rng.below(3))
                .map(|_| {
                    let (file, path) = files[self.rng.below(files.len() as u64) as usize].clone();
                    Action::Read { request: self.request(), file, path }
                })
                .collect()
        }

        fn http(&mut self) -> Action {
            let request = self.request();
            let url = format!("https://example.com/s{}/{}", self.session, request.0);
            Action::Http { request, method: Method::Post, target: ft_plugin_core::url::parse(&url).unwrap(), url, headers: vec![], body: vec![2; 8], wait: WAIT, after: Duration::ZERO }
        }

        fn respond(&mut self, handed: Handed) -> Result<Vec<Action>, Fault> {
            if let Handed::Event(e) = &handed {
                let latest = self.latest.as_ref().expect("an event before any tree");
                assert!(event_fits(latest, e), "session {} was handed an event of a tree it replaced: {e:?}", self.session);
            }
            if !matches!(handed, Handed::Close) && self.rng.chance(3) {
                self.world.stop(self.session);
                return Err(if self.rng.chance(50) { Fault::Time } else { Fault::Cancelled });
            }
            let s = self.session;
            let mut out = Vec::new();
            match handed {
                Handed::Event(pui::Event::Clicked { id }) if id == "go" => {
                    self.go = false;
                    let request = self.request();
                    out.push(Action::Write { request, name: format!("s{s}-{}.txt", request.0), bytes: vec![1; 16], beside: None });
                    out.push(self.http());
                    out.push(Action::Reveal { path: PathBuf::from(format!("s{s}")) });
                    out.extend(self.reads());
                    let picture = PictureId(1 + self.rng.below(3) as u32);
                    if !self.pictures.contains(&picture) {
                        self.pictures.push(picture);
                    }
                    out.push(Action::Picture(picture));
                    if self.rng.chance(50) {
                        out.push(Action::Picture(picture));
                    }
                }
                Handed::Event(pui::Event::Clicked { .. }) => {
                    self.go = true;
                    self.zone = self.rng.chance(70);
                    self.multiple = self.rng.chance(50);
                }
                Handed::Event(pui::Event::RowClicked { row, .. }) => self.rows.retain(|r| *r != row),
                Handed::Event(pui::Event::Dropped { .. }) | Handed::Drop => out.extend(self.reads()),
                Handed::Input | Handed::Open => {
                    self.zone = self.rng.chance(70);
                    if self.rows.len() < 5 && self.rng.chance(60) {
                        let row = format!("r{}", self.next);
                        self.next += 1;
                        self.rows.push(row);
                    }
                    if self.pictures.len() > 1 && self.rng.chance(20) {
                        self.pictures.remove(0);
                    }
                }
                Handed::Answer => {
                    if self.rng.chance(30) {
                        out.extend(self.reads());
                    }
                    if self.rng.chance(20) {
                        out.push(self.http());
                    }
                }
                Handed::Event(_) | Handed::Close => {}
            }
            if self.rng.chance(2) {
                self.world.stop(s);
                out.push(Action::Close);
                return Ok(out);
            }
            if matches!(out.last(), Some(Action::Picture(_)) | None) || self.rng.chance(80) {
                let tree = self.tree();
                self.latest = Some(tree.clone());
                out.push(Action::Ui(tree));
            }
            Ok(out)
        }
    }

    impl Running for Fuzzed {
        fn input(&mut self, _: &str) -> Result<Vec<Action>, Fault> {
            self.respond(Handed::Input)
        }
        fn event(&mut self, event: pui::Event) -> Result<Vec<Action>, Fault> {
            self.respond(Handed::Event(event))
        }
        fn drop_files(&mut self, zone: &str, files: Vec<Dropped>) -> Result<Vec<Action>, Fault> {
            let mut told = Vec::new();
            for d in files {
                self.next += 1;
                let file = FileId(self.next);
                told.push(pui::DroppedFile { file, name: d.name.clone(), size: d.size, path: None });
                self.files.insert(file, d);
            }
            let event = pui::Event::Dropped { id: zone.into(), files: told };
            let latest = self.latest.as_ref().expect("a drop before any tree");
            assert!(event_fits(latest, &event), "session {} was handed a drop on a zone its tree no longer has", self.session);
            self.respond(Handed::Drop)
        }
        fn file_read(&mut self, _: RequestId, _: FileOutcome, _: Vec<u8>) -> Result<Vec<Action>, Fault> {
            self.respond(Handed::Answer)
        }
        fn written(&mut self, _: RequestId, _: Result<PathBuf, WriteOutcome>) -> Result<Vec<Action>, Fault> {
            self.respond(Handed::Answer)
        }
        fn http(&mut self, _: RequestId, outcome: HttpOutcome, body: Vec<u8>) -> Result<Vec<Action>, Fault> {
            // An answer the system gave (one refused at once, past the requests' limit, is `unreachable`).
            if matches!(outcome, HttpOutcome::Response { .. }) {
                World::record(&self.world.taken, self.session, body.len() as u64);
            }
            self.respond(Handed::Answer)
        }
        fn saved(&mut self, _: RequestId, _: SaveOutcome) -> Result<Vec<Action>, Fault> {
            self.respond(Handed::Answer)
        }
        fn close(&mut self) -> Result<Vec<Action>, Fault> {
            self.respond(Handed::Close)
        }
        fn picture(&self, _: PictureId) -> Option<Vec<u8>> {
            Some(self.png.clone())
        }
        fn file(&self, id: FileId) -> Option<Dropped> {
            self.files.get(&id).cloned()
        }
    }

    /// The property test's plug-ins: the fuzzed one, when installed. Each opener is a new session, numbered when it
    /// is made.
    struct FuzzRuntime {
        plugins: Vec<Plugin>,
        world: Arc<World>,
        sessions: Arc<AtomicU32>,
        seed: u64,
    }

    impl Runtime for FuzzRuntime {
        fn plugins(&self) -> &[Plugin] {
            &self.plugins
        }
        fn icon(&self, _: &str) -> Option<Vec<u8>> {
            None
        }
        fn opener(&self, _: &str) -> Option<Opener> {
            let session = self.sessions.fetch_add(1, Ordering::SeqCst) + 1;
            let (world, seed) = (self.world.clone(), self.seed);
            Some(Box::new(move |_: Start| {
                let mut png = Vec::new();
                image_png(&mut png);
                let mut f = Fuzzed {
                    session,
                    rng: Rng(seed ^ (u64::from(session) << 32) | 1),
                    world,
                    latest: None,
                    go: true,
                    zone: true,
                    multiple: false,
                    rows: Vec::new(),
                    pictures: Vec::new(),
                    files: BTreeMap::new(),
                    next: 0,
                    png,
                };
                let first = f.respond(Handed::Open)?;
                Ok((Box::new(f) as Box<dyn Running>, first))
            }))
        }
    }

    /// The books of the open panel, at any moment: none past its limit, the host holding no more than [`MAX_HELD`]
    /// for the plug-in, the pictures counted at least as those kept; and while `session`'s generation is the live
    /// one, the answers counted are, piece by piece and byte by byte, those the test's own ledger has given and not
    /// yet handed to it: whichever thread or channel they wait in, none uncounted.
    fn books_hold(p: &Plugins, world: &World, session: Option<u32>) {
        let Some(o) = p.open.as_ref() else { return };
        o.books().unwrap();
        let (Some(s), true) = (session, o.calls.is_some() && p.live.load(Ordering::Acquire) == o.gen) else { return };
        let (n, bytes) = world.waiting(s);
        assert_eq!((o.pieces(Hold::Receive), o.count(Hold::Receive)), (n, bytes), "session {s}: the answers counted are not those waiting");
    }

    /// Round 2: the property test. Events, drops, inputs, trees, answers, stops (the plug-in's own, a close, a
    /// removal by a rescan) and the turns of every loop come in an order a seeded generator picks, trial after trial.
    /// At no point may
    /// - an HTTP request, a write or a 打开所在文件夹 be carried out for a session that stopped,
    /// - an event or a drop made on a tree the session replaced be handed to it,
    /// - a count go below nothing (the books' own check), stop matching what it counts, or pass its limit, or the
    ///   host hold more than [`MAX_HELD`] for the plug-in;
    ///
    /// and once nothing is on its way, nothing may still be counted (no leak).
    #[test]
    fn no_interleaving_breaks_the_generations_or_the_books() {
        let base = temp_dir("fuzz");
        let png_file = base.join("a.png");
        let mut png = Vec::new();
        image_png(&mut png);
        std::fs::write(&png_file, &png).unwrap();
        let txt = base.join("b.txt");
        std::fs::write(&txt, b"text").unwrap();
        let folder = base.join("c.png");
        std::fs::create_dir_all(&folder).unwrap();
        let gone = base.join("gone.png");
        let candidates = [png_file.clone(), txt.clone(), folder.clone(), gone.clone()];
        for trial in 0..300u64 {
            eprintln!("trial {trial}");
            let out = base.join(format!("out{trial}"));
            std::fs::create_dir_all(&out).unwrap();
            let world = Arc::new(World { stopped: Mutex::default(), done: Mutex::default(), out: out.clone(), writes: Mutex::default(), answers: Mutex::default(), taken: Mutex::default() });
            let sessions = Arc::new(AtomicU32::new(0));
            let installed = Arc::new(AtomicBool::new(true));
            let seed = 0x9E37_79B9_7F4A_7C15 ^ (trial + 1).wrapping_mul(0x1000_0000_01B3);
            let runtime_of = {
                let (world, sessions, installed) = (world.clone(), sessions.clone(), installed.clone());
                move || -> Box<dyn Runtime> {
                    let plugins = if installed.load(Ordering::SeqCst) { vec![plugin("p", &["p"])] } else { vec![] };
                    Box::new(FuzzRuntime { plugins, world: world.clone(), sessions: sessions.clone(), seed })
                }
            };
            let scan: Scan = Arc::new(runtime_of.clone());
            let (w1, w2, into) = (world.clone(), world.clone(), out.clone());
            let system = System {
                downloads: Arc::new(move || Some(into.clone())),
                reveal: Arc::new(move |path: &Path| w1.carry_out("a 打开所在文件夹", session_in(&path.to_string_lossy()))),
                http: Arc::new(move |job: &HttpJob, _: &dyn Fn() -> bool| {
                    let session = session_in(&job.target.path);
                    w2.carry_out("an HTTP request", session);
                    World::record(&w2.answers, session, 32);
                    Some((HttpOutcome::Response { status: 200, headers: vec![] }, vec![3; 32]))
                }),
                services: None,
            };
            let (mut p, tasks) = Plugins::stepped(runtime_of(), system, Some(scan));
            let mut rng = Rng(seed);
            let mut current: Option<u32> = None;
            let after = {
                let world = world.clone();
                move |p: &mut Plugins, o: Outcome, current: &mut Option<u32>| {
                    if o.closed || !p.is_open() {
                        if let Some(s) = current.take() {
                            world.stop(s);
                        }
                    }
                    books_hold(p, &world, *current);
                }
            };
            for _ in 0..80 {
                match rng.below(13) {
                    0 if !p.is_open() => {
                        if p.open_row(0, "p").is_some() {
                            current = Some(sessions.load(Ordering::SeqCst));
                        }
                    }
                    0 | 1 => {
                        let id = if rng.chance(70) { "go" } else { "re" };
                        p.panel_event(PanelEvent::Component(pui::Event::Clicked { id: id.into() }));
                    }
                    2 => {
                        let row = p.open.as_ref().and_then(|o| o.tree.clone()).and_then(|t| match t.find("l").map(|n| n.kind.clone()) {
                            Some(Kind::List { rows }) if !rows.is_empty() => Some(rows[rng.below(rows.len() as u64) as usize].id.clone()),
                            _ => None,
                        });
                        if let Some(row) = row {
                            p.panel_event(PanelEvent::Component(pui::Event::RowClicked { list: "l".into(), row }));
                        }
                    }
                    3 => {
                        let paths = (0..1 + rng.below(4)).map(|_| candidates[rng.below(candidates.len() as u64) as usize].clone()).collect();
                        p.panel_event(PanelEvent::Dropped { id: "drop".into(), paths });
                    }
                    4 => {
                        p.input(&format!("t{}", rng.below(100)));
                    }
                    5..=7 => {
                        for _ in 0..1 + rng.below(3) {
                            let n = tasks.borrow().len();
                            if n > 0 {
                                turn_at(&tasks, rng.below(n as u64) as usize);
                            }
                            world.new_writes();
                        }
                    }
                    8 | 9 => {
                        if let Ok(back) = p.results.try_recv() {
                            let o = p.take(back);
                            after(&mut p, o, &mut current);
                        }
                    }
                    10 => {
                        if p.is_open() && rng.chance(40) {
                            if let Some(s) = current.take() {
                                world.stop(s);
                            }
                            p.close();
                        }
                    }
                    11 => {
                        installed.store(rng.chance(80), Ordering::SeqCst);
                        p.rescan();
                    }
                    _ => {
                        run_dry(&mut p, &tasks, &mut |p, o| after(p, o, &mut current));
                        world.new_writes();
                    }
                }
                books_hold(&p, &world, current);
            }
            run_dry(&mut p, &tasks, &mut |p, o| after(p, o, &mut current));
            world.new_writes();
            assert_eq!(p.pending, 0, "every job came back");
            if let Some(o) = p.open.as_ref() {
                o.settled().unwrap_or_else(|e| panic!("trial {trial}: {e}"));
                assert_eq!(o.busy, 0);
            }
            if let Some(s) = current.take() {
                world.stop(s);
            }
            p.close();
            run_dry(&mut p, &tasks, &mut |_, _| {});
            world.new_writes();
            drop(p);
            let _ = std::fs::remove_dir_all(&out);
        }
        let _ = std::fs::remove_dir_all(&base);
    }

    /// A small PNG, written by hand: the signature, a header, one row of three red pixels, the end.
    pub(super) fn image_png(out: &mut Vec<u8>) {
        png_saying(out, 3, 1);
    }

    /// The same few bytes with a header that says `width` × `height` pixels (only a 3 × 1 picture's data follows).
    fn png_saying(out: &mut Vec<u8>, width: u32, height: u32) {
        fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
            out.extend_from_slice(&(data.len() as u32).to_be_bytes());
            let start = out.len();
            out.extend_from_slice(kind);
            out.extend_from_slice(data);
            let crc = crc32(&out[start..]);
            out.extend_from_slice(&crc.to_be_bytes());
        }
        fn crc32(bytes: &[u8]) -> u32 {
            let mut c = 0xFFFF_FFFFu32;
            for b in bytes {
                c ^= u32::from(*b);
                for _ in 0..8 {
                    c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
                }
            }
            !c
        }
        fn adler(bytes: &[u8]) -> u32 {
            let (mut a, mut b) = (1u32, 0u32);
            for x in bytes {
                a = (a + u32::from(*x)) % 65521;
                b = (b + a) % 65521;
            }
            (b << 16) | a
        }
        out.extend_from_slice(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]);
        let mut header = Vec::new();
        header.extend_from_slice(&width.to_be_bytes());
        header.extend_from_slice(&height.to_be_bytes());
        header.extend_from_slice(&[8, 2, 0, 0, 0]);
        chunk(out, b"IHDR", &header);
        // One stored deflate block: the filter byte and three RGB pixels.
        let raw = [0u8, 255, 0, 0, 255, 0, 0, 255, 0, 0];
        let mut z = vec![0x78, 0x01, 0x01];
        z.extend_from_slice(&(raw.len() as u16).to_le_bytes());
        z.extend_from_slice(&(!(raw.len() as u16)).to_le_bytes());
        z.extend_from_slice(&raw);
        z.extend_from_slice(&adler(&raw).to_be_bytes());
        chunk(out, b"IDAT", &z);
        chunk(out, b"IEND", &[]);
    }
}

/// A fetch came back; posted by its thread to the launcher window. `WM_APP + 0x3E`: the value after the update's.
pub(super) const WM_PLUGINS: u32 = WM_APP + 0x3E;

/// Test builds only: a file in the data folder that points the store at a server of the test's own, one line per
/// setting: `url\t<releases address>` (a loopback address; anything else is refused), `key\t<64 bytes of hex>` and
/// `auto` (自动更新扩展 runs, which it does not otherwise).
/// Read once at start; a normal build never reads it. Without the file, or without a `url` line, a test build's
/// store reaches no network at all.
#[cfg(feature = "desktop-tests")]
pub const TEST_FILE: &str = "store-test.txt";

/// Why a fetch of the index came to nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum FetchFailure {
    /// No connection, no name, a timeout, a cut.
    Unreachable(String),
    /// GitHub answered, but not with the file.
    Http(u32),
    /// The index or its signature was read but not believed (a redirect off GitHub among it).
    Unverifiable(String),
    /// The fetch was stopped (the pages were left, or the program is closing); nothing to say.
    Cancelled,
}

impl FetchFailure {
    fn line(&self) -> String {
        match self {
            FetchFailure::Unreachable(_) => text::UNREACHABLE.to_string(),
            FetchFailure::Http(s) => text::http(*s),
            FetchFailure::Unverifiable(_) => text::UNVERIFIABLE.to_string(),
            FetchFailure::Cancelled => String::new(),
        }
    }
}

/// A `GET` as the steps take it: the address and the body limit; the real one is [`guarded_get`]. A step makes its
/// requests one after another through it, so a getter that answers [`FetchError::Cancelled`] once stopped means no
/// request is sent after the stop.
pub(crate) type Getter<'a> = &'a dyn Fn(&str, usize) -> Result<Response, FetchError>;

/// The index and its signature fetched, the signature checked over the index's bytes, the shape checked.
pub(crate) fn fetch_index(get: Getter<'_>, releases: &str, key: &[u8; 64]) -> Result<Index, FetchFailure> {
    let body = |url: &str, limit: usize| -> Result<Vec<u8>, FetchFailure> {
        match get(url, limit) {
            Ok(Response { status: 200, body }) => Ok(body),
            Ok(Response { status, .. }) => Err(FetchFailure::Http(status)),
            Err(FetchError::TooLarge) => Err(FetchFailure::Unverifiable("over the size limit".into())),
            Err(FetchError::Cancelled) => Err(FetchFailure::Cancelled),
            Err(FetchError::Redirect(to)) => Err(FetchFailure::Unverifiable(format!("a redirect not followed: {to}"))),
            Err(e) => Err(FetchFailure::Unreachable(format!("{e:?}"))),
        }
    };
    let index_bytes = body(&index::index_url(releases), index::MAX_INDEX)?;
    let sig_bytes = body(&index::signature_url(releases), index::MAX_SIGNATURE)?;
    let signature = index::decode_signature(&String::from_utf8_lossy(&sig_bytes)).ok_or_else(|| FetchFailure::Unverifiable("the signature file is not 64 bytes of base64".into()))?;
    let hash = ft_update_win::crypto::sha256(&index_bytes).ok_or_else(|| FetchFailure::Unverifiable("the hash provider refused".into()))?;
    if !ft_update_win::crypto::verify_p256(key, &hash, &signature) {
        return Err(FetchFailure::Unverifiable("the signature did not verify".into()));
    }
    let text = std::str::from_utf8(&index_bytes).map_err(|_| FetchFailure::Unverifiable("the index is not UTF-8".into()))?;
    index::decode(text, releases).map_err(|r| FetchFailure::Unverifiable(r.to_string()))
}

/// The package of `entry` fetched to memory, its size and SHA-256 the index's, its archive and manifest checked
/// against the entry. `Err` is the line for the page.
pub(crate) fn fetch_package(get: Getter<'_>, entry: &Entry) -> Result<Package, String> {
    let bytes = match get(&entry.url, entry.size as usize) {
        Ok(Response { status: 200, body }) => body,
        Ok(Response { status, .. }) => return Err(trf!("{} GitHub 返回了 {status}。", "{} GitHub returned {status}.", text::DOWNLOAD_FAILED)),
        Err(FetchError::TooLarge) => return Err(text::HASH_FAILED.to_string()),
        Err(FetchError::Cancelled) => return Err(text::DOWNLOAD_FAILED.to_string()),
        Err(_) => return Err(text::DOWNLOAD_FAILED.to_string()),
    };
    if bytes.len() as u64 != entry.size || ft_update_win::crypto::sha256(&bytes).is_none_or(|h| h != entry.sha256) {
        return Err(text::HASH_FAILED.to_string());
    }
    package::read_for(&bytes, entry).map_err(|r| text::package_refused(&r.to_string()))
}

/// Whether a redirect to `url` may be followed: one of GitHub's hosts over `https`, or the store's own origin (a test
/// build's loopback server; for a normal build that is `https://github.com`, already among GitHub's hosts): the
/// scheme, host and port as [`url::parse`] reads them, the parser the request goes out with.
fn may_follow(target: &str, releases: &str) -> bool {
    if index::may_redirect_to(target) {
        return true;
    }
    match (url::parse(target), url::parse(releases)) {
        (Some(u), Some(r)) => (u.secure, u.host, u.port) == (r.secure, r.host, r.port),
        _ => false,
    }
}

/// One `GET` of the store through the update module's WinHTTP, redirects checked hop by hop, stopped by `stop`.
fn guarded_get(url: &str, agent: &str, limit: usize, releases: &str, stop: &AtomicBool) -> Result<Response, FetchError> {
    counted_get(url, agent, limit, releases, stop, &|_| ())
}

/// [`guarded_get`], with `came` told how many bytes each piece adds.
fn counted_get(url: &str, agent: &str, limit: usize, releases: &str, stop: &AtomicBool, came: &dyn Fn(usize)) -> Result<Response, FetchError> {
    let allow = |u: &str| may_follow(u, releases);
    http::get_counted(url, agent, limit, &http::Redirects { allow: &allow, max: index::MAX_REDIRECTS }, stop, came)
}

/// What one of the store's pictures is fetched as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StorePicture {
    Icon,
    Shot,
    /// A screenshot where it is shown small.
    Small,
    /// A picture of what is new.
    New(Cut),
}

impl StorePicture {
    /// What the picture with this SHA-256 is kept under.
    fn key(self, sha256: &str) -> String {
        match self {
            StorePicture::Icon | StorePicture::Shot => sha256.to_string(),
            StorePicture::Small => crate::centre::plugins::small(sha256),
            StorePicture::New(cut) => cut.key(sha256),
        }
    }
}

/// The pictures of what is new as they came, by their SHA-256: only those that show are kept decoded. Who fetches one
/// holds its place, so that another who wants it, cut otherwise, waits for it and does not fetch it too.
type Packed = Arc<Mutex<HashMap<String, Arc<Mutex<Option<Arc<Vec<u8>>>>>>>>;

/// The picture `image`, decoded as `kind`: fetched, or where it is of what is new and came before, as it was kept.
fn fetch_picture(get: Getter<'_>, image: &Image, kind: StorePicture, packed: &Packed) -> Result<Picture, String> {
    let bytes = if matches!(kind, StorePicture::New(_)) {
        let place = packed.lock().unwrap_or_else(|e| e.into_inner()).entry(image.sha256.clone()).or_default().clone();
        let mut place = place.lock().unwrap_or_else(|e| e.into_inner());
        match &*place {
            Some(bytes) if bytes.len() as u64 != image.size => return Err(NOT_IT.into()),
            Some(bytes) => bytes.clone(),
            None => place.insert(Arc::new(fetch_file(get, image)?)).clone(),
        }
    } else {
        Arc::new(fetch_file(get, image)?)
    };
    let picture = match kind {
        StorePicture::Icon => Picture::from_sent(&bytes),
        StorePicture::Shot | StorePicture::New(Cut::Large) => Picture::from_shot(&bytes),
        StorePicture::Small | StorePicture::New(Cut::Small) => Picture::from_small_shot(&bytes),
        StorePicture::New(Cut::Beside) => Picture::from_top(&bytes, ft_ui::centre::TOLD_SHAPE),
    };
    picture.ok_or_else(|| "it is no picture".into())
}

const NOT_IT: &str = "it is not the file the index names";

/// The file of `image`, its size and SHA-256 the index's.
fn fetch_file(get: Getter<'_>, image: &Image) -> Result<Vec<u8>, String> {
    let bytes = match get(&image.url, image.size as usize) {
        Ok(Response { status: 200, body }) => body,
        Ok(Response { status, .. }) => return Err(format!("GitHub answered {status}")),
        Err(e) => return Err(format!("{e:?}")),
    };
    if bytes.len() as u64 != image.size || ft_update_win::crypto::sha256(&bytes).is_none_or(|h| ft_update_core::hex::encode(&h) != image.sha256) {
        return Err(NOT_IT.into());
    }
    Ok(bytes)
}

/// The pictures of the store's pages, fetched while one of them shows.
#[derive(Default)]
struct StorePictures {
    /// A page of the store shows; with the plug-in whose own page it is.
    looking: Option<Option<String>>,
    /// The plug-ins the store shows with a screenshot each, for what is looked for.
    found: Vec<String>,
    /// The pictures of what is new that show or are about to: no others are kept decoded.
    new: Vec<(Image, Cut)>,
    /// Of those, the ones on their way, and the ones that could not be had since a page of the store was last opened.
    coming: HashSet<String>,
    failed: HashSet<String>,
    packed: Packed,
    /// Those that are here, by what they are kept under ([`StorePicture::key`]): icons, and until the store is left the screenshots of the plug-ins looked at.
    have: HashMap<String, Picture>,
    /// Stops the last round.
    stop: Arc<AtomicBool>,
    round: Arc<Mutex<Round>>,
    workers: Vec<JoinHandle<()>>,
}

/// What the threads take their pictures from. They are the same for every round: one that a slow answer still holds up
/// goes on with the round there is by then, so however often the page changes there are no more than [`PICTURE_THREADS`].
#[derive(Default)]
struct Round {
    waiting: VecDeque<(Image, StorePicture)>,
    stop: Arc<AtomicBool>,
    /// The files of this visit to the store.
    packed: Packed,
    /// The threads that have not been told that nothing is left.
    threads: usize,
}

impl StorePictures {
    /// What `index` names for the page that shows and is not here, that plug-in's own first. What the index no longer names
    /// is let go.
    fn missing(&mut self, index: &StoreIndex) -> VecDeque<(Image, StorePicture)> {
        let Some(of) = &self.looking else { return VecDeque::new() };
        let page = |e: &Entry| e.shown_page().map(Cow::into_owned).unwrap_or_default();
        let shown = index.plugins.iter().find(|e| Some(&e.id) == of.as_ref()).map(page).unwrap_or_default();
        let own = shown.icon.into_iter().map(|i| (i, StorePicture::Icon)).chain(shown.shots.into_iter().map(|s| (s.image, StorePicture::Shot)));
        let icons = index.plugins.iter().filter_map(|e| Some((page(e).icon?, StorePicture::Icon)));
        let found = self.found.iter().filter_map(|id| index.plugins.iter().find(|e| e.id == *id));
        let small = found.filter_map(|e| Some((page(e).shots.into_iter().next()?.image, StorePicture::Small))).filter(|(i, _)| !self.have.contains_key(&i.sha256));
        let mut keys = HashSet::new();
        let all: VecDeque<(Image, StorePicture)> = own
            .chain(self.new_ones())
            .chain(icons)
            .chain(small)
            .filter(|(image, kind)| {
                let key = kind.key(&image.sha256);
                !self.have.contains_key(&key) && keys.insert(key)
            })
            .collect();
        let mut named: HashSet<String> = self.new.iter().map(|(i, cut)| cut.key(&i.sha256)).collect();
        for p in index.plugins.iter().filter_map(|e| e.page.as_ref()) {
            named.extend(p.icon.as_ref().map(|i| i.sha256.clone()));
            let shots = p.shots.iter().chain(p.en.iter().flat_map(|en| &en.shots));
            named.extend(shots.flat_map(|s| [StorePicture::Shot, StorePicture::Small].map(|k| k.key(&s.image.sha256))));
        }
        self.have.retain(|key, _| named.contains(key));
        all
    }

    /// Those of what is new that are neither here nor given up.
    fn new_ones(&self) -> Vec<(Image, StorePicture)> {
        let wanting = self.new.iter().map(|(image, cut)| (image, StorePicture::New(*cut), cut.key(&image.sha256)));
        wanting.filter(|(_, _, key)| !self.have.contains_key(key) && !self.failed.contains(key)).map(|(image, kind, _)| (image.clone(), kind)).collect()
    }

    /// What is new shows these from now on. The others are let go, and those that are not here go before all the round
    /// under way has left: how many threads that adds.
    fn show_new(&mut self, new: Vec<(Image, Cut)>) -> usize {
        let keys: HashSet<String> = new.iter().map(|(i, cut)| cut.key(&i.sha256)).collect();
        let before = std::mem::replace(&mut self.new, new);
        for key in before.iter().map(|(i, cut)| cut.key(&i.sha256)).filter(|key| !keys.contains(key)) {
            self.have.remove(&key);
        }
        // The round that begins when a page opens has them all.
        if self.looking.is_none() || self.stop.load(Ordering::SeqCst) {
            return 0;
        }
        let missing = self.new_ones();
        let mut round = self.round.lock().unwrap_or_else(|e| e.into_inner());
        round.waiting.retain(|(image, kind)| {
            let key = kind.key(&image.sha256);
            let stays = !matches!(kind, StorePicture::New(_)) || keys.contains(&key);
            if !stays {
                self.coming.remove(&key);
            }
            stays
        });
        let mut added = 0;
        for (image, kind) in missing.into_iter().rev() {
            if self.coming.insert(kind.key(&image.sha256)) {
                round.waiting.push_front((image, kind));
                added += 1;
            }
        }
        let more = added.min(PICTURE_THREADS.saturating_sub(round.threads));
        round.threads += more;
        more
    }

    /// The store was left: its icons stay, for the next time.
    fn leave(&mut self, index: Option<&StoreIndex>) {
        self.stop();
        self.looking = None;
        self.found.clear();
        self.new.clear();
        self.coming.clear();
        self.failed.clear();
        self.packed = Packed::default();
        // Its files go with it, though its threads may still be there.
        let mut round = self.round.lock().unwrap_or_else(|e| e.into_inner());
        round.waiting.clear();
        round.packed = self.packed.clone();
        drop(round);
        let icons = || index.into_iter().flat_map(|i| i.plugins.iter()).filter_map(|e| e.page.as_ref()?.icon.as_ref());
        self.have.retain(|sha256, _| icons().any(|i| i.sha256 == *sha256));
    }

    fn stop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        self.workers.retain(|w| !w.is_finished());
    }

    /// A new round, for these: how many threads it adds, one for each while there is room. Those still there may be
    /// held up for long, and are not counted on.
    fn begin(&mut self, waiting: VecDeque<(Image, StorePicture)>) -> usize {
        self.stop = Arc::default();
        self.coming = waiting.iter().filter(|(_, kind)| matches!(kind, StorePicture::New(_))).map(|(image, kind)| kind.key(&image.sha256)).collect();
        let mut round = self.round.lock().unwrap_or_else(|e| e.into_inner());
        let more = waiting.len().min(PICTURE_THREADS.saturating_sub(round.threads));
        *round = Round { waiting, stop: self.stop.clone(), packed: self.packed.clone(), threads: round.threads + more };
        more
    }

    /// What the round with this stop brought, or could not have; of one whose round was stopped nothing is kept, nor is one
    /// of what is new that no longer shows. Whether there is a picture more.
    fn take(&mut self, round: &AtomicBool, key: String, picture: Option<Picture>) -> bool {
        if round.load(Ordering::SeqCst) {
            return false;
        }
        let new = self.coming.remove(&key);
        match picture {
            Some(_) if new && !self.new.iter().any(|(i, cut)| cut.key(&i.sha256) == key) => false,
            Some(picture) => {
                self.have.insert(key, picture);
                true
            }
            None => {
                if new {
                    self.failed.insert(key);
                }
                false
            }
        }
    }
}

/// The next picture, with the stop of its round and the files there are; with none the thread that asked is to end. The round is free again once
/// this returns: the threads fetch side by side.
fn next_picture(round: &Mutex<Round>) -> Option<(Image, StorePicture, Arc<AtomicBool>, Packed)> {
    let mut round = round.lock().unwrap_or_else(|e| e.into_inner());
    let next = if round.stop.load(Ordering::SeqCst) { None } else { round.waiting.pop_front() };
    if next.is_none() {
        round.threads = round.threads.saturating_sub(1);
    }
    next.map(|(image, kind)| (image, kind, round.stop.clone(), round.packed.clone()))
}

/// How many pictures are fetched at once.
const PICTURE_THREADS: usize = 4;

/// A page of the store shows, that of plug-in `of` or the list ([`PluginsAct::Look`]).
fn look(of: Option<String>) {
    with_live(|l| {
        l.pictures.looking = Some(of);
        l.pictures.found.clear();
        l.pictures.failed.clear();
    });
    fetch_pictures();
}

/// The store shows these with a screenshot each ([`PluginsAct::Found`]).
fn look_for(found: Vec<String>) {
    with_live(|l| l.pictures.found = found);
    fetch_pictures();
}

/// What is new shows these ([`PluginsAct::New`]).
fn show_new(new: Vec<(Image, Cut)>) {
    let threads = with_live(|l| l.pictures.show_new(new)).unwrap_or(0);
    add_threads(threads);
}

/// The pictures the page that shows still waits for, a few at once. One that cannot be had is left out, and tried again
/// when a page of the store is next opened.
fn fetch_pictures() {
    let threads = with_live(|l| {
        l.pictures.stop();
        if !l.record.store_allowed || l.key.is_none() || l.releases.is_none() {
            return None;
        }
        let waiting = l.pictures.missing(l.index.as_ref()?);
        Some(l.pictures.begin(waiting))
    });
    add_threads(threads.flatten().unwrap_or(0));
}

/// So many more threads for the round under way, which has them in its count.
fn add_threads(threads: usize) {
    let Some((round, releases, agent, mailbox, cancel, hwnd)) = with_live(|l| {
        let releases = l.releases.clone()?;
        Some((l.pictures.round.clone(), releases, l.user_agent.clone(), l.mailbox.clone(), l.cancel.clone(), l.hwnd))
    })
    .flatten() else {
        return;
    };
    for _ in 0..threads {
        let (of, releases, agent, mailbox, cancel) = (round.clone(), releases.clone(), agent.clone(), mailbox.clone(), cancel.clone());
        let work = move || {
            while let Some((image, kind, stop, packed)) = next_picture(&of) {
                let get = |url: &str, limit: usize| guarded_get(url, &agent, limit, &releases, &stop);
                let picture = match fetch_picture(&get, &image, kind, &packed) {
                    Ok(picture) => Some(picture),
                    Err(_) if stop.load(Ordering::SeqCst) => continue,
                    Err(why) => {
                        log(&format!("plugins: the picture {} was not taken: {why}", image.url));
                        None
                    }
                };
                deliver(&mailbox, &cancel, hwnd, Arrived::Picture(stop.clone(), kind.key(&image.sha256), picture));
            }
        };
        match std::thread::Builder::new().name("ft-plugins-picture".into()).spawn(work) {
            Ok(worker) => {
                with_live(|l| l.pictures.workers.push(worker));
            }
            Err(e) => {
                round.lock().unwrap_or_else(|e| e.into_inner()).threads -= 1;
                log(&format!("plugins: a thread for pictures could not start ({e})"));
            }
        }
    }
}

/// What a thread brought back.
enum Arrived {
    /// The picture kept under this ([`StorePicture::key`]), if it could be had, and the stop of the round that fetched it.
    Picture(Arc<AtomicBool>, String, Option<Picture>),
    Index(Result<Index, FetchFailure>),
    /// The package of the plug-in with this id, verified, or the line that says why not: what the step under way fetched.
    Package(String, Result<Box<Package>, String>),
    /// The same, for one of those the person asked for ([`getting`]).
    Got(String, Result<Box<Package>, String>),
    /// More of one of those has come.
    Part,
    /// What was read at this path, or why it is no plug-in, for the so-manieth time something was handed over ([`handed`]).
    Handed(u64, String, Result<Box<handed::Read>, String>),
    /// What this plug-in said to its removal.
    Farewell(farewell::Asking, farewell::Said),
}

/// The step under way: one at a time, beside those in [`getting`].
#[derive(Clone, Debug, PartialEq, Eq)]
enum Job {
    Index,
    /// Fetching, then installing, the plug-in with this id and name: for 全部更新 or 自动更新扩展.
    Install { id: String, name: String },
}

/// A successful fetch replaces the whole list. Share it with the pages so each picture
/// can refresh the snapshot without copying every entry.
struct StoreIndex {
    plugins: Arc<Vec<Entry>>,
    front: Arc<Front>,
    at: Instant,
}

impl StoreIndex {
    fn new(index: Index, at: Instant) -> Self {
        Self { plugins: Arc::new(index.plugins), front: Arc::new(Front { news: index.news, collections: index.collections }), at }
    }
}

struct Live {
    /// The releases address; `None` for a build that reaches nothing.
    releases: Option<String>,
    user_agent: String,
    key: Option<[u8; 64]>,
    plugins_dir: PathBuf,
    record_file: PathBuf,
    record: Record,
    /// `plugins.json` was read at the start (or was not there). When it could not be read, nothing is known of the
    /// settings: `record` is the defaults with the store switch off, and nothing writes over the file this run.
    record_known: bool,
    /// `plugins.json` could not be written: the line says so until a write succeeds.
    record_unsaved: bool,
    /// Every folder under `plugins/` named like an id, as last scanned.
    found: Vec<Found>,
    /// The plug-ins turned off: `plugins/disabled.txt` ([`install::DISABLED`], the file the plug-in panel reads), as
    /// last read; a read that fails keeps what was read before, and `None` until one succeeds (each plug-in is shown
    /// 状态未知, never on).
    disabled: Option<Vec<String>>,
    index: Option<StoreIndex>,
    /// The last fetch failed; with an index in hand, the page shows that index under a 刷新失败 line.
    index_failed: Option<FetchFailure>,
    job: Option<Job>,
    /// What the last step came to, until the next begins; of several under way together, what each came to.
    outcomes: Vec<LastStep>,
    /// The plug-ins the person asked for one by one, in that order, and the threads that fetch them.
    getting: Vec<getting::Getting>,
    getters: Vec<JoinHandle<()>>,
    hwnd: isize,
    mailbox: Arc<Mutex<Vec<Arrived>>>,
    worker: Option<JoinHandle<()>>,
    /// The step under way's own stop: set when the pages are left (an index fetch), when 允许连接扩展商店 is turned
    /// off (any step) or at exit; its thread sends no request after it is set, and its result is dropped.
    job_stop: Arc<AtomicBool>,
    /// Set at exit: a thread's result is dropped.
    cancel: Arc<AtomicBool>,
    wanted: Wanted,
    pictures: StorePictures,
    /// 自动更新扩展.
    auto: auto::Unasked,
    /// 全部更新.
    together: together::Together,
    /// The plug-in that is asked before its removal.
    farewell: Option<farewell::Farewell>,
    /// Files of the person's own that are to be installed.
    handed: handed::Handed,
}

impl Live {
    /// The last step, about no one plug-in's row of the store, did not come to what was asked.
    fn say(&mut self, text: impl Into<String>) {
        self.tell(LastStep { plugin: None, ok: false, text: text.into() });
    }

    /// What came of a step for plug-in `id`.
    fn say_of(&mut self, id: &str, ok: bool, text: impl Into<String>) {
        self.tell(LastStep { plugin: Some(id.to_string()), ok, text: text.into() });
    }

    fn tell(&mut self, step: LastStep) {
        self.unsaid(step.plugin.clone().as_deref());
        self.outcomes.push(step);
    }

    /// What was said of plug-in `id` (`None`: of no one plug-in, as of 全部更新) holds no more; nor what was said of any
    /// other, unless several are under way: then each keeps its own.
    fn unsaid(&mut self, id: Option<&str>) {
        let several = !self.getting.is_empty() || self.together.under_way().is_some();
        self.outcomes.retain(|o| several && o.plugin.as_deref() != id);
    }

    /// What the installed plug-in `id` is called.
    fn name_of(&self, id: &str) -> String {
        self.found.iter().find(|f| f.id == id).and_then(|f| f.plugin.as_ref().ok()).map_or_else(|| id.to_string(), |p| name_of(p).to_string())
    }

    /// The last step's own words.
    fn said(&self) -> String {
        self.outcomes.last().map(|o| o.text.clone()).unwrap_or_default()
    }

    /// What came of the step for plug-in `id`.
    fn came_of(&self, id: &str) -> Option<&LastStep> {
        self.outcomes.iter().find(|o| o.plugin.as_deref() == Some(id))
    }
}

/// Plug-ins installed without a page for each: those chosen in the installer ([`super::setup`]) and
/// on 快速设置. Everything goes through the steps of the store page, with its checks.
#[derive(Default)]
struct Wanted {
    /// Still to be asked for.
    ids: Vec<String>,
    /// Asked for ([`getting`]).
    now: Vec<String>,
    /// The index was asked for since the first of them.
    asked: bool,
    done: Vec<String>,
    /// With why each could not be had.
    failed: Vec<(String, String)>,
    /// The installer's own, whose outcome is said in a notice and kept in its file.
    setup: Vec<String>,
}

impl Wanted {
    fn busy(&self) -> bool {
        !self.ids.is_empty() || !self.now.is_empty() || !self.done.is_empty() || !self.failed.is_empty()
    }

    fn has(&self, id: &str) -> bool {
        self.now.iter().chain(&self.ids).any(|w| w == id)
    }

    fn add(&mut self, id: &str) {
        if !self.has(id) {
            self.failed.retain(|(f, _)| f != id);
            self.ids.push(id.to_string());
        }
    }
}

thread_local! {
    static LIVE: RefCell<Option<Live>> = const { RefCell::new(None) };
}

/// `plugins/disabled.txt` as it is on disk; `None`, logged, when it cannot be read (never taken for an empty list).
fn read_disabled(fs: &dyn Fs, plugins_dir: &Path) -> Option<Vec<String>> {
    install::read_disabled(fs, plugins_dir)
        .map_err(|e| log(&format!("plugins: {} not read ({e}); the pages keep what they last read, or show 状态未知", install::DISABLED)))
        .ok()
}

fn nonce() -> String {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0).to_string()
}

/// `plugins.json` as stored, read through the same disk as the steps ([`install::read_record`]), and whether it is
/// known: none is the defaults. One that cannot be read, or that is there and cannot be understood (not JSON, not a
/// record, a format this build does not know), leaves nothing known of the settings: the defaults in memory with the
/// store switch off (nothing connects), and `false`, so that nothing writes over the file this run (the start makes
/// no settings, and no save happens).
fn read_record(file: &Path) -> (Record, bool) {
    let why = match install::read_record(&StdFs, file) {
        Ok(Ok(r)) => return (r, true),
        Ok(Err(e)) => format!("is not a record this build understands ({e:?})"),
        Err(e) => format!("could not be read ({e})"),
    };
    log(&format!("plugins: {} {why}; kept as it is: the store does not connect and no setting is written this run", record::FILE));
    (Record { store_allowed: false, ..Record::default() }, false)
}

/// What the store runs with: the one setting of a normal build, or a test build's overrides.
struct Setting {
    releases: Option<String>,
    key: Option<[u8; 64]>,
    auto_update: bool,
}

/// A normal build: the one address, unless 03's gate places this copy as a development build, which reaches nothing.
#[cfg(not(feature = "desktop-tests"))]
fn setting(_data_dir: &Path, place: Place) -> Setting {
    Setting { releases: (place != Place::Development).then(|| ft_plugin_store::RELEASES.to_string()), key: PUBLIC_KEY, auto_update: true }
}

/// A test build: no network unless the test file names a loopback server.
#[cfg(feature = "desktop-tests")]
fn setting(data_dir: &Path, _place: Place) -> Setting {
    let mut s = Setting { releases: None, key: PUBLIC_KEY, auto_update: false };
    let Ok(text) = std::fs::read_to_string(data_dir.join(TEST_FILE)) else {
        log(&format!("plugins: no {TEST_FILE}: a test build's store reaches no network"));
        return s;
    };
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        match line.split_once('\t').unwrap_or((line, "")) {
            ("url", url) if is_loopback(url) => s.releases = Some(url.to_string()),
            ("url", _) => log(&format!("plugins: {TEST_FILE}: the url is not a loopback address; refused, no network")),
            ("key", hex) => match ft_update_core::hex::decode(hex).and_then(|v| <[u8; 64]>::try_from(v).ok()) {
                Some(k) => s.key = Some(k),
                None => log(&format!("plugins: {TEST_FILE}: the key is not 64 bytes of hex; the build's own stays")),
            },
            ("auto", _) => s.auto_update = true,
            _ => log(&format!("plugins: {TEST_FILE}: a line not understood")),
        }
    }
    log(&format!("plugins: {TEST_FILE} read; network {}", if s.releases.is_some() { "to the test's server" } else { "none" }));
    s
}

/// `http://127.x.x.x[:port]/...` or `http://localhost[:port]/...`, the only addresses a test build may reach, as
/// [`url::parse`] reads them.
#[cfg(feature = "desktop-tests")]
fn is_loopback(address: &str) -> bool {
    url::parse(address).is_some_and(|u| !u.secure && (u.host.eq_ignore_ascii_case("localhost") || u.host.starts_with("127.")))
}

/// Reads `plugins.json`, finishes or undoes the steps an earlier run left ([`install::start`]: the staging folder
/// cleaned, a plug-in set aside put back, the settings of a plug-in that is gone forgotten), scans the installed
/// plug-ins and places this copy. Called once, before the message loop, after the pages' hooks are installed. Nothing
/// is fetched here.
pub(super) fn start(version: &str, dev_build: bool, data_dir: &Path, data_dir_given: bool, hwnd: HWND) {
    let local_app_data = crate::storage::default_data_dir().parent().and_then(Path::parent).map(Path::to_path_buf).unwrap_or_default();
    let exe = std::env::current_exe().ok();
    let place = policy::place(exe.as_deref(), &local_app_data, dev_build, data_dir_given);
    let Setting { releases, key, auto_update } = setting(data_dir, place);
    let plugins_dir = install::folder(data_dir);
    let record_file = data_dir.join(record::FILE);
    let (mut record, record_known) = read_record(&record_file);
    let install::Started { cleaned, found, forgotten, recorded, enabled_again, unknown } = install::start(&StdFs, &plugins_dir, record_known.then_some(&mut record));
    for id in &cleaned.restored {
        log(&format!("plugins: {id} was found set aside by a step that did not finish; put back"));
    }
    for id in &cleaned.pending {
        log(&format!("plugins: {id} is set aside and could not be put back; kept, and tried again at the next start"));
    }
    for why in &unknown {
        log(&format!("plugins: {why} could not be read; what needs it is left for the next start"));
    }
    if cleaned.removed > 0 || cleaned.left > 0 {
        log(&format!("plugins: {} leftover(s) of unfinished steps removed, {} left for the next start", cleaned.removed, cleaned.left));
    }
    for id in &forgotten {
        log(&format!("plugins: the settings of {id} forgotten: its folder is gone"));
    }
    for id in &recorded {
        log(&format!("plugins: {id} given settings of its own installation: {} had none for it", record::FILE));
    }
    for id in &enabled_again {
        log(&format!("plugins: {id} taken off {}: its folder is gone", install::DISABLED));
    }
    if unknown.is_empty() && cleaned.pending.is_empty() {
        discard(kept::sweep(data_dir, &|id| found.iter().any(|f| f.id == id)));
    }
    let disabled = read_disabled(&StdFs, &plugins_dir);
    for f in &found {
        if let Err(why) = &f.plugin {
            log(&format!("plugins: {} does not load: {why}", f.id));
        }
    }
    log(&format!(
        "plugins: {} installed, 允许连接扩展商店 {}, 自动更新扩展 {}, network {}, key {}",
        found.len(),
        if record.store_allowed { "on" } else { "off" },
        if record.auto_update { "on" } else { "off" },
        if releases.is_some() { "to the plug-in repository" } else { "none" },
        if key.is_some() { "present" } else { "none" }
    ));
    let live = Live {
        releases,
        user_agent: ft_update_core::manifest::user_agent(version),
        key,
        plugins_dir,
        record_file,
        record,
        record_known,
        record_unsaved: false,
        found,
        disabled,
        index: None,
        index_failed: None,
        job: None,
        outcomes: Vec::new(),
        getting: Vec::new(),
        getters: Vec::new(),
        hwnd: hwnd.0 as isize,
        mailbox: Arc::new(Mutex::new(Vec::new())),
        worker: None,
        job_stop: Arc::new(AtomicBool::new(false)),
        cancel: Arc::new(AtomicBool::new(false)),
        wanted: Wanted::default(),
        pictures: StorePictures::default(),
        auto: auto::Unasked::new(auto_update),
        together: together::Together::default(),
        farewell: None,
        handed: handed::Handed::default(),
    };
    LIVE.with(|l| *l.borrow_mut() = Some(live));
    if !forgotten.is_empty() || !recorded.is_empty() {
        save_record();
    }
}

/// The folders of plug-ins that are gone, deleted on a thread of their own: they may hold much.
fn discard(folders: Vec<PathBuf>) {
    if folders.is_empty() {
        return;
    }
    if let Err(e) = std::thread::Builder::new().name("ft-plugins-folder".into()).spawn(move || folders.iter().for_each(|f| kept::discard(f))) {
        log(&format!("plugins: the folders of plug-ins that are gone are left to the next start ({e})"));
    }
}

fn with_live<R>(f: impl FnOnce(&mut Live) -> R) -> Option<R> {
    LIVE.with(|l| l.borrow_mut().as_mut().map(f))
}

/// `plugins.json` written whole, through the same disk as the steps ([`install::write_record`]); never over a file
/// that could not be read at the start. A failure is kept for the pages' line.
fn save_record() -> bool {
    let Some((file, record, known)) = with_live(|l| (l.record_file.clone(), l.record.clone(), l.record_known)) else { return false };
    let ok = known && install::write_record(&StdFs, &file, &record).is_ok();
    if !ok {
        log(&format!("plugins: {} not written{}", record::FILE, if known { "" } else { ": it could not be read at the start" }));
    }
    with_live(|l| l.record_unsaved = !ok);
    ok
}

/// What was said is in the language from before: it goes, and why a plug-in cannot be used is read again.
pub(super) fn language_changed() {
    with_live(|l| l.outcomes.clear());
    rescan();
    crate::centre::plugins_changed();
}

/// The plug-ins and the list of plug-ins turned off read again; what cannot be read keeps what was read before.
fn rescan() {
    rescan_with(&StdFs);
}

fn rescan_with(fs: &dyn Fs) {
    with_live(|l| {
        match install::scan(fs, &l.plugins_dir) {
            Ok(found) => l.found = found,
            Err(e) => log(&format!("plugins: the plug-ins folder could not be read ({e}); the pages keep what they showed")),
        }
        if let Some(d) = read_disabled(fs, &l.plugins_dir) {
            l.disabled = Some(d);
        }
    });
}

/// 停用 (`on` false) or 启用 of an installed plug-in: `plugins/disabled.txt` written whole; a write that fails leaves
/// the plug-in as it was and says so. The list as written is what the pages show, even if the reread after it fails.
fn set_enabled(fs: &dyn Fs, id: &str, on: bool) {
    // One that does not end now is kept off all the same, for the next start too: this changes none of its files.
    let still_runs = !on && !withdraw(id);
    let result = with_live(|l| l.found.iter().any(|f| f.id == id).then(|| install::set_disabled(fs, &l.plugins_dir, id, !on))).flatten();
    match result {
        Some(Ok(list)) => {
            log(&format!("plugins: {id} {}", if on { "enabled" } else { "disabled" }));
            with_live(|l| {
                l.disabled = Some(list);
                l.unsaid(Some(id));
                if still_runs {
                    l.say(text::OFF_STILL_RUNS);
                }
            });
        }
        Some(Err(e)) => {
            log(&format!("plugins: {} not written ({e}); {id} stays as it was", install::DISABLED));
            with_live(|l| l.say(text::NOT_SAVED));
        }
        None => {}
    }
    rescan_with(fs);
    installed_changed();
}

/// 在后台运行 of an installed plug-in switched: it starts, or ends once its panel is not open, with the list read after this.
fn set_background(id: &str, on: bool) -> bool {
    let was = with_live(|l| l.record.clone());
    let set = with_live(|l| {
        let Some(plugin) = l.found.iter().find_map(|f| f.plugin.as_ref().ok().filter(|p| p.id == id)) else { return false };
        l.record_known && install::set_background(&StdFs, &l.plugins_dir, &mut l.record, plugin, on).map_err(|e| log(&format!("plugins: 在后台运行 of {id} not set: {e:?}"))).is_ok()
    });
    // One that is not written down does not hold: what runs goes by the file.
    if set != Some(true) || !save_record() {
        with_live(|l| {
            l.record = was.unwrap_or_default();
            l.say(text::NOT_SAVED);
        });
        return false;
    }
    log(&format!("plugins: {id} {} the background", if on { "runs in" } else { "no longer runs in" }));
    with_live(|l| l.unsaid(Some(id)));
    installed_changed();
    true
}

/// The same, as a plug-in asks for it: the person set it there. Not for another installation than the one it is of. The list is read again in any case, which is how the plug-in hears
/// what came of it ([`Plugins::take_asks`]).
pub(super) fn stay(Asked { plugin, mark, on }: &Asked) {
    let (mark, on) = (mark.as_deref(), *on);
    let is = with_live(|l| l.found.iter().filter(|f| f.mark.as_deref() == mark).find_map(|f| f.plugin.as_ref().ok().filter(|p| p.may_stay && same_installation(plugin, p)).map(|p| l.record.in_background(p, f.mark.as_deref())))).flatten();
    if is != Some(!on) || !set_background(&plugin.id, on) {
        installed_changed();
    }
}

/// 在输入栏显示 of an installed plug-in switched: its gauges go, or come back, with the list read after this.
fn set_gauges(id: &str, on: bool) {
    let was = with_live(|l| l.record.clone());
    let set = with_live(|l| l.record_known && install::set_gauges(&StdFs, &l.plugins_dir, &mut l.record, id, on).map_err(|e| log(&format!("plugins: 在输入栏显示 of {id} not set: {e:?}"))).is_ok());
    if set != Some(true) || !save_record() {
        with_live(|l| {
            l.record = was.unwrap_or_default();
            l.say(text::NOT_SAVED);
        });
        return;
    }
    log(&format!("plugins: {id} {} the input row", if on { "shows in" } else { "no longer shows in" }));
    with_live(|l| l.unsaid(Some(id)));
    installed_changed();
}

/// What the threads brought back, applied; [`WM_PLUGINS`]'s body, and part of every mailbox drain.
pub(super) fn drain() {
    let arrived: Vec<Arrived> = with_live(|l| std::mem::take(&mut *l.mailbox.lock().unwrap_or_else(|e| e.into_inner()))).unwrap_or_default();
    for a in arrived {
        match a {
            Arrived::Part => {
                changed();
                continue;
            }
            Arrived::Picture(round, key, picture) => {
                if with_live(|l| l.pictures.take(&round, key, picture)).unwrap_or(false) {
                    changed();
                }
                continue;
            }
            Arrived::Handed(number, path, result) => {
                handed::came(number, path, result);
                changed();
                continue;
            }
            Arrived::Index(result) => {
                with_live(|l| {
                    l.job = None;
                    // A fetch that was stopped (the pages left, the switch turned off) is dropped, whatever it brought.
                    let result = if l.job_stop.load(Ordering::SeqCst) { Err(FetchFailure::Cancelled) } else { result };
                    match &result {
                        Ok(index) => log(&format!("plugins: index fetched and verified: {} plug-in(s)", index.plugins.len())),
                        Err(FetchFailure::Cancelled) => log("plugins: the index fetch was stopped"),
                        Err(why) => log(&format!("plugins: the index was not taken: {why:?}{}", if l.index.is_some() { "; the last list stays" } else { "" })),
                    }
                    match &result {
                        Ok(_) => l.auto.done.clear(),
                        Err(why) => auto::check_failed(l, why),
                    }
                    // The pages do not hear of a failure of one nobody asked for.
                    if !std::mem::take(&mut l.auto.step) || result.is_ok() {
                        take_index(&mut l.index, &mut l.index_failed, result, auto::now());
                    }
                });
                if with_live(|l| std::mem::take(&mut l.auto.again)).unwrap_or(false) {
                    start_index();
                }
                fetch_pictures();
            }
            Arrived::Package(id, result) => {
                let (name, stopped) = with_live(|l| {
                    let name = match &l.job {
                        Some(Job::Install { name, .. }) => name.clone(),
                        _ => id.clone(),
                    };
                    (name, l.job_stop.load(Ordering::SeqCst) || !l.record.store_allowed)
                })
                .unwrap_or_default();
                if with_live(|l| std::mem::take(&mut l.auto.step)).unwrap_or(false) {
                    auto::fetched(&id, result, stopped);
                    go_on();
                    farewell::go_on();
                    changed();
                    continue;
                }
                match result {
                    // The switch was turned off while the package came: nothing of it is installed, even whole.
                    _ if stopped => {
                        log(&format!("plugins: the download of {id} was stopped; nothing installed"));
                        with_live(|l| l.say_of(&id, false, text::DOWNLOAD_STOPPED));
                    }
                    Ok(_) if !with_live(|l| together::still_wanted(l, &id)).unwrap_or(false) => {
                        with_live(|l| l.say_of(&id, false, text::CHANGED_MEANWHILE));
                    }
                    Ok(package) => install_package(&package, &name),
                    Err(line) => {
                        log(&format!("plugins: {id} not installed: {line}"));
                        with_live(|l| l.say_of(&id, false, line));
                    }
                }
                with_live(|l| l.job = None);
                together::go_on();
            }
            Arrived::Got(id, result) => getting::came(&id, result),
            Arrived::Farewell(asking, said) => farewell::came(asking, said),
        }
        go_on();
        farewell::go_on();
        changed();
    }
}

/// The plug-ins in the data folder that can be loaded, switched off or not.
pub(super) fn whole(data_dir: &Path) -> Vec<String> {
    let listed = install::scan(&StdFs, &install::folder(data_dir)).unwrap_or_default();
    listed.into_iter().filter(|f| f.plugin.is_ok()).map(|f| f.id).collect()
}

/// Installs the plug-in of a pin that is not here, through the store, as the installer's are: what came of it is said
/// in a notice.
pub(super) fn fetch(id: &str) {
    let name = settings::guide::plugin_name(id);
    say(&trf!("正在安装扩展「{name}」，装好后就能使用。", "Installing “{name}”. You can use it as soon as it’s installed."));
    with_live(|l| {
        if !l.wanted.setup.iter().any(|w| w == id) {
            l.wanted.setup.push(id.to_string());
        }
    });
    act(PluginsAct::Want(id.to_string()));
}

/// The plug-ins chosen in the installer that are not here yet. Where no store is reached, in a development build or
/// with 允许连接扩展商店 off, they are left, and the start does not count as a try. `previews`: 预览文件 is on.
pub(super) fn take_setup(data_dir: &Path, previews: bool) {
    if !with_live(|l| l.releases.is_some() && l.key.is_some() && l.record.store_allowed).unwrap_or(false) {
        return;
    }
    let ids = super::setup::begin(data_dir, previews);
    if ids.is_empty() {
        return;
    }
    log(&format!("plugins: chosen in the installer: {}", ids.join(", ")));
    with_live(|l| {
        ids.iter().for_each(|id| l.wanted.add(id));
        l.wanted.setup = ids;
    });
    go_on();
}

/// On with the wanted plug-ins: those that have come, or not, are done with, and the others are asked for, all at once.
fn go_on() {
    enum Next {
        Again,
        Index,
        Install(String, Version),
        Done(Wanted),
    }
    loop {
        let next = with_live(|l| {
            if !l.wanted.busy() {
                return None;
            }
            let here = |id: &str| l.found.iter().any(|f| f.id == id && f.plugin.is_ok());
            if let Some(at) = l.wanted.now.iter().position(|id| !l.is_getting(id)) {
                let id = l.wanted.now.remove(at);
                if here(&id) {
                    l.wanted.done.push(id);
                } else {
                    let why = l.came_of(&id).map(|o| o.text.clone()).unwrap_or_default();
                    l.wanted.failed.push((id, why));
                }
                return Some(Next::Again);
            }
            let Some(id) = l.wanted.ids.first().cloned() else { return l.wanted.now.is_empty().then(|| Next::Done(std::mem::take(&mut l.wanted))) };
            if l.is_getting(&id) {
                // Asked for on the store's page too.
                l.wanted.now.push(l.wanted.ids.remove(0));
                return Some(Next::Again);
            }
            let listed = l.index.as_ref().and_then(|i| i.plugins.iter().find(|e| e.id == id)).map(|e| e.version);
            // Until the list is here, or what has this one in hand is through with it.
            if !here(&id) && (l.job == Some(Job::Index) || l.in_hand(&id)) {
                return None;
            }
            if !here(&id) && listed.is_none() && !l.wanted.asked {
                if l.job.is_some() {
                    return None;
                }
                l.wanted.asked = true;
                return Some(Next::Index);
            }
            l.wanted.ids.remove(0);
            Some(match listed {
                _ if here(&id) => {
                    l.wanted.done.push(id);
                    Next::Again
                }
                Some(version) => {
                    l.wanted.now.push(id.clone());
                    Next::Install(id, version)
                }
                None => {
                    // Not in the list at hand: a list that could not be had is why, not the plug-in.
                    let why = match &l.index_failed {
                        Some(failed) => failed.line(),
                        None if l.index.is_some() => text::NOT_LISTED.to_string(),
                        None => l.said(),
                    };
                    if l.index.is_some() {
                        l.say_of(&id, false, &why);
                    }
                    l.wanted.failed.push((id, why));
                    Next::Again
                }
            })
        })
        .flatten();
        match next {
            None => return,
            Some(Next::Again) => {}
            Some(Next::Index) => start_index(),
            Some(Next::Install(id, version)) => getting::get(&id, version),
            Some(Next::Done(wanted)) => {
                wanted_done(&wanted);
                return;
            }
        }
    }
}

/// What came of the installer's plug-ins is said once, since no page shows it; 快速设置 shows its own.
fn wanted_done(wanted: &Wanted) {
    // In the order they were chosen: they come as they come.
    let done: Vec<_> = wanted.setup.iter().filter(|id| wanted.done.contains(id)).cloned().collect();
    let mut failed = Vec::new();
    // Those with the same reason together.
    let mut why: Vec<(&str, Vec<String>)> = Vec::new();
    for (id, reason) in wanted.setup.iter().filter_map(|id| wanted.failed.iter().find(|(of, _)| of == id)) {
        failed.push(id.clone());
        // 文件预览 is tried again at the next start without a word (14's REQ-1443).
        if id == super::setup::PREVIEW {
            log(&format!("plugins: of the installer's, not installed: {id}: {reason}"));
            continue;
        }
        match why.iter_mut().find(|(r, _)| r == reason) {
            Some((_, ids)) => ids.push(id.clone()),
            None => why.push((reason, vec![id.clone()])),
        }
    }
    if done.is_empty() && failed.is_empty() {
        return;
    }
    let Some(dir) = with_live(|l| l.record_file.parent().map(Path::to_path_buf)).flatten() else { return };
    let left = super::setup::settled(&dir, &failed);
    let names = |ids: &[String]| ids.iter().map(|id| trf!("「{}」", "“{}”", super::setup::plugin_name(id))).collect::<Vec<_>>().join(tr!("", ", "));
    let mut said = Vec::new();
    if !done.is_empty() {
        said.push(trf!("已装好你选择的扩展{}。", "Installed extensions: {}.", names(&done)));
    }
    if !why.is_empty() {
        use super::setup::Left;
        log(&format!("plugins: of the installer's, not installed: {why:?} {left:?}"));
        let each = |how: &str| sentences(why.iter().map(|(why, ids)| trf!("扩展{}{how}：{why}", "{how}: {}. {why}", names(ids))));
        match left {
            Left::Waits { told: true } => {}
            Left::Waits { told: false } => said.push(sentences([&*each(tr!("还没有装上", "Extensions not installed yet")), tr!("下次启动时会再试，也可以到「设置 › 快速设置」安装。", "FinalTools will try again the next time it starts. You can also install them in Settings › Quick Setup.")])),
            Left::GivenUp => said.push(sentences([&*each(tr!("没有装上", "Extensions not installed")), tr!("需要时可以到「设置 › 快速设置」安装。", "You can install them anytime in Settings › Quick Setup.")])),
        }
    }
    if !said.is_empty() {
        say(&sentences(&said));
    }
}

fn say(text: &str) {
    #[cfg(not(test))]
    super::hold_or_show(text);
    #[cfg(test)]
    SAID.with(|s| s.borrow_mut().push(text.to_string()));
}

/// A fetch's result into the state: a verified index replaces the one in hand and clears the failure; a failure is
/// kept beside the index in hand (which stays shown); a stopped fetch changes nothing.
fn take_index(index: &mut Option<StoreIndex>, failed: &mut Option<FetchFailure>, result: Result<Index, FetchFailure>, now: Instant) {
    match result {
        Ok(i) => {
            *index = Some(StoreIndex::new(i, now));
            *failed = None;
        }
        Err(FetchFailure::Cancelled) => {}
        Err(why) => *failed = Some(why),
    }
}

/// The index as the pages show it.
fn index_now(fetching: bool, index: &Option<StoreIndex>, failed: &Option<FetchFailure>, now: Instant) -> IndexNow {
    match (fetching, index, failed) {
        (true, _, _) => IndexNow::Fetching,
        (_, Some(i), failed) => IndexNow::Ready { entries: i.plugins.clone(), front: i.front.clone(), age_secs: now.saturating_duration_since(i.at).as_secs(), refresh_failed: failed.as_ref().map(FetchFailure::line) },
        (_, None, Some(f)) => IndexNow::Failed(f.line()),
        (_, None, None) => IndexNow::NotFetched,
    }
}

/// A verified package written into the plug-ins folder, the record given the plug-in (an update keeps its settings;
/// another installation does not take over the settings of one removed: [`install::install_recorded`]), the pages
/// told.
fn install_package(package: &Package, name: &str) {
    place_package(package, name, false);
}

/// [`install_package`]; `own` for one that is not the store's but of the person's own files ([`handed`]).
fn place_package(package: &Package, name: &str, own: bool) {
    // What the person decides about the one there is not to befall another.
    if with_live(|l| l.farewell.as_ref().is_some_and(|f| f.is_of(&package.plugin.id))).unwrap_or(false) {
        log(&format!("plugins: {} not installed: it is asked before its removal", package.plugin.id));
        with_live(|l| l.say_of(&package.plugin.id, false, text::BUSY));
        return;
    }
    if farewell::is_kept_by_running(&package.plugin.id, false) {
        log(&format!("plugins: {} not installed: it runs, and the person closes it first", package.plugin.id));
        with_live(|l| l.say_of(&package.plugin.id, false, farewell::close_to_update(l, &package.plugin.id, name)));
        return;
    }
    let was = with_live(|l| l.found.iter().find(|f| f.id == package.plugin.id).and_then(|f| Some(f.plugin.as_ref().ok()?.version))).flatten();
    let had = was.is_some();
    let put = if own { install::install_own } else { install::install_recorded };
    let result = ready_for(&package.plugin.id).and_then(|()| {
        with_live(|l| put(&StdFs, &l.plugins_dir, &mut l.record, package, &nonce())).unwrap_or_else(|| Err(install::Failure::Folder("no state".into()))).map_err(|e| e.to_string())
    });
    match result {
        Ok(_) => {
            let v = package.plugin.version;
            log(&format!("plugins: {} {} installed{}", package.plugin.id, v, if own { " from files of the person's own" } else { "" }));
            if !had || own {
                // What was allowed to one of this name whose folder went without a word is not this one's; nor is what was
                // allowed to the store's that of one that may be anybody's.
                settings::forbid_account(&package.plugin.id);
            }
            with_live(|l| l.say_of(&package.plugin.id, true, if !own && was.is_some_and(|was| was <= v) { text::updated(name, &v) } else { text::installed(name, &v) }));
            save_record();
            if package.plugin.id == super::setup::PREVIEW {
                // Removed later, it is not fetched again because the installer's choice still waited.
                with_live(|l| l.record_file.parent().map(Path::to_path_buf)).flatten().iter().for_each(|dir| super::setup::forget_preview(dir));
            }
        }
        Err(e) => {
            log(&format!("plugins: {} not installed: {e}", package.plugin.id));
            with_live(|l| l.say_of(&package.plugin.id, false, text::install_failed(&e)));
        }
    }
    rescan();
    installed_changed();
}

/// Before plug-in `id` is installed or updated: it does not run, and an installation that is not an update of one that is
/// there finds nothing of an earlier one. Why not, for the page.
fn ready_for(id: &str) -> Result<(), String> {
    if !withdraw(id) {
        return Err(text::STILL_RUNS.into());
    }
    let Some(plugins_dir) = with_live(|l| l.plugins_dir.clone()) else { return Ok(()) };
    let Some(data_dir) = plugins_dir.parent() else { return Ok(()) };
    let current = install::current_folder(&StdFs, &plugins_dir, id).map_err(|e| e.to_string())?;
    // Over a folder that is there, only what is known to be a removed one's: that folder may have come by hand since.
    let left = if current.is_none() { kept::set_aside(data_dir, id) } else { kept::settle(data_dir, id) };
    discard(left.map_err(|_| text::DATA_HELD.to_string())?.into_iter().collect());
    Ok(())
}

/// A step of the store's changed the installed plug-ins (installed, updated, removed, switched off or on, keywords
/// saved): the input window reads them again ([`super::plugins_changed`]), so its rows and an open panel follow with
/// no restart. The unit tests count the calls instead (the flag it sets is the whole process's).
fn installed_changed() {
    #[cfg(not(test))]
    super::plugins_changed();
    #[cfg(test)]
    INSTALLED_CHANGED.with(|c| c.set(c.get() + 1));
}

#[cfg(test)]
thread_local! {
    static SAID: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
    /// The unit tests' count of [`installed_changed`] on this thread.
    static INSTALLED_CHANGED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// The unit tests' stand-in for the input window in [`withdraw`].
    static WITHDRAW: std::cell::RefCell<Option<WithdrawHook>> = std::cell::RefCell::new(None);
}

/// The unit tests' stand-in for the input window's withdraw.
#[cfg(test)]
type WithdrawHook = Box<dyn FnMut(&str) -> bool>;

/// A step of the store's is about to change plug-in `id` on disk (install or update, removal, 停用): before it
/// does, on the window's thread, the input window stops the plug-in's open panel and withholds its rows until the
/// plug-ins are read again ([`Plugins::withdraw`]). `false` when its process is still there: then nothing of its files is
/// changed, and the person may try again. The unit tests call their stand-in instead.
#[must_use]
fn withdraw(id: &str) -> bool {
    #[cfg(not(test))]
    let gone = super::gui::withdraw_plugin(id);
    #[cfg(test)]
    let gone = WITHDRAW.with(|w| w.borrow_mut().as_mut().is_none_or(|f| f(id)));
    gone
}

/// The pages and the input window's bar follow the state, and a test build writes it.
fn changed() {
    settings::plugins_changed();
    #[cfg(not(test))]
    super::gui::refresh();
    super::write_test_state();
}

/// On the thread: the result into the mailbox, then a post to the window; a failed post is picked up by the next
/// mailbox drain. A result after exit is dropped.
fn deliver(mailbox: &Mutex<Vec<Arrived>>, cancel: &AtomicBool, hwnd: isize, arrived: Arrived) {
    if cancel.load(Ordering::SeqCst) {
        return;
    }
    mailbox.lock().unwrap_or_else(|e| e.into_inner()).push(arrived);
    // SAFETY: posting a message with no pointers to the launcher window.
    let _ = unsafe { PostMessageW(Some(HWND(hwnd as *mut _)), WM_PLUGINS, WPARAM(0), LPARAM(0)) };
}

/// A new step's stop, kept so that leaving the pages or the exit can set it.
fn new_stop(l: &mut Live) -> Arc<AtomicBool> {
    l.job_stop = Arc::new(AtomicBool::new(false));
    l.job_stop.clone()
}

/// Whether a network step may start: [`may_reach`], and no step under way. Else why not.
fn may_connect(l: &Live) -> Result<(), &'static str> {
    if l.job.is_some() {
        return Err(text::BUSY.s());
    }
    may_reach(l)
}

/// The entry of plug-in `id`, as long as the list in hand has it at `version` and this build runs it. Else why not.
fn listed(l: &Live, id: &str, version: Version) -> Result<Entry, &'static str> {
    let entry = l.index.as_ref().and_then(|i| i.plugins.iter().find(|e| e.id == id)).ok_or(text::NOT_LISTED.s())?;
    if entry.version != version {
        return Err(text::LIST_CHANGED.s());
    }
    if !entry.runnable() {
        return Err(text::NEEDS_NEWER.s());
    }
    Ok(entry.clone())
}

/// Whether the store may be reached: the switch on, an address and a key. Else why not.
fn may_reach(l: &Live) -> Result<(), &'static str> {
    if !l.record.store_allowed {
        return Err(text::STORE_OFF.s());
    }
    if l.releases.is_none() {
        return Err(text::DEV_BUILD.s());
    }
    if l.key.is_none() {
        return Err(text::NO_KEY.s());
    }
    Ok(())
}

fn spawn(name: &str, work: impl FnOnce() + Send + 'static) {
    match std::thread::Builder::new().name(name.into()).spawn(work) {
        Ok(handle) => {
            with_live(|l| {
                if let Some(old) = l.worker.take() {
                    if old.is_finished() {
                        let _ = old.join();
                    }
                }
                l.worker = Some(handle);
            });
        }
        Err(e) => {
            log(&format!("plugins: the {name} thread could not start ({e})"));
            with_live(|l| {
                match l.job.take() {
                    Some(Job::Install { id, .. }) => l.say_of(&id, false, text::DOWNLOAD_FAILED),
                    _ => l.say(text::UNREACHABLE),
                }
            });
        }
    }
}

/// The index on a thread of its own.
fn start_index() {
    let Some((releases, agent, key, mailbox, cancel, stop, hwnd)) = with_live(|l| {
        // One nobody asked for is on its way: it is the person's from here on.
        if l.job == Some(Job::Index) && std::mem::take(&mut l.auto.step) {
            l.auto.again = l.job_stop.load(Ordering::SeqCst);
            return None;
        }
        if let Err(why) = may_connect(l) {
            l.say(why);
            return None;
        }
        let (releases, key) = (l.releases.clone()?, l.key?);
        l.job = Some(Job::Index);
        Some((releases, l.user_agent.clone(), key, l.mailbox.clone(), l.cancel.clone(), new_stop(l), l.hwnd))
    })
    .flatten() else {
        return;
    };
    log("plugins: fetching the index");
    spawn("ft-plugins-index", move || {
        let get = |url: &str, limit: usize| guarded_get(url, &agent, limit, &releases, &stop);
        let result = fetch_index(&get, &releases, &key);
        deliver(&mailbox, &cancel, hwnd, Arrived::Index(result));
    });
}

/// A step of 全部更新 or 自动更新扩展: the package of the index entry `id` at `version` on a thread of its own; installed
/// when it comes back verified. An index that lists another version now is not installed from. What the person asks for
/// by itself is [`getting::get`]'s.
fn start_install(id: &str, version: Version) {
    let Some((entry, ahead, releases, agent, mailbox, cancel, stop, hwnd)) = with_live(|l| {
        let entry = match may_connect(l).and_then(|()| listed(l, id, version)) {
            Ok(entry) => entry,
            Err(why) => {
                l.say_of(id, false, why);
                return None;
            }
        };
        let releases = l.releases.clone()?;
        l.job = Some(Job::Install { id: entry.id.clone(), name: entry.shown_name().to_string() });
        l.unsaid(Some(id));
        let ahead = l.together.ahead(&entry);
        Some((entry, ahead, releases, l.user_agent.clone(), l.mailbox.clone(), l.cancel.clone(), new_stop(l), l.hwnd))
    })
    .flatten() else {
        return;
    };
    log(&format!("plugins: fetching {} {} ({} bytes)", entry.id, entry.version, entry.size));
    spawn("ft-plugins-package", move || {
        let result = match ahead {
            Some(ahead) => ahead.take(&entry),
            None => {
                let get = |url: &str, limit: usize| guarded_get(url, &agent, limit, &releases, &stop);
                fetch_package(&get, &entry).map(Box::new)
            }
        };
        deliver(&mailbox, &cancel, hwnd, Arrived::Package(entry.id.clone(), result));
    });
}

/// Plug-in `id`, if it is installed and can run.
pub(super) fn installed_as(id: &str) -> Option<watch::Of> {
    with_live(|l| l.found.iter().find_map(|f| f.plugin.as_ref().ok().filter(|p| p.id == id).map(watch::Of::plugin))).flatten()
}

/// Every installed plug-in that can run.
pub(super) fn installed_ids() -> Vec<String> {
    with_live(|l| l.found.iter().filter_map(|f| f.plugin.as_ref().ok()).map(|p| p.id.clone()).collect()).unwrap_or_default()
}

/// The plug-in taken out: its folder renamed away first (the commit: a rename that fails changes nothing and says
/// so), then its settings, then the renamed folder removed, or left for the next start if a file of it is held
/// ([`install::remove_recorded`]); and what was kept for it ([`kept`]).
fn remove(id: &str) {
    if with_live(|l| l.job.is_none() && !l.is_getting(id)).unwrap_or(false) && !withdraw(id) {
        log(&format!("plugins: {id} not removed: its process is still there"));
        with_live(|l| l.say_of(id, false, text::remove_failed(text::STILL_RUNS.s())));
        rescan();
        return installed_changed();
    }
    let Some(result) = with_live(|l| {
        if l.job.is_some() || l.is_getting(id) {
            l.say_of(id, false, text::BUSY);
            return None;
        }
        let name = l.name_of(id);
        // Asked while the folder is there: what is kept goes only if this installation saved it.
        let data_dir = l.plugins_dir.parent().map(Path::to_path_buf).unwrap_or_default();
        let kept = kept::mark_of(&data_dir, id);
        let result = kept::leaves(&data_dir, id).map_err(|e| e.to_string()).and_then(|noted| {
            install::remove_recorded(&StdFs, &l.plugins_dir, &mut l.record, id, &nonce()).map_err(|e| {
                if noted {
                    kept::stays(&data_dir, id);
                }
                e.to_string()
            })
        });
        Some((result, name, kept, data_dir))
    })
    .flatten() else {
        return;
    };
    let (result, name, kept, data_dir) = result;
    match result {
        Ok(how) => {
            log(&format!(
                "plugins: {id} removed{}",
                match how {
                    Removed::Absent => " (its folder was already gone)",
                    Removed::Gone => "",
                    Removed::Deferred => "; some of its files are held and go at the next start",
                }
            ));
            settings::forbid_account(id);
            super::health::removed(id);
            // One that will not move now has to before another installation of it runs ([`kept::settle`]).
            discard(kept::set_aside(&data_dir, id).ok().flatten().into_iter().collect());
            with_live(|l| {
                if let Some(mark) = kept {
                    // Not waited for: one that does not come to it is left to the next start's sweep.
                    let of = id.to_string();
                    if let Err(e) = std::thread::Builder::new().name("ft-plugins-record".into()).spawn(move || kept::remove(&data_dir, &of, &mark)) {
                        log(&format!("plugins: the record of {id} is left to the next start ({e})"));
                    }
                }
                l.say_of(id, true, text::removed(&name));
            });
            save_record();
            if id == super::preview::ID {
                super::preview::removed();
            }
        }
        Err(e) => {
            log(&format!("plugins: {id} not removed: {e}"));
            with_live(|l| l.say_of(id, false, text::remove_failed(&e)));
        }
    }
    rescan();
    installed_changed();
}

/// What is written down when the person allows the folder of `id` that the page showed at `place`, which is marked for
/// it; none when it is not that folder any more.
fn allowance(l: &Live, id: &str, place: &str) -> std::io::Result<Option<String>> {
    let Some(data_dir) = l.plugins_dir.parent().filter(|_| l.record_known) else { return Err(std::io::Error::other("the settings of the plug-ins are not known")) };
    let look = || install::look(&StdFs, &l.plugins_dir, id);
    let Some(shown) = l.found.iter().find(|f| f.id == id && f.place.as_deref().unwrap_or_default() == place) else { return Ok(None) };
    if shown.place.is_none() {
        return Err(std::io::Error::other("the disk does not tell the folder from another"));
    }
    if look().as_ref() != Some(shown) {
        return Ok(None);
    }
    kept::marked(data_dir, id)?;
    // Again, for one that came in between and has the mark now: the same but for the mark is the one shown.
    Ok(look().filter(|now| *shown == Found { kept: shown.kept.clone(), ..now.clone() }).and_then(|now| now.allowance()))
}

/// The person allowed the plug-in `id`, whose folder was not put there by the store: that folder, the one the page showed
/// at `place`, is started from now on. An answer that could not be kept is none.
fn allow(id: &str, place: &str) {
    let Some(allowance) = with_live(|l| allowance(l, id, place)) else { return };
    let changed = matches!(allowance, Ok(None));
    let kept = match allowance {
        Ok(Some(a)) => {
            with_live(|l| l.record.allow(id, a));
            save_record()
        }
        Ok(None) => {
            log(&format!("plugins: {id} not allowed: its folder is not the one that was shown"));
            false
        }
        Err(e) => {
            log(&format!("plugins: {id} not allowed: {e}"));
            false
        }
    };
    with_live(|l| {
        if kept {
            l.unsaid(Some(id));
        } else {
            if let Some(s) = l.record.plugins.get_mut(id) {
                s.allowed = None;
            }
            l.say(if changed { text::FOLDER_CHANGED } else { text::NOT_SAVED });
        }
    });
    if kept {
        log(&format!("plugins: {id}, not from the store, allowed to run"));
    }
    rescan();
    installed_changed();
}

/// The 插件 pages were left (another page, or the window closed): the settings they showed close, and an index fetch under way sends no further request
/// and its result is dropped. A package being fetched for an install the person confirmed goes on (turning
/// 允许连接扩展商店 off stops it: [`store_switch_apply`]).
pub(super) fn leave() {
    with_live(|l| {
        // One that goes on to an install the person asked for, or that nobody asked for, is no page's.
        if l.job == Some(Job::Index) && !l.wanted.busy() && !l.auto.step {
            l.job_stop.store(true, Ordering::SeqCst);
            l.auto.again = false;
            log("plugins: the pages were left; the index fetch stops");
        }
        l.pictures.leave(l.index.as_ref());
        l.handed.drop_it();
    });
    super::with(|a| a.plugins.close_own());
}

/// At exit: a transfer's result is dropped and its thread given [`STOP_WITHIN`] to end.
pub(super) fn stop() {
    let Some((cancel, job_stop, workers)) = with_live(|l| {
        l.pictures.stop();
        l.together.stop();
        farewell::stop(l);
        getting::stop(l);
        let workers = l.worker.take().into_iter().chain(l.getters.drain(..)).chain(l.pictures.workers.drain(..)).chain(l.together.workers()).collect::<Vec<_>>();
        (l.cancel.clone(), l.job_stop.clone(), workers)
    }) else {
        return;
    };
    cancel.store(true, Ordering::SeqCst);
    job_stop.store(true, Ordering::SeqCst);
    let until = Instant::now() + STOP_WITHIN;
    for handle in workers {
        while !handle.is_finished() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(20));
        }
        if handle.is_finished() {
            let _ = handle.join();
        } else {
            log("plugins: a transfer did not stop in time; left to the process's end");
        }
    }
}

const STOP_WITHIN: Duration = Duration::from_secs(2);

// ------------------------------------------------------------------------------------------------ the pages' hooks

/// The installed plug-ins as the pages show them: the ones that load, and apart from them the folders that do not
/// (no version, nothing to enable; each with the index's entry under its id, what 重新安装 would install).
fn installed_now(l: &Live) -> (Vec<InstalledNow>, Vec<BrokenNow>) {
    let index = l.index.as_ref().map(|i| i.plugins.as_slice()).unwrap_or(&[]);
    let (mut loaded, mut broken) = (Vec::new(), Vec::new());
    // Index a long disabled list only after enough plug-ins load to make repeated scans costly.
    let mut disabled_ids = None;
    for f in &l.found {
        match &f.plugin {
            Ok(p) => {
                let s = l.record.settings(&f.id);
                loaded.push(InstalledNow {
                    id: p.id.clone(),
                    name: name_of(p).to_string(),
                    version: p.version,
                    author: p.author.clone(),
                    description: p.description_in(lang::current().tag()).to_string(),
                    keywords: s.keywords.clone().unwrap_or_else(|| p.keywords.clone()),
                    custom_keywords: s.keywords.is_some(),
                    enabled: l.disabled.as_ref().map(|d| {
                        if d.len() < 64 || loaded.len() < 32 {
                            return !d.contains(&f.id);
                        }
                        let ids = disabled_ids.get_or_insert_with(|| d.iter().collect::<HashSet<_>>());
                        !ids.contains(&f.id)
                    }),
                    background: p.background,
                    may_stay: p.may_stay,
                    stays: l.record.in_background(p, f.mark.as_deref()),
                    settings: p.settings,
                    in_row: (p.gauges || p.strip).then(|| l.record.in_input_row(&f.id, f.mark.as_deref())),
                    // Asked of the window when a page is shown ([`current`]).
                    running: false,
                    memory: None,
                    // Without the settings that cannot be told, and the line says that nothing runs.
                    hand_made: l.record_known && !f.from_store(&l.record),
                    may_run: !l.record_known || f.may_run(&l.record),
                    place: f.place.clone().unwrap_or_default(),
                    app: p.app.clone(),
                    asks: f.removal.is_some(),
                    update: ft_plugin_store::catalog::update_for(p, index).cloned(),
                });
            }
            Err(why) => broken.push(BrokenNow { id: f.id.clone(), why: why.clone(), outdated: f.outdated, asks: f.removal.is_some(), entry: index.iter().find(|e| e.id == f.id).cloned() }),
        }
    }
    (loaded, broken)
}

fn now_of(l: &Live) -> PluginsNow {
    let offline = if l.releases.is_none() {
        Some(text::DEV_BUILD.to_string())
    } else if l.key.is_none() {
        Some(text::NO_KEY.to_string())
    } else {
        None
    };
    let index = index_now(l.job == Some(Job::Index), &l.index, &l.index_failed, auto::now());
    let busy = match &l.job {
        Some(Job::Index) => Some(text::LOADING.to_string()),
        Some(Job::Install { id, name }) => Some(l.together.place(id).map_or_else(|| text::downloading(name), |(at, of)| text::downloading_of(name, at, of))),
        None => None,
    };
    let step = match (&l.job, &busy) {
        (Some(Job::Install { id, .. }), Some(line)) => Some(GettingNow { id: id.clone(), line: line.clone(), waits: false, part: None }),
        _ => None,
    };
    let getting = step.into_iter().chain(l.together.waiting()).chain(l.getting_now()).collect();
    let mut alerts = Vec::new();
    if !l.record_known {
        alerts.push(text::RECORD_UNKNOWN.to_string());
    } else if l.record_unsaved {
        alerts.push(text::RECORD_NOT_SAVED.to_string());
    }
    if l.disabled.is_none() && l.found.iter().any(|f| f.plugin.is_ok()) {
        alerts.push(text::STATE_UNKNOWN.to_string());
    }
    let (installed, broken) = installed_now(l);
    PluginsNow {
        shot: super::shot::launcher::status(),
        store_allowed: l.record.store_allowed,
        offline,
        index,
        installed,
        broken,
        together: together::updates(l).len(),
        wanted: l.wanted.now.iter().chain(&l.wanted.ids).cloned().collect(),
        busy,
        getting,
        leaving: l.farewell.as_ref().map(farewell::Farewell::now),
        alerts,
        outcomes: l.outcomes.clone(),
        handed: l.handed.now(),
        // Asked of the window, as what runs ([`current`]).
        own: None,
        icons: HashMap::new(),
        pictures: l.pictures.have.clone(),
        program: super::update::version(),
    }
}

/// The pages: the values as they stand; `None` before [`start`].
pub(super) fn current() -> Option<PluginsNow> {
    let mut now = with_live(|l| now_of(l))?;
    let (running, icons, own) = super::with(|a| {
        let p = &a.plugins;
        // One that runs only for the page that shows its settings is not said to run.
        (p.running().into_iter().filter(|(id, _)| !p.runs_for_own(id)).collect::<Vec<_>>(), p.icons(), p.own_now())
    })
    .unwrap_or_default();
    (now.icons, now.own) = (icons, own);
    for p in &mut now.installed {
        if let Some((_, memory)) = running.iter().find(|(id, _)| *id == p.id) {
            (p.running, p.memory) = (true, *memory);
        }
    }
    Some(now)
}

/// The updates 立即更新 in the input window's bar brings in, by id: those of 全部更新, while a step can begin. Asked for with
/// every frame, also with one drawn while the state is in use: that one does without.
pub(super) fn offered() -> Vec<(String, Version)> {
    LIVE.with(|l| {
        let l = l.try_borrow().ok()?;
        let l = l.as_ref().filter(|l| !l.wanted.busy() && may_connect(l).is_ok())?;
        Some(together::updates(l).into_iter().map(|e| (e.id.clone(), e.version)).collect())
    })
    .unwrap_or_default()
}

/// Whether plug-in `id` is here in this very `version`. While that cannot be read, nothing says it is not.
pub(super) fn has(id: &str, version: &Version) -> bool {
    LIVE.with(|l| l.try_borrow().map_or(true, |l| l.as_ref().is_some_and(|l| l.found.iter().any(|f| f.id == id && f.plugin.as_ref().is_ok_and(|p| p.version == *version)))))
}

/// 全部更新 for these alone.
pub(super) fn update_these(these: &[(String, Version)]) {
    together::start(Some(these));
}

/// Whether a step of the store is under way, or those chosen in the installer are still to come.
pub(super) fn stepping() -> bool {
    LIVE.with(|l| l.try_borrow().is_ok_and(|l| l.as_ref().is_some_and(|l| l.job.is_some() || !l.getting.is_empty() || l.farewell.is_some() || l.wanted.busy())))
}

/// How far 全部更新 is.
pub(super) fn under_way() -> Option<super::renew::Plugins> {
    LIVE.with(|l| l.try_borrow().ok()?.as_ref()?.together.under_way())
}

/// The last step's own words.
pub(super) fn said() -> String {
    with_live(|l| l.said()).unwrap_or_default()
}

/// The pages: one act. The answer is the values after it; a step that goes to the network reports later.
pub(super) fn act(a: PluginsAct) -> PluginsNow {
    match a {
        PluginsAct::Shot(on) => super::shot::launcher::switch(on),
        PluginsAct::Refresh => {
            with_live(|l| l.unsaid(None));
            start_index();
        }
        PluginsAct::Renew => start_index(),
        PluginsAct::Look(of) => look(of),
        PluginsAct::Found(ids) => look_for(ids),
        PluginsAct::New(new) => show_new(new),
        PluginsAct::Open(id, input) => {
            #[cfg(not(test))]
            super::gui::open_plugin(&id, &input);
            #[cfg(test)]
            log(&format!("plugins: {id} asked to open with {} bytes", input.len()));
        }
        PluginsAct::Source(id) => show_source(&id),
        PluginsAct::Install { id, version } => getting::get(&id, version),
        PluginsAct::UpdateAll => together::start(None),
        PluginsAct::Hand(paths) => handed::take(paths),
        PluginsAct::TakeHanded(number) => handed::install(number),
        PluginsAct::DropHanded => drop(with_live(|l| l.handed.drop_it())),
        PluginsAct::Want(id) => {
            with_live(|l| {
                if !l.wanted.busy() {
                    l.unsaid(Some(&id));
                    l.wanted.asked = false;
                }
                l.wanted.add(&id);
            });
            go_on();
        }
        PluginsAct::Remove(id) => farewell::begin(&id, true),
        PluginsAct::AskToLeave(id) => farewell::begin(&id, false),
        PluginsAct::WaitNoLonger(id) => farewell::wait_no_longer(&id),
        PluginsAct::Leave(id, go) => farewell::decide(&id, go),
        PluginsAct::Enable(id, on) => set_enabled(&StdFs, &id, on),
        PluginsAct::Background(id, on) => {
            set_background(&id, on);
        }
        PluginsAct::InRow(id, on) => set_gauges(&id, on),
        PluginsAct::Own { id, again } => {
            super::with(|a| match &id {
                Some(id) => a.plugins.open_own(id, again),
                None => a.plugins.close_own(),
            });
        }
        PluginsAct::Set { id, row, value } => {
            super::with(|a| a.plugins.set_own(&id, &row, value));
        }
        PluginsAct::End(id) => {
            // Such as that it runs and is to be closed first.
            with_live(|l| l.unsaid(Some(&id)));
            #[cfg(not(test))]
            super::gui::end_plugin(&id);
            #[cfg(test)]
            log(&format!("plugins: {id} asked to end"));
        }
        PluginsAct::Allow { id, place } => allow(&id, &place),
        PluginsAct::Keywords(id, keywords) => {
            // Keywords that are the manifest's own are no choice of the person's: they stay the default, and follow
            // the manifest when an update changes it.
            // Bound to the installation on disk: a mark that cannot be read sets nothing, and says to try again. With
            // `plugins.json` unknown nothing is set either, since nothing can be written.
            let result = with_live(|l| {
                if !l.record_known {
                    return Err(text::NOT_SAVED.to_string());
                }
                let manifest_keywords = l.found.iter().find(|f| f.id == id).and_then(|f| f.plugin.as_ref().ok()).map(|p| p.keywords.clone());
                let keywords = keywords.filter(|k| Some(k) != manifest_keywords.as_ref());
                install::set_keywords(&StdFs, &l.plugins_dir, &mut l.record, &id, keywords).map_err(|e| {
                    log(&format!("plugins: keywords of {id} not set: {e:?}"));
                    match e {
                        install::KeywordsFailure::Refused(_) => text::KEYWORDS_REFUSED.to_string(),
                        install::KeywordsFailure::Unknown(_) => text::KEYWORDS_LATER.to_string(),
                        install::KeywordsFailure::Absent => text::NOT_SAVED.to_string(),
                    }
                })
            })
            .unwrap_or_else(|| Err(text::NOT_SAVED.to_string()));
            match result {
                Ok(()) => {
                    with_live(|l| l.unsaid(Some(&id)));
                    log(&format!("plugins: keywords of {id} changed"));
                    save_record();
                    installed_changed();
                }
                Err(line) => {
                    with_live(|l| l.say(line));
                }
            }
        }
    }
    super::write_test_state();
    current().unwrap_or(PluginsNow { shot: super::shot::launcher::status(), store_allowed: true, offline: Some(text::DEV_BUILD.into()), index: IndexNow::NotFetched, installed: Vec::new(), broken: Vec::new(), together: 0, wanted: Vec::new(), busy: None, getting: Vec::new(), leaving: None, alerts: Vec::new(), outcomes: Vec::new(), handed: None, own: None, icons: HashMap::new(), pictures: HashMap::new(), program: super::update::version() })
}

/// The source of the plug-in the index lists under `id`, in the person's browser.
fn show_source(id: &str) {
    if !with_live(|l| l.index.as_ref().is_some_and(|i| i.plugins.iter().any(|e| e.id == id))).unwrap_or(false) {
        return;
    }
    let address = format!("{}/{id}", ft_plugin_store::SOURCE);
    let open = move || {
        let done = crate::centre::open_address("plugins", &address);
        if !matches!(done, ft_actions_core::action::Outcome::Done) {
            log(&format!("plugins: {address} did not open ({done:?})"));
        }
    };
    if let Err(e) = std::thread::Builder::new().name("ft-plugins-source".into()).spawn(open) {
        log(&format!("plugins: the source of {id} did not open ({e})"));
    }
}

/// 允许连接扩展商店 as stored; `None` before [`start`].
fn store_switch_current() -> Option<bool> {
    with_live(|l| l.record.store_allowed)
}

/// 允许连接扩展商店 clicked. The record is written first; a write that fails leaves the switch as it was.
/// Turned off, it stops what is under way, the index or a package: no request after this, and its result dropped.
fn store_switch_apply(on: bool) -> Result<bool, String> {
    let Some(was) = store_switch_current() else { return Err(text::NOT_SAVED.to_string()) };
    with_live(|l| l.record.store_allowed = on);
    if !save_record() {
        with_live(|l| l.record.store_allowed = was);
        return Err(text::NOT_SAVED.to_string());
    }
    log(&format!("plugins: 允许连接扩展商店 {}", if on { "on" } else { "off" }));
    if !on {
        with_live(|l| {
            if l.job.is_some() {
                l.job_stop.store(true, Ordering::SeqCst);
                log("plugins: the step under way stops");
            }
            getting::stop(l);
            l.pictures.stop();
            l.auto.ready.clear();
            l.together.stop();
        });
    }
    changed();
    Ok(on)
}

/// The 常规 page: both switches as stored; `None` before [`start`].
pub(super) fn switches_current() -> Option<StoreSwitches> {
    with_live(|l| StoreSwitches { allowed: l.record.store_allowed, auto_update: l.record.auto_update })
}

/// The 常规 page: one of them clicked.
pub(super) fn switches_apply(asked: StoreSwitches) -> Result<StoreSwitches, String> {
    let not_saved = || text::NOT_SAVED.to_string();
    let now = switches_current().ok_or_else(not_saved)?;
    if asked.allowed != now.allowed {
        store_switch_apply(asked.allowed)?;
    }
    if asked.auto_update != now.auto_update {
        auto::switch(asked.auto_update)?;
    }
    switches_current().ok_or_else(not_saved)
}

/// Test builds only: `plugins\t<switch>\t<index>\t<job>\t<line>` and one `plugin\t<id>\t<version>\t<enabled>\t<keywords>`
/// per installed plug-in, `<enabled>` being `on`, `off` or `unknown` (`plugin\t<id>\t-\tbroken\t` for a folder that
/// does not load).
#[cfg(feature = "desktop-tests")]
pub(super) fn test_lines() -> String {
    let esc = |v: &str| v.replace('\\', "\\\\").replace('\t', "\\t").replace('\n', "\\n").replace('\r', "\\r");
    with_live(|l| {
        let now = now_of(l);
        let index = match &now.index {
            IndexNow::NotFetched => "none".to_string(),
            IndexNow::Fetching => "fetching".to_string(),
            IndexNow::Ready { entries, refresh_failed: None, .. } => format!("ready:{}", entries.len()),
            IndexNow::Ready { entries, refresh_failed: Some(_), .. } => format!("stale:{}", entries.len()),
            IndexNow::Failed(_) => "failed".to_string(),
        };
        let mut out = format!("plugins\t{}\t{index}\t{}\t{}\n", if now.store_allowed { "on" } else { "off" }, if now.busy.is_some() || !now.getting.is_empty() { "busy" } else { "idle" }, esc(&now.line()));
        for p in &now.installed {
            out.push_str(&format!("plugin\t{}\t{}\t{}\t{}\n", p.id, p.version, match p.enabled {
                Some(true) => "on",
                Some(false) => "off",
                None => "unknown",
            }, esc(&p.keywords.join(" "))));
        }
        for b in &now.broken {
            out.push_str(&format!("plugin\t{}\t-\tbroken\t\n", b.id));
        }
        out
    })
    .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use ft_plugin_core::manifest::{self, Manifest};
    use ft_update_win::crypto::KeyPair;
    use std::collections::HashMap;

    pub(super) const R: &str = "http://127.0.0.1:1/r";

    pub(super) fn manifest() -> Manifest {
        Manifest {
            api: ft_plugin_core::API,
            id: "echo".into(),
            name: "Echo".into(),
            version: "0.1.0".into(),
            author: "FinalTools".into(),
            description: "Shows the files you drop on it.".into(),
            keywords: vec!["echo".into()],
            amounts: Vec::new(),
            entry: "echo.exe".into(),
            permissions: Default::default(),
            panel: true,
            background: false,
            may_stay: false,
            large: false,
            lines: false,
            gauges: false,
            strip: false,
            settings: false,
            previews: false,
            answers: None,
            hosted: false,
            icon: None,
            app: None,
            account: None,
            close_first: false,
            memory: None,
            removal: None,
            en: None,
        }
    }

    pub(super) fn package(m: &Manifest) -> Vec<u8> {
        let text = manifest::encode(m);
        // Any program there is: none of these is started.
        let program = std::fs::read(PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join(r"System32\sort.exe")).unwrap();
        ft_plugin_store::zip::write(&[(manifest::FILE, text.as_bytes()), (&m.entry, &program)], true)
    }

    pub(super) fn entry_of(m: &Manifest, bytes: &[u8]) -> index::EntryFile {
        index::EntryFile {
            id: m.id.clone(),
            name: m.name.clone(),
            version: m.version.clone(),
            author: m.author.clone(),
            description: m.description.clone(),
            api: m.api,
            keywords: m.keywords.clone(),
            permissions: Default::default(),
            panel: m.panel,
            background: m.background,
            icon: None,
            app: m.app.clone(),
            en: m.en.clone(),
            page: Default::default(),
            package: index::PackageFile { url: format!("{R}/download/echo-v{}/echo.zip", m.version), size: bytes.len() as u64, sha256: ft_update_core::hex::encode(&ft_update_win::crypto::sha256(bytes).unwrap()) },
        }
    }

    /// A picture at `url`, as the index names it, with its bytes.
    fn image_at(name: &str, bytes: &[u8]) -> Image {
        Image { url: format!("{R}/download/store-index/{name}.png"), size: bytes.len() as u64, sha256: ft_update_core::hex::encode(&ft_update_win::crypto::sha256(bytes).unwrap()) }
    }

    /// An index entry whose page has an icon and these screenshots.
    fn shown_entry(id: &str, icon: &str, shots: &[&str]) -> Entry {
        let shots = shots.iter().map(|s| ft_plugin_store::page::Shot { title: (*s).into(), image: image_at(s, s.as_bytes()) }).collect();
        Entry {
            id: id.into(),
            page: Some(ft_plugin_store::page::Page { icon: Some(image_at(icon, icon.as_bytes())), shots, ..Default::default() }),
            ..index::decode(&index::encode(&index::File { v: 1, generated: 7, plugins: vec![entry_of(&manifest(), b"zip")], ..Default::default() }), R).unwrap().plugins.remove(0)
        }
    }

    #[test]
    fn a_picture_is_taken_only_when_it_is_the_one_the_index_names() {
        let mut png = Vec::new();
        super::panel_tests::image_png(&mut png);
        let image = image_at("icon", &png);
        let served = |status, body: &[u8]| server(HashMap::from([(image.url.clone(), (status, body.to_vec()))]));
        for kind in [StorePicture::Icon, StorePicture::Shot, StorePicture::Small, StorePicture::New(Cut::Beside)] {
            assert!(fetch_picture(&served(200, &png), &image, kind, &Packed::default()).is_ok());
            // Another file of the same size; a shorter and a longer one; an answer that is no file; none at all.
            let mut other = png.clone();
            *other.last_mut().unwrap() ^= 1;
            let longer = [png.as_slice(), &[0]].concat();
            for (status, body) in [(200, other.as_slice()), (200, &png[1..]), (200, &longer), (404, &png)] {
                assert!(fetch_picture(&served(status, body), &image, kind, &Packed::default()).is_err());
            }
            assert!(fetch_picture(&server(HashMap::new()), &image, kind, &Packed::default()).is_err());
            // The file named, but no picture.
            let text = image_at("text", b"not a picture");
            assert!(fetch_picture(&server(HashMap::from([(text.url.clone(), (200, b"not a picture".to_vec()))])), &text, kind, &Packed::default()).is_err());
        }
    }

    /// The plug-in looked at comes first, its screenshots only on its own page; leaving keeps the icons.
    #[test]
    fn the_pictures_wanted_are_those_of_the_page_that_shows() {
        let index = StoreIndex { at: Instant::now(), front: Arc::default(), plugins: vec![shown_entry("a", "ia", &["a1", "a2"]), shown_entry("b", "ib", &["b1"]), shown_entry("c", "ia", &[])].into() };
        let mut p = StorePictures::default();
        let names = |p: &mut StorePictures| p.missing(&index).into_iter().map(|(i, shot)| (i.url.rsplit('/').next().unwrap().trim_end_matches(".png").to_string(), shot)).collect::<Vec<_>>();
        let of = |list: &[(&str, StorePicture)]| list.iter().map(|(n, s)| (n.to_string(), *s)).collect::<Vec<_>>();
        assert_eq!(names(&mut p), [], "no page of the store shows");
        p.looking = Some(None);
        assert_eq!(names(&mut p), of(&[("ia", StorePicture::Icon), ("ib", StorePicture::Icon)]), "each file once");
        p.looking = Some(Some("b".into()));
        assert_eq!(names(&mut p), of(&[("ib", StorePicture::Icon), ("b1", StorePicture::Shot), ("ia", StorePicture::Icon)]));
        let picture = Picture::from_premultiplied_bgra(1, 1, &[255; 4]).unwrap();
        for name in ["ib", "b1", "gone"] {
            p.have.insert(image_at(name, name.as_bytes()).sha256, picture.clone());
        }
        assert_eq!(names(&mut p), of(&[("ia", StorePicture::Icon)]));
        assert_eq!(p.have.len(), 2, "what the index no longer names is let go");
        // What is looked for shows the first screenshot of each, small: none for the one that is here as large as it is.
        p.found = ["b", "a", "c", "gone"].map(String::from).into();
        assert_eq!(names(&mut p), of(&[("ia", StorePicture::Icon), ("a1", StorePicture::Small)]));
        p.have.insert(StorePicture::Small.key(&image_at("a1", b"a1").sha256), picture.clone());
        assert_eq!((names(&mut p), p.have.len()), (of(&[("ia", StorePicture::Icon)]), 3));
        p.looking = Some(Some("a".into()));
        assert_eq!(names(&mut p), of(&[("ia", StorePicture::Icon), ("a1", StorePicture::Shot), ("a2", StorePicture::Shot)]), "its own page shows it large");
        let stop = p.stop.clone();
        p.leave(Some(&index));
        assert!(stop.load(Ordering::SeqCst) && p.looking.is_none() && p.found.is_empty());
        assert_eq!(p.have.keys().collect::<Vec<_>>(), [&image_at("ib", b"ib").sha256]);
        // One that comes in after its round was stopped is dropped; the next round's is kept.
        assert!(!p.take(&stop, "late".into(), Some(picture.clone())) && !p.have.contains_key("late"));
        assert!(p.take(&AtomicBool::new(false), "now".into(), Some(picture)) && p.have.contains_key("now"));
    }

    /// What is new shows other pictures: they go before the rest of the round, those that show no more are let go, and one
    /// that could not be had is not asked for again until a page opens.
    #[test]
    fn the_pictures_of_what_is_new_are_only_those_that_show() {
        let index = StoreIndex { at: Instant::now(), front: Arc::default(), plugins: vec![shown_entry("a", "ia", &[]), shown_entry("b", "ib", &[])].into() };
        let new = |names: &[&str]| names.iter().map(|n| (image_at(n, n.as_bytes()), Cut::Large)).collect::<Vec<_>>();
        let key = |name: &str| Cut::Large.key(&image_at(name, name.as_bytes()).sha256);
        let waiting = |p: &StorePictures| p.round.lock().unwrap().waiting.iter().map(|(i, _)| i.url.rsplit('/').next().unwrap().trim_end_matches(".png").to_string()).collect::<Vec<_>>();
        let picture = || Some(Picture::from_premultiplied_bgra(1, 1, &[255; 4]).unwrap());
        let mut p = StorePictures::default();
        assert_eq!(p.show_new(new(&["n1", "n2"])), 0, "no page has opened yet");
        p.looking = Some(None);
        let first = p.missing(&index);
        assert_eq!(p.begin(first), 4);
        assert_eq!(waiting(&p), ["n1", "n2", "ia", "ib"]);
        let (_, _, stop, _) = next_picture(&p.round).unwrap();
        // While the first is fetched another shows: nothing is asked for twice.
        assert_eq!(p.show_new(new(&["n3", "n1"])), 0, "there are threads enough");
        assert_eq!(waiting(&p), ["n3", "ia", "ib"]);
        assert!(p.take(&stop, key("n1"), picture()) && p.have.contains_key(&key("n1")));
        let (image, ..) = next_picture(&p.round).unwrap();
        assert!(image.url.ends_with("n3.png") && !p.take(&stop, key("n3"), None));
        p.show_new(new(&["n3", "n2"]));
        assert_eq!((waiting(&p), p.have.len()), (vec!["n2".to_string(), "ia".into(), "ib".into()], 0), "the first is let go");
        // One that shows no more by the time it comes is not kept.
        let (image, ..) = next_picture(&p.round).unwrap();
        p.show_new(Vec::new());
        assert!(image.url.ends_with("n2.png") && !p.take(&stop, key("n2"), picture()) && p.have.is_empty());
        assert_eq!(waiting(&p), ["ia", "ib"]);
        p.show_new(new(&["n3"]));
        assert_eq!(waiting(&p), ["ia", "ib"], "it was given up");
        let files = Arc::downgrade(&p.packed);
        p.leave(Some(&index));
        assert_eq!(files.strong_count(), 0, "the files go");
        assert!(p.failed.is_empty() && p.new.is_empty() && p.coming.is_empty());
        // A thread that is still there when the store opens again takes the files of that visit.
        p.looking = Some(None);
        p.show_new(new(&["n1"]));
        let again = p.missing(&index);
        p.begin(again);
        let (.., packed) = next_picture(&p.round).unwrap();
        assert!(Arc::ptr_eq(&packed, &p.packed));
    }

    /// A picture of what is new that came before is made again from its file, without a request.
    #[test]
    fn a_picture_of_what_is_new_is_fetched_once() {
        let mut png = Vec::new();
        super::panel_tests::image_png(&mut png);
        let image = image_at("cover", &png);
        let packed = Packed::default();
        let served = server(HashMap::from([(image.url.clone(), (200, png.clone()))]));
        assert!(fetch_picture(&served, &image, StorePicture::New(Cut::Large), &packed).is_ok());
        let none = server(HashMap::new());
        for cut in [Cut::Large, Cut::Small, Cut::Beside] {
            assert!(fetch_picture(&none, &image, StorePicture::New(cut), &packed).is_ok());
        }
        assert!(fetch_picture(&none, &image, StorePicture::Shot, &packed).is_err(), "others are not kept so");
        let other = Image { size: image.size + 1, ..image };
        assert!(fetch_picture(&none, &other, StorePicture::New(Cut::Small), &packed).is_err(), "the size the index gives counts then too");
    }

    /// Wanted in two cuts at once it is asked for once; one that could not be had is asked for again.
    #[test]
    fn a_picture_wanted_twice_at_once_is_fetched_once() {
        let mut png = Vec::new();
        super::panel_tests::image_png(&mut png);
        let image = image_at("cover", &png);
        let (packed, asked) = (Packed::default(), std::sync::atomic::AtomicUsize::new(0));
        assert!(fetch_picture(&server(HashMap::new()), &image, StorePicture::New(Cut::Large), &packed).is_err());
        let slow = |_: &str, _: usize| {
            asked.fetch_add(1, Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(200));
            Ok(Response { status: 200, body: png.clone() })
        };
        std::thread::scope(|s| {
            for cut in [Cut::Large, Cut::Small, Cut::Beside] {
                let (slow, image, packed) = (&slow, &image, &packed);
                s.spawn(move || assert!(fetch_picture(slow, image, StorePicture::New(cut), packed).is_ok()));
            }
        });
        assert_eq!(asked.load(Ordering::SeqCst), 1);
    }

    /// A thread that has its picture holds nothing the others wait for, and a stopped round hands out no more.
    #[test]
    fn the_threads_take_their_pictures_side_by_side() {
        let mut p = StorePictures::default();
        p.begin(VecDeque::from([(image_at("a", b"a"), StorePicture::Icon), (image_at("b", b"b"), StorePicture::Shot)]));
        while let Some((_, kind, stop, _)) = next_picture(&p.round) {
            assert!(p.round.try_lock().is_ok(), "free while this one is fetched");
            stop.store(kind == StorePicture::Icon, Ordering::SeqCst);
        }
        assert_eq!(p.round.lock().unwrap().waiting.len(), 1);
    }

    /// Page after page while the first answers are still waited for: no thread is added past the limit, and those there
    /// are go on with the page that shows.
    #[test]
    fn the_threads_for_pictures_stay_as_few_however_often_the_page_changes() {
        let some = |of: &str, n: usize| (0..n).map(|i| (image_at(&format!("{of}{i}"), of.as_bytes()), StorePicture::Icon)).collect::<VecDeque<_>>();
        let mut p = StorePictures::default();
        assert_eq!(p.begin(some("a", 1)), 1);
        let (_, _, first, _) = next_picture(&p.round).unwrap();
        p.stop();
        assert_eq!(p.begin(some("b", 1)), 1, "the one still there may be held up for long");
        p.stop();
        assert_eq!(p.begin(some("b", 9)), 2, "two are still there");
        for _ in 0..5 {
            p.stop();
            assert_eq!(p.begin(some("c", 9)), 0);
        }
        assert!(first.load(Ordering::SeqCst), "its own round is over");
        let (image, _, stop, _) = next_picture(&p.round).unwrap();
        assert!(image.url.ends_with("c0.png") && !stop.load(Ordering::SeqCst), "{}", image.url);
        // Each ends once: with the round stopped, or with nothing left.
        p.stop();
        for _ in 0..PICTURE_THREADS {
            assert!(next_picture(&p.round).is_none());
        }
        assert_eq!((p.begin(some("d", 2)), p.begin(VecDeque::new())), (2, 0));
        assert!(next_picture(&p.round).is_none() && next_picture(&p.round).is_none());
        assert_eq!(p.begin(some("e", 9)), PICTURE_THREADS);
    }

    /// A server in memory: addresses to (status, body).
    fn server(files: HashMap<String, (u32, Vec<u8>)>) -> impl Fn(&str, usize) -> Result<Response, FetchError> {
        move |url, limit| match files.get(url) {
            Some((200, body)) if body.len() > limit => Err(FetchError::TooLarge),
            Some((status, body)) => Ok(Response { status: *status, body: if *status == 200 { body.clone() } else { Vec::new() } }),
            None => Ok(Response { status: 404, body: Vec::new() }),
        }
    }

    pub(super) fn signed(pair: &KeyPair, index_text: &str) -> HashMap<String, (u32, Vec<u8>)> {
        let hash = ft_update_win::crypto::sha256(index_text.as_bytes()).unwrap();
        let sig = pair.sign(&hash).unwrap();
        let mut files = HashMap::new();
        files.insert(index::index_url(R), (200, index_text.as_bytes().to_vec()));
        files.insert(index::signature_url(R), (200, index::encode_signature(&sig).into_bytes()));
        files
    }

    #[test]
    fn the_index_is_taken_only_signed_by_the_key_and_well_formed() {
        let pair = KeyPair::generate().unwrap();
        let key = pair.public().unwrap();
        let m = manifest();
        let bytes = package(&m);
        let text = index::encode(&index::File { v: 1, generated: 7, plugins: vec![entry_of(&m, &bytes)], ..Default::default() });
        let files = signed(&pair, &text);
        let got = fetch_index(&server(files.clone()), R, &key).unwrap();
        assert_eq!(got.plugins.len(), 1);
        assert_eq!(got.plugins[0].id, "echo");
        // Another key.
        let other = KeyPair::generate().unwrap().public().unwrap();
        assert!(matches!(fetch_index(&server(files.clone()), R, &other), Err(FetchFailure::Unverifiable(_))));
        // The index changed by a byte under the signature.
        let mut tampered = files.clone();
        tampered.get_mut(&index::index_url(R)).unwrap().1 = text.replace("\"generated\": 7", "\"generated\": 8").into_bytes();
        assert!(matches!(fetch_index(&server(tampered), R, &key), Err(FetchFailure::Unverifiable(_))));
        // A signature file that is not one.
        let mut bad_sig = files.clone();
        bad_sig.get_mut(&index::signature_url(R)).unwrap().1 = b"not base64!".to_vec();
        assert!(matches!(fetch_index(&server(bad_sig), R, &key), Err(FetchFailure::Unverifiable(_))));
        // No signature file; no index.
        let mut no_sig = files.clone();
        no_sig.remove(&index::signature_url(R));
        assert_eq!(fetch_index(&server(no_sig), R, &key), Err(FetchFailure::Http(404)));
        assert_eq!(fetch_index(&server(HashMap::new()), R, &key), Err(FetchFailure::Http(404)));
        // A signed index whose shape is off (a package address outside the repository).
        let off = text.replace(R, "https://evil.example/r");
        assert!(matches!(fetch_index(&server(signed(&pair, &off)), R, &key), Err(FetchFailure::Unverifiable(_))));
        // The network.
        let down = |_: &str, _: usize| Err(FetchError::Send("no network".into()));
        assert!(matches!(fetch_index(&down, R, &key), Err(FetchFailure::Unreachable(_))));
        let status = |_: &str, _: usize| Ok(Response { status: 503, body: Vec::new() });
        assert_eq!(fetch_index(&status, R, &key), Err(FetchFailure::Http(503)));
        let huge = |_: &str, _: usize| Err(FetchError::TooLarge);
        assert!(matches!(fetch_index(&huge, R, &key), Err(FetchFailure::Unverifiable(_))));
    }

    #[test]
    fn a_stop_while_the_index_is_fetched_sends_no_request_for_the_signature() {
        let pair = KeyPair::generate().unwrap();
        let key = pair.public().unwrap();
        let m = manifest();
        let text = index::encode(&index::File { v: 1, generated: 7, plugins: vec![entry_of(&m, &package(&m))], ..Default::default() });
        let files = signed(&pair, &text);
        let serve = server(files);
        // The getter as the real one behaves: a stopped step's request is refused before it is sent. The pages are
        // left while the index is coming.
        let stop = AtomicBool::new(false);
        let sent = std::cell::RefCell::new(Vec::<String>::new());
        let get = |url: &str, limit: usize| {
            if stop.load(Ordering::SeqCst) {
                return Err(FetchError::Cancelled);
            }
            sent.borrow_mut().push(url.to_string());
            stop.store(true, Ordering::SeqCst);
            serve(url, limit)
        };
        assert_eq!(fetch_index(&get, R, &key), Err(FetchFailure::Cancelled));
        assert_eq!(*sent.borrow(), [index::index_url(R)], "the signature was never asked for");
        // A redirect off GitHub is a list not believed.
        let off = |_: &str, _: usize| Err(FetchError::Redirect("https://evil.example/x".into()));
        assert!(matches!(fetch_index(&off, R, &key), Err(FetchFailure::Unverifiable(_))));
        let off = |_: &str, _: usize| Err(FetchError::Redirect("https://evil.example/x".into()));
        assert_eq!(fetch_package(&off, &index::decode(&text, R).unwrap().plugins[0]), Err(text::DOWNLOAD_FAILED.to_string()));
    }

    #[test]
    fn a_failed_refresh_keeps_the_list_in_hand_and_says_so() {
        let start = Instant::now();
        let at = |secs| start + Duration::from_secs(secs);
        let pair = KeyPair::generate().unwrap();
        let m = manifest();
        let text = index::encode(&index::File { v: 1, generated: 7, plugins: vec![entry_of(&m, &package(&m))], ..Default::default() });
        let mut got = fetch_index(&server(signed(&pair, &text)), R, &pair.public().unwrap()).unwrap();
        let (mut index, mut failed) = (None, None);
        assert_eq!(index_now(false, &index, &failed, at(100)), IndexNow::NotFetched);
        // The first fetch fails: nothing in hand, the failure shown alone.
        take_index(&mut index, &mut failed, Err(FetchFailure::Unreachable("down".into())), at(100));
        assert_eq!(index_now(false, &index, &failed, at(100)), IndexNow::Failed(text::UNREACHABLE.into()));
        // One succeeds.
        take_index(&mut index, &mut failed, Ok(got.clone()), at(100));
        let entries = index.as_ref().unwrap().plugins.clone();
        assert_eq!(entries.as_slice(), got.plugins.as_slice());
        assert!(matches!(index_now(false, &index, &failed, at(130)), IndexNow::Ready { entries: held, age_secs: 30, refresh_failed: None, .. } if Arc::ptr_eq(&held, &entries)));
        // A refresh fails: the list stays, with the failure beside it; it is not a plain Ready.
        take_index(&mut index, &mut failed, Err(FetchFailure::Http(503)), at(200));
        let stale = index_now(false, &index, &failed, at(200));
        assert_eq!(stale, IndexNow::Ready { entries: entries.clone(), front: Arc::default(), age_secs: 100, refresh_failed: Some(text::http(503)) });
        assert!(matches!(&stale, IndexNow::Ready { entries: held, .. } if Arc::ptr_eq(held, &entries)));
        // A stopped fetch changes nothing; a fetch under way shows as such.
        take_index(&mut index, &mut failed, Err(FetchFailure::Cancelled), at(300));
        assert_eq!(index_now(false, &index, &failed, at(200)), stale);
        assert_eq!(index_now(true, &index, &failed, at(200)), IndexNow::Fetching);
        // The next good fetch clears the failure and replaces even a listing with the same name and version.
        got.plugins[0].description.push_str(" Updated.");
        take_index(&mut index, &mut failed, Ok(got.clone()), at(400));
        assert_eq!(index_now(false, &index, &failed, at(400)), IndexNow::Ready { entries: got.plugins.into(), front: Arc::default(), age_secs: 0, refresh_failed: None });
        assert_eq!(entries[0].description, m.description);
    }

    #[test]
    fn a_redirect_is_followed_to_githubs_hosts_or_the_stores_own_server_only() {
        let github = ft_plugin_store::RELEASES;
        assert!(may_follow("https://objects.githubusercontent.com/a?b", github));
        assert!(may_follow("https://release-assets.githubusercontent.com/a", github));
        assert!(may_follow("https://github.com/finalseries/FinalTools-plugins/releases/download/t/f.zip", github));
        assert!(!may_follow("https://evil.example/a", github));
        assert!(!may_follow("http://github.com/a", github));
        assert!(!may_follow("https://github.com.evil.example/a", github));
        // A test build's loopback server: its own origin, and nothing else on loopback.
        let local = "http://127.0.0.1:4567/r";
        assert!(may_follow("http://127.0.0.1:4567/r/download/t/f.zip", local));
        assert!(may_follow("http://127.0.0.1:4567/other", local));
        assert!(!may_follow("http://127.0.0.1:4568/r", local));
        assert!(!may_follow("http://127.0.0.1:45670/r", local));
        assert!(!may_follow("https://evil.example/a", local));
        assert!(!may_follow("https://127.0.0.1:4567/r", local), "another scheme");
        assert!(!may_follow("http://user@127.0.0.1:4567/r", local), "what the parser refuses");
        assert!(!may_follow("http://127.0.0.1:4567/r#f", local), "what the parser refuses");
    }

    /// The app's state as `start` makes it, over a temporary folder, pointed at `releases`, with `index` in hand.
    fn live_at(dir: &Path, releases: &str, index: Index) -> Live {
        let _ = std::fs::remove_dir_all(dir);
        std::fs::create_dir_all(dir).unwrap();
        Live {
            releases: Some(releases.to_string()),
            user_agent: "FinalTools/0.0.0".into(),
            key: Some([0; 64]),
            plugins_dir: install::folder(dir),
            record_file: dir.join(record::FILE),
            record: Record::default(),
            record_known: true,
            record_unsaved: false,
            found: Vec::new(),
            disabled: Some(Vec::new()),
            index: Some(StoreIndex::new(index, Instant::now())),
            index_failed: None,
            job: None,
            outcomes: Vec::new(),
            getting: Vec::new(),
            getters: Vec::new(),
            hwnd: 0,
            mailbox: Arc::new(Mutex::new(Vec::new())),
            worker: None,
            job_stop: Arc::new(AtomicBool::new(false)),
            cancel: Arc::new(AtomicBool::new(false)),
            wanted: Wanted::default(),
            pictures: StorePictures::default(),
            auto: auto::Unasked::default(),
            together: together::Together::default(),
            farewell: None,
            handed: handed::Handed::default(),
        }
    }

    #[test]
    fn installed_rows_follow_the_current_disabled_list_even_when_many_are_off() {
        let dir = std::env::temp_dir().join(format!("ft-plugins-enabled-{}", std::process::id()));
        let mut live = live_at(&dir, R, Index::default());
        std::fs::remove_dir(&dir).unwrap();
        for i in 0..160 {
            let id = format!("plug-{i}");
            let plugin = if i % 7 == 0 { Err("broken".into()) } else { Ok(panel_tests::plugin(&id, &["edit"])) };
            live.found.push(Found { id, plugin, removal: None, outdated: false, outdated_version: None, mark: None, kept: None, place: None });
        }
        let disabled = |start| (start..160).step_by(2).map(|i| format!("plug-{i}")).collect::<Vec<_>>();
        for ids in [Some(disabled(0)), Some(disabled(1)), Some(vec!["plug-159".into()]), None, Some(Vec::new())] {
            live.disabled = ids;
            let (loaded, broken) = installed_now(&live);
            assert_eq!(broken.len(), 23);
            let expected = live.found.iter().filter(|f| f.plugin.is_ok()).map(|f| (&f.id, live.disabled.as_ref().map(|d| !d.contains(&f.id))));
            assert!(loaded.iter().map(|p| (&p.id, p.enabled)).eq(expected));
        }
    }

    /// Until the step's thread delivered, then its result applied.
    pub(super) fn wait_and_drain() {
        let until = Instant::now() + Duration::from_secs(20);
        while with_live(|l| l.mailbox.lock().unwrap().iter().all(|a| matches!(a, Arrived::Part))).unwrap() {
            assert!(Instant::now() < until, "the step never came back");
            std::thread::sleep(Duration::from_millis(10));
        }
        drain();
        if let Some(h) = with_live(|l| l.worker.take()).flatten() {
            h.join().unwrap();
        }
    }

    /// 允许连接扩展商店 turned off while a package is coming (the server holds its answer until the switch is off):
    /// no request after it, nothing installed, the line says the download stopped. The same download with the switch
    /// left on installs. And a step whose result came whole before the stop is dropped all the same, a package or the
    /// index.
    #[test]
    fn turning_the_switch_off_stops_a_package_download_and_installs_nothing() {
        use std::io::{Read, Write};
        use std::sync::mpsc;
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let releases = format!("http://127.0.0.1:{}/r", listener.local_addr().unwrap().port());
        let m = manifest();
        let bytes = package(&m);
        let mut e = entry_of(&m, &bytes);
        e.package.url = e.package.url.replace(R, &releases);
        let index = index::decode(&index::encode(&index::File { v: 1, generated: 0, plugins: vec![e], ..Default::default() }), &releases).unwrap();
        let version = index.plugins[0].version;
        // The server: each request logged and announced, its answer held until the test says go.
        let (asked_tx, asked_rx) = mpsc::channel::<String>();
        let (go_tx, go_rx) = mpsc::channel::<()>();
        let body = bytes.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                let mut buf = [0u8; 4096];
                let n = stream.read(&mut buf).unwrap_or(0);
                let path = String::from_utf8_lossy(&buf[..n]).split_whitespace().nth(1).unwrap_or("/").to_string();
                let _ = asked_tx.send(path);
                if go_rx.recv().is_err() {
                    return;
                }
                let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(&body);
            }
        });
        let dir = std::env::temp_dir().join(format!("ft-plugins-switch-{}", std::process::id()));
        let target = install::plugin_dir(&install::folder(&dir), "echo");

        // The switch left on: the package comes and is installed.
        LIVE.with(|l| *l.borrow_mut() = Some(live_at(&dir, &releases, index.clone())));
        go_tx.send(()).unwrap();
        act(PluginsAct::Install { id: "echo".into(), version });
        assert!(asked_rx.recv_timeout(Duration::from_secs(20)).unwrap().ends_with("/echo.zip"));
        wait_and_drain();
        assert!(target.join("plugin.json").exists(), "{:?}", with_live(|l| l.said()));

        // Turned off while the answer is held: the step stops, and nothing more is asked.
        LIVE.with(|l| *l.borrow_mut() = Some(live_at(&dir, &releases, index.clone())));
        act(PluginsAct::Install { id: "echo".into(), version });
        assert!(asked_rx.recv_timeout(Duration::from_secs(20)).unwrap().ends_with("/echo.zip"));
        assert_eq!(store_switch_apply(false), Ok(false));
        go_tx.send(()).unwrap();
        wait_and_drain();
        assert!(!target.exists(), "nothing installed");
        assert_eq!(with_live(|l| (l.is_getting("echo"), l.said(), l.record.store_allowed)).unwrap(), (false, text::DOWNLOAD_STOPPED.to_string(), false));
        assert_eq!(asked_rx.recv_timeout(Duration::from_millis(300)), Err(mpsc::RecvTimeoutError::Timeout), "no request after the stop");
        assert_eq!(act(PluginsAct::Install { id: "echo".into(), version }).line(), text::STORE_OFF, "and none started while off");

        // A package that came whole before the switch was turned off: dropped all the same.
        let whole = package::read(&bytes).unwrap();
        LIVE.with(|l| *l.borrow_mut() = Some(live_at(&dir, &releases, index.clone())));
        with_live(|l| l.job = Some(Job::Install { id: "echo".into(), name: "Echo".into() }));
        assert_eq!(store_switch_apply(false), Ok(false));
        with_live(|l| l.mailbox.lock().unwrap().push(Arrived::Package("echo".into(), Ok(Box::new(whole)))));
        drain();
        assert!(!target.exists());
        assert_eq!(with_live(|l| l.said()).unwrap(), text::DOWNLOAD_STOPPED);
        // The index likewise: the list in hand stays as it was.
        let mut empty = index.clone();
        empty.plugins.clear();
        LIVE.with(|l| *l.borrow_mut() = Some(live_at(&dir, &releases, index.clone())));
        with_live(|l| l.job = Some(Job::Index));
        assert_eq!(store_switch_apply(false), Ok(false));
        with_live(|l| l.mailbox.lock().unwrap().push(Arrived::Index(Ok(empty))));
        drain();
        assert_eq!(with_live(|l| (l.job.clone(), l.index.as_ref().map(|i| i.plugins.len()))).unwrap(), (None, Some(1)));

        LIVE.with(|l| *l.borrow_mut() = None);
        drop(go_tx);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The installer's plug-ins: the index is fetched and the one it lists installed, with no page open and none able to
    /// stop it; the one it does not list is said and kept for the next start. One wanted from 快速设置 says nothing.
    #[test]
    fn plugins_chosen_in_the_installer_are_fetched_at_the_start() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let releases = format!("http://127.0.0.1:{}/r", listener.local_addr().unwrap().port());
        let bytes = package(&manifest());
        let mut e = entry_of(&manifest(), &bytes);
        e.package.url = e.package.url.replace(R, &releases);
        let zip = e.package.url.clone();
        let pair = KeyPair::generate().unwrap();
        let mut files: HashMap<String, (u32, Vec<u8>)> =
            signed(&pair, &index::encode(&index::File { v: 1, generated: 0, plugins: vec![e], ..Default::default() })).into_iter().map(|(url, answer)| (url.replace(R, &releases), answer)).collect();
        files.insert(zip, (200, bytes));
        let origin = releases.strip_suffix("/r").unwrap().to_string();
        let port = listener.local_addr().unwrap().port();
        let over = Arc::new(AtomicBool::new(false));
        let stop = over.clone();
        let server = std::thread::spawn(move || {
            for stream in listener.incoming() {
                if stop.load(Ordering::SeqCst) {
                    return;
                }
                let Ok(mut stream) = stream else { continue };
                let mut buf = [0u8; 4096];
                let n = stream.read(&mut buf).unwrap_or(0);
                let path = String::from_utf8_lossy(&buf[..n]).split_whitespace().nth(1).unwrap_or("/").to_string();
                let (status, body) = files.get(&format!("{origin}{path}")).cloned().unwrap_or((404, Vec::new()));
                let _ = stream.write_all(format!("HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).as_bytes());
                let _ = stream.write_all(&body);
            }
        });
        let dir = std::env::temp_dir().join(format!("ft-plugins-setup-{}", std::process::id()));
        let none = index::decode(&index::encode(&index::File { v: 1, generated: 0, plugins: vec![], ..Default::default() }), &releases).unwrap();
        let begin = |choices: &str| {
            let mut live = live_at(&dir, &releases, none.clone());
            (live.index, live.key) = (None, pair.public());
            LIVE.with(|l| *l.borrow_mut() = Some(live));
            SAID.with(|s| s.borrow_mut().clear());
            std::fs::write(dir.join(super::super::setup::FILE), choices).unwrap();
        };
        let has = || install::plugin_dir(&install::folder(&dir), "echo").join("plugin.json").exists();

        begin("plugin\techo\nplugin\tghost\n");
        take_setup(&dir, true);
        assert_eq!(current().unwrap().wanted, ["echo", "ghost"]);
        leave();
        wait_and_drain();
        assert_eq!(with_live(|l| l.wanted.now.clone()).unwrap(), ["echo"]);
        wait_and_drain();
        assert!(has() && current().unwrap().wanted.is_empty());
        let said = SAID.with(|s| s.borrow().clone());
        assert!(said.len() == 1 && said[0].contains("「echo」") && said[0].contains("「ghost」") && said[0].contains(text::NOT_LISTED.s()), "{said:?}");
        assert_eq!(super::super::setup::plugins(&dir), ["ghost"]);

        // The store switched off: nothing is asked, and the choice waits, however many starts that lasts.
        let kept = "plugin\techo\nplugin\tghost\nstarts\t4\n";
        begin(kept);
        for _ in 0..5 {
            with_live(|l| l.record.store_allowed = false);
            take_setup(&dir, true);
            assert!(with_live(|l| l.job.is_none() && !l.wanted.busy()).unwrap());
        }
        assert_eq!(std::fs::read_to_string(dir.join(super::super::setup::FILE)).unwrap(), kept);
        assert!(SAID.with(|s| s.borrow().is_empty()));

        // Each is said with its own reason: a list is at hand and the package cannot be had, the other is not in it.
        let _ = std::fs::remove_dir_all(install::plugin_dir(&install::folder(&dir), "echo"));
        begin("plugin\techo\nplugin\tghost\nplugin\twraith\n");
        with_live(|l| {
            let mut e = entry_of(&manifest(), b"another package");
            e.package.url = e.package.url.replace(R, &releases);
            l.index = Some(StoreIndex::new(index::decode(&index::encode(&index::File { v: 1, generated: 0, plugins: vec![e], ..Default::default() }), &releases).unwrap(), Instant::now()));
            l.wanted.asked = true;
        });
        take_setup(&dir, true);
        wait_and_drain();
        let said = SAID.with(|s| s.borrow().clone());
        let not_listed = format!("扩展「ghost」「wraith」还没有装上：{}", text::NOT_LISTED);
        assert!(said.len() == 1 && said[0].starts_with("扩展「echo」还没有装上：") && said[0].contains(&not_listed), "{said:?}");
        assert_eq!(said[0].matches(text::NOT_LISTED.s()).count(), 1);

        // 文件预览 is tried at the next start without a word, beside another one that is said.
        begin("plugin\tpreview\n");
        take_setup(&dir, true);
        wait_and_drain();
        assert!(SAID.with(|s| s.borrow().is_empty()) && with_live(|l| !l.wanted.busy()).unwrap());
        assert_eq!(super::super::setup::plugins(&dir), ["preview"]);
        begin("plugin\tghost\nplugin\tpreview\n");
        take_setup(&dir, true);
        wait_and_drain();
        let said = SAID.with(|s| s.borrow().clone());
        assert!(said.len() == 1 && said[0].contains("「ghost」") && !said[0].contains("预览"), "{said:?}");
        assert_eq!(super::super::setup::plugins(&dir), ["ghost", "preview"]);
        // It came another way: the choice is done with.
        let mut own = manifest();
        own.id = "preview".into();
        install_package(&package::read(&package(&own)).unwrap(), "文件预览");
        assert!(install::plugin_dir(&install::folder(&dir), "preview").exists());
        assert_eq!(super::super::setup::plugins(&dir), ["ghost"]);

        // From the page.
        begin("");
        act(PluginsAct::Want("echo".into()));
        act(PluginsAct::Want("echo".into()));
        wait_and_drain();
        wait_and_drain();
        assert!(has() && with_live(|l| !l.wanted.busy() && l.job.is_none()).unwrap());
        assert!(SAID.with(|s| s.borrow().is_empty()));
        LIVE.with(|l| *l.borrow_mut() = None);
        over.store(true, Ordering::SeqCst);
        let _ = std::net::TcpStream::connect(("127.0.0.1", port));
        server.join().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 停用 and 启用 are `plugins/disabled.txt`, one id a line, the file the plug-in panel reads: written whole, read
    /// back for the pages; a write that fails says so and changes nothing; 移除 takes the id off.
    #[test]
    fn enabling_and_disabling_write_the_list_the_panel_reads() {
        let dir = std::env::temp_dir().join(format!("ft-plugins-disabled-{}", std::process::id()));
        let index = index::decode(&index::encode(&index::File { v: 1, generated: 0, plugins: vec![], ..Default::default() }), R).unwrap();
        LIVE.with(|l| *l.borrow_mut() = Some(live_at(&dir, R, index)));
        let plugins_dir = install::folder(&dir);
        let list = plugins_dir.join(install::DISABLED);
        let placed = with_live(|l| install::install_recorded(&StdFs, &l.plugins_dir, &mut l.record, &package::read(&package(&manifest())).unwrap(), "1")).unwrap();
        assert!(placed.is_ok());
        rescan();
        let shown = || act(PluginsAct::Refresh).installed.iter().map(|p| (p.id.clone(), p.enabled.unwrap())).collect::<Vec<_>>();
        with_live(|l| l.record.store_allowed = false);
        assert_eq!(shown(), [("echo".to_string(), true)]);
        act(PluginsAct::Enable("echo".into(), false));
        assert_eq!(std::fs::read_to_string(&list).unwrap(), "echo\n");
        assert_eq!(shown(), [("echo".to_string(), false)]);
        assert!(!plugins_dir.join("disabled.txt.tmp").exists());
        assert!(!std::fs::read_to_string(dir.join(record::FILE)).unwrap_or_default().contains("enabled"), "plugins.json holds no enabled bit");
        act(PluginsAct::Enable("echo".into(), true));
        assert_eq!(std::fs::read_to_string(&list).unwrap(), "");
        assert_eq!(shown(), [("echo".to_string(), true)]);
        // An id that is not installed: nothing written.
        act(PluginsAct::Enable("unit".into(), false));
        assert_eq!(std::fs::read_to_string(&list).unwrap(), "");
        // A write that fails (the temporary file's name taken by a folder): said, and nothing changes.
        std::fs::create_dir_all(plugins_dir.join("disabled.txt.tmp")).unwrap();
        assert_eq!(act(PluginsAct::Enable("echo".into(), false)).line(), text::NOT_SAVED);
        assert_eq!((std::fs::read_to_string(&list).unwrap(), shown()), (String::new(), vec![("echo".to_string(), true)]));
        std::fs::remove_dir(plugins_dir.join("disabled.txt.tmp")).unwrap();
        // 移除 takes it off the list.
        act(PluginsAct::Enable("echo".into(), false));
        std::fs::write(&list, "echo\r\nother\r\n").unwrap();
        rescan();
        act(PluginsAct::Remove("echo".into()));
        assert_eq!(std::fs::read_to_string(&list).unwrap(), "other\n");
        assert!(shown().is_empty());
        LIVE.with(|l| *l.borrow_mut() = None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Review round 3: what cannot be read is unknown, never "not there". A list of plug-ins turned off that cannot
    /// be read keeps what was read before, or shows 状态未知 (never on) and turns nothing on or off; `plugins.json`
    /// that cannot be read is never written over, and the store stays off.
    #[test]
    fn a_list_or_a_record_that_cannot_be_read_is_unknown_and_never_written_over() {
        let dir = std::env::temp_dir().join(format!("ft-plugins-unknown-{}", std::process::id()));
        let index = index::decode(&index::encode(&index::File { v: 1, generated: 0, plugins: vec![], ..Default::default() }), R).unwrap();
        LIVE.with(|l| *l.borrow_mut() = Some(live_at(&dir, R, index)));
        let plugins_dir = install::folder(&dir);
        let list = plugins_dir.join(install::DISABLED);
        with_live(|l| install::install_recorded(&StdFs, &l.plugins_dir, &mut l.record, &package::read(&package(&manifest())).unwrap(), "1")).unwrap().unwrap();
        with_live(|l| l.record.store_allowed = false);
        std::fs::write(&list, "echo\n").unwrap();
        rescan();
        let shown = || act(PluginsAct::Refresh).installed.iter().map(|p| p.enabled).collect::<Vec<_>>();
        assert_eq!(shown(), [Some(false)]);
        // The list cannot be read now (a folder in its place): what was read before stays.
        std::fs::remove_file(&list).unwrap();
        std::fs::create_dir_all(&list).unwrap();
        rescan();
        assert_eq!(shown(), [Some(false)], "the last list read");
        // Nothing read yet: 状态未知, said on the line; 启用 writes nothing.
        with_live(|l| l.disabled = None);
        rescan();
        let now = act(PluginsAct::Refresh);
        assert_eq!(now.installed[0].enabled, None);
        assert!(now.line().contains(text::STATE_UNKNOWN.s()), "{:?}", now.line());
        assert_eq!(act(PluginsAct::Enable("echo".into(), true)).line(), format!("{} {}", text::STATE_UNKNOWN, text::NOT_SAVED));
        assert!(list.is_dir());
        std::fs::remove_dir(&list).unwrap();
        rescan();
        assert_eq!(shown(), [Some(true)], "no list: nothing is off");
        // `plugins.json` that cannot be read (a folder in its place): unknown, the store off, never written over.
        let file = dir.join(record::FILE);
        std::fs::create_dir_all(&file).unwrap();
        let (r, known) = read_record(&file);
        assert!(!known && !r.store_allowed && r.plugins.is_empty());
        with_live(|l| (l.record, l.record_known) = (r, known));
        assert!(!save_record());
        assert!(file.is_dir(), "nothing written over it");
        assert_eq!(store_switch_apply(true), Err(text::NOT_SAVED.to_string()));
        assert_eq!(store_switch_current(), Some(false));
        assert!(act(PluginsAct::Refresh).line().starts_with(text::RECORD_UNKNOWN.s()));
        std::fs::remove_dir(&file).unwrap();
        // None is the defaults, known.
        assert_eq!(read_record(&file), (Record::default(), true));
        LIVE.with(|l| *l.borrow_mut() = None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Review round 4, item 1: a `plugins.json` that is there and cannot be understood (not JSON, a format this build
    /// does not know) is unknown, as one that cannot be read: a start over a plug-in whose settings it would make
    /// leaves the file byte for byte, the store stays off, no save writes over it, and the page says so.
    #[test]
    fn a_record_that_cannot_be_understood_is_kept_byte_for_byte() {
        // Round 5: a byte that is not UTF-8 inside a keyword of an entry that names no installation; decoded with the
        // byte replaced it would be a known record, and the start would complete the entry and write over the file.
        let not_utf8: &[u8] = b"{\"v\":1,\"data\":{\"store_allowed\":false,\"plugins\":{\"echo\":{\"keywords\":[\"a\xffb\"]}}}}";
        let cases: [&[u8]; 4] = [b"{", b"{\"v\":99,\"data\":{\"store_allowed\":false,\"plugins\":{}}}", b"[1, 2]", not_utf8];
        for (n, bad) in cases.into_iter().enumerate() {
            let shown = String::from_utf8_lossy(bad);
            let dir = std::env::temp_dir().join(format!("ft-plugins-bad-record-{}-{n}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            let plugins_dir = install::folder(&dir);
            // A plug-in whose install was never written to `plugins.json`: a healthy start would record it.
            install::install(&StdFs, &plugins_dir, &package::read(&package(&manifest())).unwrap(), "1").unwrap();
            let file = dir.join(record::FILE);
            std::fs::write(&file, bad).unwrap();
            start("0.0.0", true, &dir, true, HWND::default());
            assert_eq!(std::fs::read(&file).unwrap(), bad, "{shown}: byte for byte after the start");
            assert_eq!(store_switch_current(), Some(false), "{shown}: the store stays off");
            let now = act(PluginsAct::Keywords("echo".into(), Some(vec!["mine".into()])));
            assert!(now.line().starts_with(text::RECORD_UNKNOWN.s()), "{shown}: {:?}", now.line());
            assert_eq!(now.installed[0].keywords, manifest().keywords, "{shown}: nothing set");
            assert_eq!(store_switch_apply(true), Err(text::NOT_SAVED.to_string()));
            act(PluginsAct::Enable("echo".into(), false));
            assert_eq!(std::fs::read(&file).unwrap(), bad, "{shown}: byte for byte after the saves");
            LIVE.with(|l| *l.borrow_mut() = None);
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    /// Review round 4, item 2, in the app: keywords are saved bound to the installation on disk; while its mark
    /// cannot be read nothing is set and the page says to try again. The suggestion: what 停用 wrote is what the page
    /// shows, even when the list cannot be read again right after.
    #[test]
    fn keywords_are_bound_to_the_mark_and_a_written_list_is_shown() {
        let dir = std::env::temp_dir().join(format!("ft-plugins-keywords-{}", std::process::id()));
        let index = index::decode(&index::encode(&index::File { v: 1, generated: 0, plugins: vec![], ..Default::default() }), R).unwrap();
        LIVE.with(|l| *l.borrow_mut() = Some(live_at(&dir, R, index)));
        let plugins_dir = install::folder(&dir);
        let placed = install::install(&StdFs, &plugins_dir, &package::read(&package(&manifest())).unwrap(), "1").unwrap();
        rescan();
        with_live(|l| l.record.store_allowed = false);
        // The mark cannot be read (a folder in its place): nothing set, try again later.
        std::fs::remove_file(placed.target.join(install::MARK)).unwrap();
        std::fs::create_dir_all(placed.target.join(install::MARK)).unwrap();
        let now = act(PluginsAct::Keywords("echo".into(), Some(vec!["mine".into()])));
        assert_eq!(now.line(), text::KEYWORDS_LATER);
        assert!(with_live(|l| l.record.plugins.is_empty()).unwrap());
        std::fs::remove_dir(placed.target.join(install::MARK)).unwrap();
        std::fs::write(placed.target.join(install::MARK), "1").unwrap();
        let now = act(PluginsAct::Keywords("echo".into(), Some(vec!["mine".into()])));
        assert_eq!((now.line().as_str(), now.installed[0].keywords.clone()), ("", vec!["mine".to_string()]));
        let stored = record::decode(&std::fs::read_to_string(dir.join(record::FILE)).unwrap()).unwrap();
        assert_eq!(stored.plugins.get("echo").and_then(|s| s.install.as_deref()), Some("1"), "bound to the folder's mark");
        // 停用 written, then the list cannot be read again (a folder in its place): the page shows what was written.
        let list = plugins_dir.join(install::DISABLED);
        let now = act(PluginsAct::Enable("echo".into(), false));
        assert_eq!(now.installed[0].enabled, Some(false));
        std::fs::remove_file(&list).unwrap();
        std::fs::create_dir_all(&list).unwrap();
        rescan();
        assert_eq!(current().unwrap().installed[0].enabled, Some(false));
        LIVE.with(|l| *l.borrow_mut() = None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The real disk, except that `plugins/disabled.txt` cannot be read once it has been written over.
    struct ListUnreadableAfterWrite(std::cell::Cell<bool>);

    impl Fs for ListUnreadableAfterWrite {
        fn exists(&self, p: &Path) -> std::io::Result<bool> {
            StdFs.exists(p)
        }
        fn create_dir_all(&self, p: &Path) -> std::io::Result<()> {
            StdFs.create_dir_all(p)
        }
        fn write(&self, p: &Path, data: &[u8]) -> std::io::Result<()> {
            StdFs.write(p, data)
        }
        fn rename(&self, from: &Path, to: &Path) -> std::io::Result<()> {
            StdFs.rename(from, to)
        }
        fn replace(&self, from: &Path, to: &Path) -> std::io::Result<()> {
            let r = StdFs.replace(from, to);
            if r.is_ok() && to.file_name().is_some_and(|n| n == install::DISABLED) {
                self.0.set(true);
            }
            r
        }
        fn remove_dir_all(&self, p: &Path) -> std::io::Result<()> {
            StdFs.remove_dir_all(p)
        }
        fn read(&self, p: &Path, max: usize) -> std::io::Result<Vec<u8>> {
            if self.0.get() && p.file_name().is_some_and(|n| n == install::DISABLED) {
                return Err(std::io::Error::other("refused"));
            }
            StdFs.read(p, max)
        }
        fn dir_names(&self, p: &Path) -> std::io::Result<Vec<String>> {
            StdFs.dir_names(p)
        }
        fn place(&self, p: &Path) -> std::io::Result<String> {
            StdFs.place(p)
        }
    }

    /// The suggestion of round 5: 停用 written, and the very first read of the list after it fails. The page shows
    /// the plug-in off, from the list as written, not on from the list read before.
    #[test]
    fn a_list_written_shows_even_when_the_first_read_after_it_fails() {
        let dir = std::env::temp_dir().join(format!("ft-plugins-first-reread-{}", std::process::id()));
        let index = index::decode(&index::encode(&index::File { v: 1, generated: 0, plugins: vec![], ..Default::default() }), R).unwrap();
        LIVE.with(|l| *l.borrow_mut() = Some(live_at(&dir, R, index)));
        install::install(&StdFs, &install::folder(&dir), &package::read(&package(&manifest())).unwrap(), "1").unwrap();
        rescan();
        assert_eq!(current().unwrap().installed[0].enabled, Some(true));
        let fs = ListUnreadableAfterWrite(std::cell::Cell::new(false));
        set_enabled(&fs, "echo", false);
        assert!(fs.0.get() && fs.read(&install::folder(&dir).join(install::DISABLED), usize::MAX).is_err(), "written, and the reread refused");
        assert_eq!(current().unwrap().installed[0].enabled, Some(false), "off, as written");
        assert_eq!(std::fs::read_to_string(install::folder(&dir).join(install::DISABLED)).unwrap(), "echo\n");
        LIVE.with(|l| *l.borrow_mut() = None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 安装 for an id the list in hand does not have says so; it never comes to nothing.
    #[test]
    fn an_install_of_what_the_list_does_not_have_says_so() {
        let dir = std::env::temp_dir().join(format!("ft-plugins-unlisted-{}", std::process::id()));
        let index = index::decode(&index::encode(&index::File { v: 1, generated: 0, plugins: vec![], ..Default::default() }), R).unwrap();
        LIVE.with(|l| *l.borrow_mut() = Some(live_at(&dir, R, index)));
        with_live(|l| l.record.store_allowed = true);
        assert_eq!(act(PluginsAct::Install { id: "echo".into(), version: Version::parse("0.1.0").unwrap() }).line(), text::NOT_LISTED);
        with_live(|l| l.index = None);
        assert_eq!(act(PluginsAct::Install { id: "echo".into(), version: Version::parse("0.1.0").unwrap() }).line(), text::NOT_LISTED);
        LIVE.with(|l| *l.borrow_mut() = None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_package_is_taken_only_whole_hashed_and_matching_its_entry() {
        let m = manifest();
        let bytes = package(&m);
        let e = entry_of(&m, &bytes);
        let text = index::encode(&index::File { v: 1, generated: 0, plugins: vec![e.clone()], ..Default::default() });
        let entry = index::decode(&text, R).unwrap().plugins.remove(0);
        let mut files = HashMap::new();
        files.insert(e.package.url.clone(), (200, bytes.clone()));
        let p = fetch_package(&server(files.clone()), &entry).unwrap();
        assert_eq!(p.plugin.id, "echo");
        // A byte changed: the hash fails.
        let mut changed = files.clone();
        changed.get_mut(&e.package.url).unwrap().1[10] ^= 1;
        assert_eq!(fetch_package(&server(changed), &entry), Err(text::HASH_FAILED.to_string()));
        // A longer body is refused by the limit, a shorter one by the size.
        let mut longer = files.clone();
        longer.get_mut(&e.package.url).unwrap().1.push(0);
        assert_eq!(fetch_package(&server(longer), &entry), Err(text::HASH_FAILED.to_string()));
        let mut shorter = files.clone();
        shorter.get_mut(&e.package.url).unwrap().1.pop();
        assert_eq!(fetch_package(&server(shorter), &entry), Err(text::HASH_FAILED.to_string()));
        // Gone, or the network down.
        assert!(fetch_package(&server(HashMap::new()), &entry).unwrap_err().contains("404"));
        let down = |_: &str, _: usize| Err(FetchError::Send("no network".into()));
        assert_eq!(fetch_package(&down, &entry), Err(text::DOWNLOAD_FAILED.to_string()));
        // The right hash of a package whose manifest differs from the entry: refused by field.
        let other = Manifest { name: "Echo 2".into(), ..manifest() };
        let other_bytes = package(&other);
        let mut e2 = entry_of(&other, &other_bytes);
        e2.name = "Echo".into();
        let text = index::encode(&index::File { v: 1, generated: 0, plugins: vec![e2.clone()], ..Default::default() });
        let entry2 = index::decode(&text, R).unwrap().plugins.remove(0);
        let mut files2 = HashMap::new();
        files2.insert(e2.package.url.clone(), (200, other_bytes));
        assert!(fetch_package(&server(files2), &entry2).unwrap_err().contains("name"));
    }
}
