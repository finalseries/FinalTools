//! Plug-ins in the input window (08-plugins, pull request 2): the plug-in rows a typed keyword brings up, the open
//! plug-in's panel, and the messages between the panel and the plug-in.
//!
//! What runs a plug-in is behind [`Runtime`]: the WebAssembly host once it is wired in, the mock of the test builds
//! until then ([`mock`]), nothing in a release build before that. This module knows the protocol, not the engine:
//! it sends [`ToPlugin`] messages, acts on the [`FromPlugin`] ones that come back (a tree to draw, a picture, a
//! notice, a file to read, a close), hands the panel's events on, and numbers the files dropped on the panel.
//!
//! **Rows.** While no panel is open, the first word typed is compared with every plug-in's keywords: a keyword it
//! begins puts the plug-in's row at the top of the result area, the exact ones first; a keyword it equals selects the
//! first row, so Enter opens the panel (and what follows the word on the line goes to the plug-in as its first
//! input). At most [`MAX_ROWS`] show, and the session gives them its lines ([`rows_shown`]). The rows and the
//! session's picks make one column for the arrow keys ([`move_selection`]).
//!
//! **Panel.** While a panel is open the input box is the plug-in's (the chip shows the plug-in's name, every change
//! of the text is sent as `Input`), the session is left as it was, and Esc or Backspace on an empty box closes the
//! panel; the window's hide closes it too. A plug-in whose message fails the protocol's check is stopped and its
//! panel closed, as the design says. The panel's events are checked against the tree on screen before they are
//! handed on ([`event_fits`]).
//!
//! **Thread.** Files are read and pictures decoded on the plug-ins' own thread, within limits per panel; the window's
//! thread takes the results when the thread wakes it ([`Plugins::poll`]).
//!
//! Plug-ins PR 3: the store, wired into the app. The formats and the file steps are `ft_plugin_store`'s; this module
//! keeps the state (the index last fetched, the installed plug-ins, `plugins.json`), runs the network steps on a
//! short-lived thread through the update module's WinHTTP and CNG adapters, and answers the two pages' hooks and the
//! 常规 page's switch. After the update, the second code of the launcher that reaches a network, and it reaches the
//! plug-in repository's releases alone ([`ft_plugin_store::RELEASES`]; a test build may be pointed at a loopback
//! server of the test's own).
//!
//! When it connects: only when the store page is opened, 刷新 or 检查插件更新 is pressed, or 安装 or 更新 is pressed, and
//! only while 允许连接插件商店 is on. A development build (03's gate, as the update module places it) and a build
//! without the public key never connect and say so. Nothing is fetched on a clock. Leaving the 插件 pages stops an
//! index fetch under way; turning 允许连接插件商店 off stops any step under way, the index or a package. Either way no
//! request (and no further hop of a redirect) is sent after the stop, and what the step brought is dropped: nothing
//! is installed from a download stopped by the switch. Every request goes through
//! [`http::get_guarded`]: a redirect is followed only to GitHub's hosts over `https` ([`index::may_redirect_to`]),
//! at most [`index::MAX_REDIRECTS`] of them, each hop checked before it is requested.
//!
//! What is believed: an index whose signature verifies with the release key over the bytes as served, and a
//! package whose size and SHA-256 are the index's and whose manifest says what the index said. Anything else is
//! refused with a line on the page and nothing on disk.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use ft_plugin_core::url;
use ft_plugin_core::version::Version;
use ft_plugin_store::index::{self, Entry, Index};
use ft_plugin_store::install::{self, Found, Fs, Removed, StdFs};
use ft_plugin_store::package::{self, Package};
use ft_plugin_store::record::{self, Record};
use ft_plugin_store::text;
use ft_update_core::key::PUBLIC_KEY;
use ft_update_core::policy::{self, Place};
use ft_update_win::http::{self, FetchError, Response};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

use crate::centre as settings;
use crate::centre::plugins::{BrokenNow, IndexNow, InstalledNow, PluginsAct, PluginsNow};
use crate::util::log;

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::atomic::AtomicU64;
use std::sync::mpsc;

use ft_plugin_core::manifest::Plugin;
use ft_plugin_core::protocol::{FileId, FileOutcome, FromPlugin, HttpOutcome, PictureId, RequestId, ToPlugin, WriteOutcome};
use ft_plugin_core::ui::{self as pui, DroppedFile, Kind, Node, Tree};
use ft_plugin_core::wire::MAX_PAYLOAD;
use ft_plugin_core::API;
use ft_ui::input_window::{Line as SceneLine, Marked};
use ft_ui::picture::Picture;
use ft_ui::plugin_panel::{self, Notice, PanelEvent, PanelScene};

#[cfg(any(test, feature = "desktop-tests"))]
pub mod mock;

/// What runs the plug-ins. The host crate implements it over its WebAssembly engine; the mock implements it in Rust.
pub trait Runtime {
    /// The installed plug-ins, in the order their rows show.
    fn plugins(&self) -> &[Plugin];
    /// The icon's encoded bytes (PNG) for the plug-in with this id, if it has one.
    fn icon(&self, id: &str) -> Option<Vec<u8>>;
    /// A fresh instance of the plug-in with this id, or none when it cannot be loaded.
    fn open(&mut self, id: &str) -> Option<Box<dyn Instance>>;
}

/// One running plug-in.
pub trait Instance {
    /// Handles one message with its frame's payload, and returns the plug-in's messages in order, each with its
    /// payload (empty where none belongs).
    fn handle(&mut self, message: ToPlugin, payload: &[u8]) -> Vec<(FromPlugin, Vec<u8>)>;
}

/// No plug-ins: the release build until the host crate is wired in.
#[cfg(not(feature = "desktop-tests"))]
pub struct NoPlugins;

#[cfg(not(feature = "desktop-tests"))]
impl Runtime for NoPlugins {
    fn plugins(&self) -> &[Plugin] {
        &[]
    }

    fn icon(&self, _: &str) -> Option<Vec<u8>> {
        None
    }

    fn open(&mut self, _: &str) -> Option<Box<dyn Instance>> {
        None
    }
}

/// A dropped picture file larger than this is not decoded for a `picture` component (it can still be read by the
/// plug-in).
const MAX_PICTURE_FILE: u64 = 64 << 20;
/// Messages a plug-in may send in answer to one of ours, counting the answers to its requests, before it is stopped
/// for never ending.
const MAX_ROUND: usize = 256;
/// The second line of a plug-in's row, before the keyword.
const ROW_PREFIX: &str = "插件 · ";
/// The most plug-in rows the result area shows above the session's lines.
pub const MAX_ROWS: usize = 3;
/// The bytes of files being read for the open plug-in at once: a read that would go past it is answered `failed`
/// at once instead of waiting. One file as large as a frame's payload may be on its way.
const MAX_READING: u64 = MAX_PAYLOAD as u64;
/// Reads on their way at once, whatever their sizes.
const MAX_READS: usize = 16;
/// The bytes the open plug-in's pictures may hold, decoded or being decoded (a picture being decoded counts as the
/// largest a decode gives, plus the encoded bytes it waits with). A picture the plug-in sends past it is not
/// shown; a dropped file past it waits until pictures go.
const MAX_PICTURE_BYTES: u64 = 64 << 20;
/// Dropped files being decoded at once; the others the tree shows wait for these.
const MAX_DECODING: usize = 4;
/// What a picture being decoded counts for until it is done: the largest a decode gives.
const DECODE_RESERVE: u64 = (ft_ui::picture::MAX_SIDE as u64) * (ft_ui::picture::MAX_SIDE as u64) * 4;

/// A plug-in's row for the typed text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Match {
    /// Into [`Runtime::plugins`].
    pub index: usize,
    /// The keyword the typed word begins.
    pub keyword: String,
    /// The typed word is the whole keyword.
    pub exact: bool,
    /// The characters of the keyword the typed word covers.
    pub marks: Vec<u32>,
}

/// The first word of the text and what follows it.
fn split_word(text: &str) -> (&str, &str) {
    let text = text.trim_start();
    let end = text.find(char::is_whitespace).unwrap_or(text.len());
    (&text[..end], text[end..].trim_start())
}

/// The plug-ins whose keyword the first typed word begins, one row each: the plug-ins with a keyword the word equals
/// first, then the others, each group in the plug-ins' order; an exact keyword is preferred among a plug-in's own.
/// Case does not count. Nothing for an empty text.
pub fn matches(plugins: &[Plugin], text: &str) -> Vec<Match> {
    let (word, _) = split_word(text);
    if word.is_empty() {
        return Vec::new();
    }
    let word: Vec<char> = word.chars().flat_map(char::to_lowercase).collect();
    let mut found: Vec<Match> = plugins
        .iter()
        .enumerate()
        .filter_map(|(index, p)| {
            let mut best: Option<Match> = None;
            for keyword in &p.keywords {
                let lower: Vec<char> = keyword.chars().flat_map(char::to_lowercase).collect();
                if lower.len() < word.len() || lower[..word.len()] != word[..] {
                    continue;
                }
                let m = Match { index, keyword: keyword.clone(), exact: lower.len() == word.len(), marks: (0..word.len() as u32).collect() };
                if best.as_ref().is_none_or(|b| !b.exact && m.exact) {
                    best = Some(m);
                }
            }
            best
        })
        .collect();
    // A stable sort: the exact ones first, the plug-ins' order kept inside each group.
    found.sort_by_key(|m| !m.exact);
    found
}

/// How many plug-in rows show above the session's lines when `found` match and the placement has `max_lines`: at
/// most [`MAX_ROWS`], and always a line left for the session's own.
pub fn rows_shown(found: usize, max_lines: usize) -> usize {
    found.min(MAX_ROWS).min(max_lines.saturating_sub(1))
}

/// What the typed text gives the plug-in as its first input when its row is opened: what follows the keyword.
pub fn rest_of(text: &str) -> String {
    split_word(text).1.to_string()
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

/// Whether a component's event still fits the tree on screen: the component is there, of the kind that tells such
/// an event, enabled, and the row and the row button it names are its own. An event queued behind a tree that
/// changed is not handed on when it no longer fits.
pub fn event_fits(tree: &Tree, event: &pui::Event) -> bool {
    match event {
        pui::Event::Clicked { id } => matches!(tree.find(id).map(|n| &n.kind), Some(Kind::Button { enabled: true, .. })),
        pui::Event::Changed { id, .. } | pui::Event::Submitted { id, .. } => matches!(tree.find(id).map(|n| &n.kind), Some(Kind::TextField { .. })),
        pui::Event::RowClicked { list, row } => list_row(tree, list, row).is_some(),
        pui::Event::RowButton { list, row, button } => list_row(tree, list, row).is_some_and(|r| r.buttons.iter().any(|b| &b.id == button)),
        // Drops are numbered by the host and checked when they come in ([`Plugins::panel_event`]).
        pui::Event::Dropped { id, .. } => matches!(tree.find(id).map(|n| &n.kind), Some(Kind::DropZone { .. })),
    }
}

fn list_row<'a>(tree: &'a Tree, list: &str, row: &str) -> Option<&'a pui::ListRow> {
    match tree.find(list).map(|n| &n.kind) {
        Some(Kind::List { rows }) => rows.iter().find(|r| r.id == row),
        _ => None,
    }
}

/// The files of a drop a zone of the tree on screen takes, each with its size: the zone must still be there; folders
/// and paths that are gone are left out first, then the zone's `accept` and `multiple` are applied again (the tree
/// may have changed since the window filtered them).
fn dropped_files(tree: &Tree, zone: &str, paths: Vec<PathBuf>) -> Vec<(PathBuf, u64)> {
    let Some(Kind::DropZone { accept, multiple, .. }) = tree.find(zone).map(|n| &n.kind) else { return Vec::new() };
    let files: Vec<(PathBuf, u64)> = paths
        .into_iter()
        .filter_map(|p| match std::fs::metadata(&p) {
            Ok(m) if m.is_file() => Some((p, m.len())),
            _ => None,
        })
        .collect();
    let taken = plugin_panel::accepted(&files.iter().map(|(p, _)| p.clone()).collect::<Vec<_>>(), accept, true);
    let mut out: Vec<(PathBuf, u64)> = files.into_iter().filter(|(p, _)| taken.contains(p)).collect();
    if !*multiple {
        out.truncate(1);
    }
    out
}

/// Work for the plug-ins' own thread, so that no file is read and no picture decoded on the window's thread.
enum IoJob {
    /// A file read for the plug-in; `budget` is the size it was dropped with, the most read.
    Read { open: u64, request: RequestId, path: PathBuf, budget: u64 },
    /// A dropped file decoded for the tree's `picture` components and row icons.
    File { open: u64, file: FileId, path: PathBuf },
    /// A picture the plug-in sent, decoded.
    Sent { open: u64, picture: PictureId, bytes: Vec<u8> },
}

impl IoJob {
    fn open(&self) -> u64 {
        match self {
            IoJob::Read { open, .. } | IoJob::File { open, .. } | IoJob::Sent { open, .. } => *open,
        }
    }
}

/// A job done (or skipped because its panel closed), back on the window's thread.
enum Done {
    Read { open: u64, request: RequestId, outcome: FileOutcome, bytes: Vec<u8> },
    File { open: u64, file: FileId, picture: Option<Picture> },
    Sent { open: u64, picture: PictureId, decoded: Option<Picture> },
    Skipped,
}

/// The plug-ins' thread: jobs in, results out, and a wake for the window's thread after each result. It skips the
/// jobs of a panel that closed, and ends when the [`Plugins`] that made it goes.
struct Worker {
    jobs: mpsc::Sender<IoJob>,
    done: mpsc::Receiver<Done>,
}

impl Worker {
    fn spawn(wake: Arc<dyn Fn() + Send + Sync>, seen: Arc<AtomicU64>) -> Option<Worker> {
        let (jobs, rx) = mpsc::channel::<IoJob>();
        let (tx, done) = mpsc::channel::<Done>();
        let spawned = std::thread::Builder::new().name("plugin-io".into()).spawn(move || {
            while let Ok(job) = rx.recv() {
                let out = if job.open() != seen.load(Ordering::Acquire) { Done::Skipped } else { work(job) };
                if tx.send(out).is_err() {
                    return;
                }
                wake();
            }
        });
        match spawned {
            Ok(_) => Some(Worker { jobs, done }),
            Err(e) => {
                log(&format!("plugins: the reading thread could not start ({e})"));
                None
            }
        }
    }
}

/// One job, on the plug-ins' thread.
fn work(job: IoJob) -> Done {
    match job {
        IoJob::Read { open, request, path, budget } => {
            let (outcome, bytes) = read_file(&path, budget);
            Done::Read { open, request, outcome, bytes }
        }
        IoJob::File { open, file, path } => Done::File { open, file, picture: decode_file(&path) },
        IoJob::Sent { open, picture, bytes } => Done::Sent { open, picture, decoded: Picture::from_encoded(&bytes) },
    }
}

/// A file read for the plug-in: no more than `budget` bytes (its size when it was dropped, which the read was
/// counted by). A file that grew past that since is `failed`, one that went is `missing`.
fn read_file(path: &Path, budget: u64) -> (FileOutcome, Vec<u8>) {
    use std::io::Read;
    let file = match std::fs::File::open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return (FileOutcome::Missing, Vec::new()),
        Err(_) => return (FileOutcome::Failed, Vec::new()),
    };
    match file.metadata() {
        Ok(m) if !m.is_file() => return (FileOutcome::Missing, Vec::new()),
        Ok(m) if m.len() > MAX_PAYLOAD as u64 => return (FileOutcome::TooLarge { size: m.len() }, Vec::new()),
        Ok(m) if m.len() > budget => return (FileOutcome::Failed, Vec::new()),
        Ok(_) => {}
        Err(_) => return (FileOutcome::Failed, Vec::new()),
    }
    let mut bytes = Vec::new();
    match file.take(budget.saturating_add(1)).read_to_end(&mut bytes) {
        Ok(_) if bytes.len() as u64 <= budget => (FileOutcome::Data { size: bytes.len() as u64 }, bytes),
        _ => (FileOutcome::Failed, Vec::new()),
    }
}

/// The bytes a decoded picture holds.
fn picture_bytes(p: &Picture) -> u64 {
    let (w, h) = p.size();
    u64::from(w) * u64::from(h) * 4
}

/// The open plug-in.
struct Open {
    /// This panel's number: the jobs it started carry it, and a result for another panel is dropped.
    seq: u64,
    index: usize,
    instance: Box<dyn Instance>,
    tree: Option<Rc<Tree>>,
    /// The files dropped on the panel, by the ids they were given, with their sizes then.
    files: Vec<(FileId, PathBuf, u64)>,
    next_file: u32,
    /// The pictures the plug-in sent, decoded; `fresh` while no tree came since it arrived (a picture may come
    /// before the tree that shows it).
    sent: HashMap<PictureId, (Picture, bool)>,
    /// The pictures the plug-in sent that are being decoded, with what each holds until it is done.
    sending: HashMap<PictureId, u64>,
    /// The dropped files the tree shows as pictures, decoded (`None`: not a picture, or too large).
    decoded: HashMap<FileId, Option<Picture>>,
    /// The dropped files being decoded.
    decoding: Vec<FileId>,
    /// The bytes the pictures hold: decoded ones by their pixels, the ones being decoded by what they wait with.
    picture_bytes: u64,
    /// The reads on their way by request, each with the bytes it was counted by, and their sum.
    reading_by: HashMap<RequestId, u64>,
    reading: u64,
    notice: Option<Notice>,
}

impl Open {
    /// The pictures the tree no longer shows are let go at once; a sent picture that came after the last tree stays
    /// for the tree that will show it.
    fn let_go(&mut self, tree: &Tree) {
        let mut named = Vec::new();
        collect_pictures(&tree.root, &mut |k| named.push(k));
        let mut freed = 0;
        self.decoded.retain(|file, p| {
            let keep = named.contains(&pui::Picture::File { file: *file });
            if !keep {
                freed += p.as_ref().map_or(0, picture_bytes);
            }
            keep
        });
        self.sent.retain(|picture, (p, fresh)| {
            let keep = *fresh || named.contains(&pui::Picture::Sent { picture: *picture });
            if !keep {
                freed += picture_bytes(p);
            }
            *fresh = false;
            keep
        });
        self.picture_bytes = self.picture_bytes.saturating_sub(freed);
    }
}

/// What a step of the plug-in's did to the panel.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Outcome {
    /// The panel closed (the plug-in closed itself, or was stopped).
    pub closed: bool,
}

pub struct Plugins {
    runtime: Box<dyn Runtime>,
    open: Option<Open>,
    /// Among the plug-in rows shown for the typed text, the selected one; `None` while the session's own selection
    /// shows.
    selected: Option<usize>,
    icons: HashMap<String, Option<Picture>>,
    /// Told from the plug-ins' thread after each result, so the window's thread takes it ([`Plugins::poll`]).
    wake: Arc<dyn Fn() + Send + Sync>,
    /// The plug-ins' thread, started with the first job.
    worker: Option<Worker>,
    /// The panel whose jobs are wanted (the open one's `seq`), shared with the thread.
    current: Arc<AtomicU64>,
    seq: u64,
    /// Jobs sent and not come back.
    pending: usize,
}

impl Plugins {
    /// `wake` is called on the plug-ins' thread whenever a result waits for [`Plugins::poll`].
    pub fn new(runtime: Box<dyn Runtime>, wake: Arc<dyn Fn() + Send + Sync>) -> Plugins {
        // The rows' icons, decoded once: a plug-in's icon is a small PNG beside its manifest.
        let icons = runtime.plugins().iter().map(|p| (p.id.clone(), runtime.icon(&p.id).and_then(|bytes| Picture::from_encoded(&bytes)))).collect();
        Plugins { runtime, open: None, selected: None, icons, wake, worker: None, current: Arc::new(AtomicU64::new(0)), seq: 0, pending: 0 }
    }

    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// The open plug-in's manifest.
    pub fn open_plugin(&self) -> Option<&Plugin> {
        self.open.as_ref().and_then(|o| self.runtime.plugins().get(o.index))
    }

    /// The plug-in rows for the typed text while no panel is open.
    pub fn matches(&self, text: &str) -> Vec<Match> {
        if self.open.is_some() {
            return Vec::new();
        }
        matches(self.runtime.plugins(), text)
    }

    /// The selected plug-in row.
    pub fn selected(&self) -> Option<usize> {
        self.selected
    }

    pub fn set_selected(&mut self, selected: Option<usize>) {
        self.selected = selected;
    }

    /// The text of the box is now this, typed or put there by the program: an exact keyword selects its plug-in's
    /// row (the first, as the exact ones come first); anything else leaves the session's selection.
    pub fn text_changed(&mut self, text: &str) {
        self.selected = self.matches(text).first().filter(|m| m.exact).map(|_| 0);
    }

    /// The first `rows` plug-in rows as the window draws them.
    pub fn lines(&self, text: &str, rows: usize) -> Vec<SceneLine> {
        let found = self.matches(text);
        let mut out = Vec::with_capacity(found.len().min(rows));
        for (j, m) in found.into_iter().take(rows).enumerate() {
            let Some(p) = self.runtime.plugins().get(m.index) else { continue };
            let (id, name) = (p.id.clone(), p.name.clone());
            let icon = self.icons.get(&id).cloned().flatten();
            let shift = ROW_PREFIX.chars().count() as u32;
            out.push(SceneLine::Row {
                selected: self.selected == Some(j),
                name: Marked::plain(name),
                second: Some(Marked { text: format!("{ROW_PREFIX}{}", m.keyword), marks: m.marks.iter().map(|k| k + shift).collect() }),
                flag: None,
                icon,
            });
        }
        out
    }

    /// Opens the plug-in of row `row` of the rows for `text`, with what follows the keyword as its first input.
    /// `false` when it could not be opened or closed itself at once.
    pub fn open_row(&mut self, row: usize, text: &str) -> bool {
        let Some(m) = self.matches(text).into_iter().nth(row) else { return false };
        let rest = rest_of(text);
        self.open_index(m.index, &rest)
    }

    fn open_index(&mut self, index: usize, rest: &str) -> bool {
        self.close();
        let Some(plugin) = self.runtime.plugins().get(index) else { return false };
        let id = plugin.id.clone();
        let Some(instance) = self.runtime.open(&id) else {
            log(&format!("plugin {id}: could not be opened"));
            return false;
        };
        log(&format!("plugin {id}: opened"));
        self.seq += 1;
        self.current.store(self.seq, Ordering::Release);
        self.open = Some(Open {
            seq: self.seq,
            index,
            instance,
            tree: None,
            files: Vec::new(),
            next_file: 1,
            sent: HashMap::new(),
            sending: HashMap::new(),
            decoded: HashMap::new(),
            decoding: Vec::new(),
            picture_bytes: 0,
            reading_by: HashMap::new(),
            reading: 0,
            notice: None,
        });
        self.selected = None;
        let mut outcome = self.send(ToPlugin::Open { api: API }, Vec::new());
        if !outcome.closed && !rest.is_empty() {
            outcome = self.send(ToPlugin::Input { text: rest.to_string() }, Vec::new());
        }
        !outcome.closed
    }

    /// The text of the box while the panel is open: the plug-in's input.
    pub fn input(&mut self, text: &str) -> Outcome {
        self.send(ToPlugin::Input { text: text.to_string() }, Vec::new())
    }

    /// What the person did in the panel. Checked against the tree on screen first: an event for a component that
    /// went, changed kind, was disabled, or a drop the zone no longer takes, is dropped here.
    pub fn panel_event(&mut self, event: PanelEvent) -> Outcome {
        let Some(tree) = self.open.as_ref().and_then(|o| o.tree.clone()) else { return Outcome::default() };
        match event {
            PanelEvent::Component(e) => {
                if !event_fits(&tree, &e) {
                    log(&format!("plugin {}: an event no longer fits the panel; not handed on", self.open_plugin().map(|p| p.id.clone()).unwrap_or_default()));
                    return Outcome::default();
                }
                self.send(ToPlugin::Event { event: e }, Vec::new())
            }
            PanelEvent::Dropped { id, paths } => {
                let taken = dropped_files(&tree, &id, paths);
                let Some(open) = self.open.as_mut() else { return Outcome::default() };
                let mut files = Vec::new();
                for (path, size) in taken {
                    let Some(name) = path.file_name().map(|n| n.to_string_lossy().into_owned()) else { continue };
                    let file = FileId(open.next_file);
                    open.next_file += 1;
                    open.files.push((file, path, size));
                    files.push(DroppedFile { file, name, size });
                }
                if files.is_empty() {
                    return Outcome::default();
                }
                log(&format!("plugin {}: {} file(s) dropped on {id}", self.open_plugin().map(|p| p.id.clone()).unwrap_or_default(), files.len()));
                self.send(ToPlugin::Event { event: pui::Event::Dropped { id, files } }, Vec::new())
            }
        }
    }

    /// Closes the panel: the plug-in is told and dropped, and what it held (its pictures, the reads and decodes on
    /// their way) goes with it. Nothing when none is open.
    pub fn close(&mut self) {
        if let Some(mut open) = self.open.take() {
            // The thread skips what is still queued for this panel.
            self.current.store(0, Ordering::Release);
            let id = self.runtime.plugins().get(open.index).map(|p| p.id.clone()).unwrap_or_default();
            let _ = open.instance.handle(ToPlugin::Close, &[]);
            log(&format!("plugin {id}: closed"));
        }
    }

    /// The panel's picture for the window, while one is open and the plug-in has sent its tree.
    pub fn panel_scene(&self) -> Option<PanelScene> {
        let open = self.open.as_ref()?;
        let tree = open.tree.clone()?;
        let mut pictures = Vec::new();
        collect_pictures(&tree.root, &mut |k| {
            let found = match k {
                pui::Picture::Sent { picture } => open.sent.get(&picture).map(|(p, _)| p.clone()),
                pui::Picture::File { file } => open.decoded.get(&file).cloned().flatten(),
            };
            if let Some(p) = found {
                if !pictures.iter().any(|(x, _)| *x == k) {
                    pictures.push((k, p));
                }
            }
        });
        Some(PanelScene { tree, pictures, notice: open.notice.clone() })
    }

    /// The height the open panel asks for under the input row, in logical units.
    pub fn panel_height(&self) -> Option<f32> {
        self.panel_scene().map(|s| plugin_panel::wanted_height(&s))
    }

    /// The results of the plug-ins' thread that came back: each read answered to the plug-in, each picture kept for
    /// the panel. `None` when nothing came back; otherwise what the answers did to the panel.
    pub fn poll(&mut self) -> Option<Outcome> {
        let mut any = false;
        let mut outcome = Outcome::default();
        while let Some(done) = self.worker.as_ref().and_then(|w| w.done.try_recv().ok()) {
            any = true;
            if self.take(done).closed {
                outcome.closed = true;
            }
        }
        any.then_some(outcome)
    }

    /// One result of the plug-ins' thread.
    fn take(&mut self, done: Done) -> Outcome {
        self.pending = self.pending.saturating_sub(1);
        match done {
            Done::Skipped => Outcome::default(),
            Done::Read { open, request, outcome, bytes } => {
                let Some(o) = self.open.as_mut().filter(|o| o.seq == open) else { return Outcome::default() };
                // The read's count comes off now; the bytes go to the plug-in at once and are not kept.
                let counted = o.reading_by.remove(&request).unwrap_or(0);
                o.reading = o.reading.saturating_sub(counted);
                self.send(ToPlugin::File { request, outcome }, bytes)
            }
            Done::File { open, file, picture } => {
                let Some(o) = self.open.as_mut().filter(|o| o.seq == open) else { return Outcome::default() };
                o.decoding.retain(|f| *f != file);
                o.picture_bytes = o.picture_bytes.saturating_sub(DECODE_RESERVE);
                let shown = o.tree.as_ref().is_some_and(|t| {
                    let mut named = false;
                    collect_pictures(&t.root, &mut |k| named |= k == pui::Picture::File { file });
                    named
                });
                // A picture the tree stopped showing while it was decoded is let go at once.
                if shown {
                    o.picture_bytes += picture.as_ref().map_or(0, picture_bytes);
                    o.decoded.insert(file, picture);
                }
                self.want_pictures();
                Outcome::default()
            }
            Done::Sent { open, picture, decoded } => {
                let id = self.open_plugin().map(|p| p.id.clone()).unwrap_or_default();
                let Some(o) = self.open.as_mut().filter(|o| o.seq == open) else { return Outcome::default() };
                let held = o.sending.remove(&picture).unwrap_or(0);
                o.picture_bytes = o.picture_bytes.saturating_sub(held);
                match decoded {
                    Some(p) => {
                        o.picture_bytes += picture_bytes(&p);
                        // Fresh while no tree that shows it has come: the tree on screen may already be that tree.
                        let shown = o.tree.as_ref().is_some_and(|t| {
                            let mut named = false;
                            collect_pictures(&t.root, &mut |k| named |= k == pui::Picture::Sent { picture });
                            named
                        });
                        if let Some((old, _)) = o.sent.insert(picture, (p, !shown)) {
                            o.picture_bytes = o.picture_bytes.saturating_sub(picture_bytes(&old));
                        }
                    }
                    None => log(&format!("plugin {id}: picture {} is not a picture it may send; not shown", picture.0)),
                }
                self.want_pictures();
                Outcome::default()
            }
        }
    }

    /// A job for the plug-ins' thread, which starts with the first. `false` when it could not be handed over.
    fn submit(&mut self, job: IoJob) -> bool {
        if self.worker.is_none() {
            self.worker = Worker::spawn(self.wake.clone(), self.current.clone());
        }
        let Some(w) = self.worker.as_ref() else { return false };
        if w.jobs.send(job).is_err() {
            self.worker = None;
            return false;
        }
        self.pending += 1;
        true
    }

    /// The dropped files the tree shows as pictures and that are not decoded yet: as many as the limits let start
    /// now; the rest wait for those to come back or for pictures to go.
    fn want_pictures(&mut self) {
        let Some(o) = self.open.as_ref() else { return };
        let Some(tree) = o.tree.clone() else { return };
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
            let Some((_, path, size)) = o.files.iter().find(|(f, _, _)| *f == file).cloned() else {
                // Not a file of this panel's: nothing to show.
                o.decoded.insert(file, None);
                continue;
            };
            if size > MAX_PICTURE_FILE {
                o.decoded.insert(file, None);
                continue;
            }
            if o.decoding.len() >= MAX_DECODING || o.picture_bytes + DECODE_RESERVE > MAX_PICTURE_BYTES {
                return;
            }
            o.decoding.push(file);
            o.picture_bytes += DECODE_RESERVE;
            let seq = o.seq;
            if !self.submit(IoJob::File { open: seq, file, path }) {
                if let Some(o) = self.open.as_mut() {
                    o.decoding.retain(|f| *f != file);
                    o.picture_bytes = o.picture_bytes.saturating_sub(DECODE_RESERVE);
                    o.decoded.insert(file, None);
                }
            }
        }
    }

    /// One message to the plug-in, and everything it answers with, acted on in order.
    fn send(&mut self, message: ToPlugin, payload: Vec<u8>) -> Outcome {
        if self.open.is_none() {
            return Outcome::default();
        }
        let mut queue = vec![(message, payload)];
        let mut handled = 0usize;
        while let Some((message, payload)) = queue.pop() {
            let Some(open) = self.open.as_mut() else { return Outcome { closed: true } };
            let replies = open.instance.handle(message, &payload);
            drop(payload);
            for (reply, payload) in replies {
                handled += 1;
                if handled > MAX_ROUND {
                    self.stop("it answered one message with more than the limit");
                    return Outcome { closed: true };
                }
                if let Err(fault) = reply.check(payload.len()) {
                    self.stop(&format!("a message failed the check: {fault:?}"));
                    return Outcome { closed: true };
                }
                if let Some(next) = self.act(reply, payload) {
                    queue.push(next);
                }
                if self.open.is_none() {
                    return Outcome { closed: true };
                }
            }
        }
        Outcome { closed: false }
    }

    /// One message from the plug-in. A request answered at once comes back as the next message to send; a read and
    /// a picture's decoding go to the plug-ins' thread and are answered from [`Plugins::poll`].
    fn act(&mut self, reply: FromPlugin, payload: Vec<u8>) -> Option<(ToPlugin, Vec<u8>)> {
        let plugin = self.open_plugin().cloned();
        let id = plugin.as_ref().map(|p| p.id.clone()).unwrap_or_else(|| "?".into());
        match reply {
            FromPlugin::Ui { tree } => {
                if let Err(fault) = tree.check() {
                    self.stop(&format!("its tree failed the check: {fault:?}"));
                    return None;
                }
                let open = self.open.as_mut()?;
                open.let_go(&tree);
                open.tree = Some(Rc::new(tree));
                // The dropped files the tree shows as pictures are decoded on the plug-ins' thread, once each.
                self.want_pictures();
                None
            }
            FromPlugin::Read { request, file } => {
                let allowed = plugin.as_ref().is_some_and(|p| p.files.read);
                let open = self.open.as_mut()?;
                let seq = open.seq;
                let found = open.files.iter().find(|(f, _, _)| *f == file).map(|(_, p, s)| (p.clone(), *s));
                let refused = match (allowed, found) {
                    (false, _) => FileOutcome::Refused,
                    (true, None) => FileOutcome::Missing,
                    (true, Some((_, size))) if size > MAX_PAYLOAD as u64 => FileOutcome::TooLarge { size },
                    (true, Some(_)) if open.reading_by.contains_key(&request) => {
                        log(&format!("plugin {id}: read request {} is already on its way; answered failed", request.0));
                        FileOutcome::Failed
                    }
                    (true, Some((_, size))) if open.reading_by.len() >= MAX_READS || open.reading + size > MAX_READING => {
                        log(&format!("plugin {id}: a read past the host's limit of reads on their way; answered failed"));
                        FileOutcome::Failed
                    }
                    (true, Some((path, size))) => {
                        open.reading_by.insert(request, size);
                        open.reading += size;
                        if self.submit(IoJob::Read { open: seq, request, path, budget: size }) {
                            return None;
                        }
                        if let Some(open) = self.open.as_mut() {
                            open.reading_by.remove(&request);
                            open.reading = open.reading.saturating_sub(size);
                        }
                        FileOutcome::Failed
                    }
                };
                Some((ToPlugin::File { request, outcome: refused }, Vec::new()))
            }
            // Where a written file goes is the host crate's to settle with the person; until it is wired in, no
            // place is agreed.
            FromPlugin::Write { request, name, .. } => {
                log(&format!("plugin {id}: asked to write {name:?}; no place is agreed in this build"));
                Some((ToPlugin::Written { request, outcome: WriteOutcome::Declined }, Vec::new()))
            }
            // The system's HTTP goes through the host crate too; nothing is sent from here.
            FromPlugin::Http { request, url, .. } => {
                log(&format!("plugin {id}: asked for {url}; no request goes out in this build"));
                Some((ToPlugin::Http { request, outcome: HttpOutcome::Unreachable }, Vec::new()))
            }
            FromPlugin::Picture { picture } => {
                let open = self.open.as_mut()?;
                let held = payload.len() as u64 + DECODE_RESERVE;
                // A picture sent again before the last of that id was decoded: the newer one counts instead.
                let before = open.sending.remove(&picture).unwrap_or(0);
                open.picture_bytes = open.picture_bytes.saturating_sub(before);
                if open.picture_bytes + held > MAX_PICTURE_BYTES {
                    log(&format!("plugin {id}: picture {} is past the host's limit for pictures; not shown", picture.0));
                    return None;
                }
                open.picture_bytes += held;
                open.sending.insert(picture, held);
                let seq = open.seq;
                if !self.submit(IoJob::Sent { open: seq, picture, bytes: payload }) {
                    if let Some(open) = self.open.as_mut() {
                        open.sending.remove(&picture);
                        open.picture_bytes = open.picture_bytes.saturating_sub(held);
                    }
                }
                None
            }
            FromPlugin::Notify { text, level } => {
                self.open.as_mut()?.notice = Some(Notice { text, level });
                None
            }
            FromPlugin::Close => {
                self.close();
                None
            }
        }
    }

    /// A plug-in at fault is stopped: told to close, dropped, its panel gone.
    fn stop(&mut self, why: &str) {
        let id = self.open_plugin().map(|p| p.id.clone()).unwrap_or_default();
        log(&format!("plugin {id}: stopped; {why}"));
        self.close();
    }

    /// Test builds: the open plug-in's id, for the state file.
    #[cfg(feature = "desktop-tests")]
    pub fn open_id(&self) -> Option<String> {
        self.open_plugin().map(|p| p.id.clone())
    }

    /// Unit tests: waits for every job on its way and takes the results, as the window's thread would.
    #[cfg(test)]
    fn settle(&mut self) -> Outcome {
        let mut outcome = Outcome::default();
        while self.pending > 0 {
            let done = self.worker.as_ref().and_then(|w| w.done.recv_timeout(std::time::Duration::from_secs(10)).ok()).expect("a result from the plug-ins' thread");
            if self.take(done).closed {
                outcome.closed = true;
            }
        }
        outcome
    }
}

/// Every picture a tree names: the `picture` components and the list rows' icons.
fn collect_pictures(node: &Node, f: &mut dyn FnMut(pui::Picture)) {
    match &node.kind {
        Kind::Column { children } | Kind::Row { children } => children.iter().for_each(|c| collect_pictures(c, f)),
        Kind::Picture { picture, .. } => f(*picture),
        Kind::List { rows } => rows.iter().filter_map(|r| r.icon).for_each(f),
        _ => {}
    }
}

/// A dropped file as a picture, when it is one and not too large. On the plug-ins' thread.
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
    use ft_plugin_core::manifest::Files;
    use ft_plugin_core::protocol::Level;
    use ft_plugin_core::ui::TextStyle;
    use ft_plugin_core::version::Version;

    /// No wake: the tests take the results themselves ([`Plugins::settle`]).
    fn quiet() -> Arc<dyn Fn() + Send + Sync> {
        Arc::new(|| {})
    }

    fn plugin(id: &str, keywords: &[&str]) -> Plugin {
        Plugin {
            api: API,
            id: id.into(),
            name: id.to_uppercase(),
            version: Version::parse("1.0.0").unwrap(),
            author: "t".into(),
            description: String::new(),
            keywords: keywords.iter().map(|k| k.to_string()).collect(),
            entry: "p.wasm".into(),
            files: Files { read: true, write: false },
            net: vec![],
            icon: None,
        }
    }

    #[test]
    fn the_first_word_finds_the_keywords_it_begins_and_marks_them() {
        let plugins = [plugin("img", &["tinyimg", "img"]), plugin("conv", &["convert", "换算"])];
        assert_eq!(matches(&plugins, ""), []);
        assert_eq!(matches(&plugins, "   "), []);
        let found = matches(&plugins, "Ti");
        assert_eq!(found, [Match { index: 0, keyword: "tinyimg".into(), exact: false, marks: vec![0, 1] }]);
        let found = matches(&plugins, "img a.png");
        assert_eq!(found, [Match { index: 0, keyword: "img".into(), exact: true, marks: vec![0, 1, 2] }], "the exact keyword is preferred");
        assert_eq!(rest_of("img  a.png b.png"), "a.png b.png");
        assert_eq!(rest_of("img"), "");
        let found = matches(&plugins, "换");
        assert_eq!(found, [Match { index: 1, keyword: "换算".into(), exact: false, marks: vec![0] }]);
        assert_eq!(matches(&plugins, "con"), [Match { index: 1, keyword: "convert".into(), exact: false, marks: vec![0, 1, 2] }]);
        assert_eq!(matches(&plugins, "tinyimgx"), [], "longer than the keyword");
        assert_eq!(matches(&plugins, "c").len(), 1);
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
        // Rows alone.
        assert_eq!(move_selection(Arrow::Down, Some(1), 2, 0, None), Move::Select(Some(0)));
        assert_eq!(move_selection(Arrow::Up, Some(0), 2, 0, None), Move::Select(Some(1)));
        assert_eq!(move_selection(Arrow::Up, None, 2, 0, None), Move::Select(Some(1)));
        assert_eq!(move_selection(Arrow::Down, None, 1, 0, None), Move::SessionThen(Some(0)));
        // No rows: the session's.
        assert_eq!(move_selection(Arrow::Down, None, 0, 3, Some(0)), Move::Session);
    }

    /// The mock plug-in through the whole path: opened by its keyword with a first input, its tree drawn, a dropped
    /// file numbered and read back, a notice shown, a row button acted on, and Esc's close told.
    #[test]
    fn the_mock_opens_takes_a_drop_reads_it_and_closes() {
        let mut p = Plugins::new(Box::new(mock::MockRuntime::new()), quiet());
        assert_eq!(p.lines("mo", MAX_ROWS).len(), 1);
        assert_eq!(p.selected(), None, "a prefix selects nothing");
        p.text_changed("mock 你好");
        assert_eq!(p.selected(), Some(0), "the whole keyword selects the row");
        assert!(p.open_row(0, "mock 你好"));
        assert!(p.is_open());
        assert_eq!(p.open_plugin().map(|x| x.id.as_str()), Some(mock::ID));
        let scene = p.panel_scene().expect("a tree");
        assert!(scene.tree.find("input").is_some_and(|n| matches!(&n.kind, Kind::Text { text, .. } if text.contains("你好"))), "{:?}", scene.tree);
        assert!(p.panel_height().unwrap() > 0.0);

        let dir = std::env::temp_dir().join(format!("ft-plugin-mock-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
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
        assert_eq!(scene.notice, Some(Notice { text: format!("读到 {} 字节", bytes.len()), level: Level::Info }), "the mock read the file back through the host");
        assert_eq!(scene.pictures.len(), 1, "the dropped picture is decoded for the preview: {:?}", scene.pictures);

        assert!(p.open.as_ref().unwrap().picture_bytes > 0);
        p.panel_event(PanelEvent::Component(pui::Event::RowButton { list: "files".into(), row: rows[0].id.clone(), button: "remove".into() }));
        let scene = p.panel_scene().unwrap();
        assert!(matches!(scene.tree.find("files").map(|n| &n.kind), Some(Kind::List { rows }) if rows.is_empty()));
        let o = p.open.as_ref().unwrap();
        assert!(o.decoded.is_empty() && o.picture_bytes == 0, "the removed file's picture is let go at once");

        p.panel_event(PanelEvent::Component(pui::Event::Clicked { id: "picture".into() }));
        p.settle();
        let scene = p.panel_scene().unwrap();
        assert!(scene.pictures.iter().any(|(k, _)| *k == pui::Picture::Sent { picture: PictureId(1) }), "the picture the mock sent is decoded");

        let out = p.panel_event(PanelEvent::Component(pui::Event::Clicked { id: "close".into() }));
        assert!(out.closed && !p.is_open(), "the plug-in closed itself");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A plug-in whose message fails the check is stopped and its panel is gone.
    #[test]
    fn a_fault_stops_the_plugin() {
        struct Bad;
        impl Instance for Bad {
            fn handle(&mut self, message: ToPlugin, _: &[u8]) -> Vec<(FromPlugin, Vec<u8>)> {
                match message {
                    ToPlugin::Open { .. } => vec![(FromPlugin::Ui { tree: Tree { root: Node { id: "r".into(), kind: Kind::Divider } } }, Vec::new())],
                    ToPlugin::Input { .. } => vec![(FromPlugin::Notify { text: "x".into(), level: Level::Info }, b"payload where none belongs".to_vec())],
                    _ => Vec::new(),
                }
            }
        }
        struct One(Vec<Plugin>);
        impl Runtime for One {
            fn plugins(&self) -> &[Plugin] {
                &self.0
            }
            fn icon(&self, _: &str) -> Option<Vec<u8>> {
                None
            }
            fn open(&mut self, _: &str) -> Option<Box<dyn Instance>> {
                Some(Box::new(Bad))
            }
        }
        let mut p = Plugins::new(Box::new(One(vec![plugin("bad", &["bad"])])), quiet());
        assert!(p.open_row(0, "bad"));
        assert!(p.panel_scene().is_some());
        assert_eq!(p.input("x"), Outcome { closed: true });
        assert!(!p.is_open());
        assert_eq!(p.lines("bad", MAX_ROWS).len(), 1, "the rows are back");
    }

    /// A read without the permission is refused, not a fault; a file the plug-in never got is missing.
    #[test]
    fn reads_are_answered_by_the_permission_and_the_ids() {
        struct Reader(Vec<(ToPlugin, usize)>);
        impl Instance for Reader {
            fn handle(&mut self, message: ToPlugin, payload: &[u8]) -> Vec<(FromPlugin, Vec<u8>)> {
                let out = match &message {
                    ToPlugin::Open { .. } => vec![
                        (FromPlugin::Ui { tree: Tree { root: Node { id: "r".into(), kind: Kind::Divider } } }, Vec::new()),
                        (FromPlugin::Read { request: RequestId(1), file: FileId(9) }, Vec::new()),
                    ],
                    _ => Vec::new(),
                };
                self.0.push((message, payload.len()));
                out
            }
        }
        let seen = Rc::new(std::cell::RefCell::new(Vec::new()));
        struct R(Vec<Plugin>, Rc<std::cell::RefCell<Vec<(ToPlugin, usize)>>>);
        impl Runtime for R {
            fn plugins(&self) -> &[Plugin] {
                &self.0
            }
            fn icon(&self, _: &str) -> Option<Vec<u8>> {
                None
            }
            fn open(&mut self, _: &str) -> Option<Box<dyn Instance>> {
                Some(Box::new(Recording(Reader(Vec::new()), self.1.clone())))
            }
        }
        struct Recording(Reader, Rc<std::cell::RefCell<Vec<(ToPlugin, usize)>>>);
        impl Instance for Recording {
            fn handle(&mut self, message: ToPlugin, payload: &[u8]) -> Vec<(FromPlugin, Vec<u8>)> {
                self.1.borrow_mut().push((message.clone(), payload.len()));
                self.0.handle(message, payload)
            }
        }
        let mut no_read = plugin("p", &["p"]);
        no_read.files.read = false;
        let mut p = Plugins::new(Box::new(R(vec![no_read], seen.clone())), quiet());
        assert!(p.open_row(0, "p"));
        assert!(seen.borrow().iter().any(|(m, _)| *m == ToPlugin::File { request: RequestId(1), outcome: FileOutcome::Refused }), "{:?}", seen.borrow());
        p.close();
        seen.borrow_mut().clear();
        let mut p = Plugins::new(Box::new(R(vec![plugin("p", &["p"])], seen.clone())), quiet());
        assert!(p.open_row(0, "p"));
        assert!(seen.borrow().iter().any(|(m, _)| *m == ToPlugin::File { request: RequestId(1), outcome: FileOutcome::Missing }), "{:?}", seen.borrow());
        assert!(matches!(seen.borrow().last(), Some((ToPlugin::File { .. }, 0))));
        p.close();
        assert!(matches!(seen.borrow().last(), Some((ToPlugin::Close, 0))), "the host speaks last");
    }

    type Seen = Rc<std::cell::RefCell<Vec<(ToPlugin, usize)>>>;
    type Script = Box<dyn FnMut(&ToPlugin, &[u8]) -> Vec<(FromPlugin, Vec<u8>)>>;

    /// A plug-in run by a closure, every message it gets recorded with its payload's length.
    struct Scripted(Script, Seen);

    impl Instance for Scripted {
        fn handle(&mut self, message: ToPlugin, payload: &[u8]) -> Vec<(FromPlugin, Vec<u8>)> {
            let out = (self.0)(&message, payload);
            self.1.borrow_mut().push((message, payload.len()));
            out
        }
    }

    /// The installed plug-ins, the first of which opens as the scripted one (once).
    struct Once(Vec<Plugin>, Option<Scripted>);

    impl Runtime for Once {
        fn plugins(&self) -> &[Plugin] {
            &self.0
        }
        fn icon(&self, _: &str) -> Option<Vec<u8>> {
            None
        }
        fn open(&mut self, _: &str) -> Option<Box<dyn Instance>> {
            self.1.take().map(|s| Box::new(s) as Box<dyn Instance>)
        }
    }

    fn scripted(script: Script) -> (Plugins, Seen) {
        let seen: Seen = Rc::default();
        let p = Plugins::new(Box::new(Once(vec![plugin("p", &["p"])], Some(Scripted(script, seen.clone())))), quiet());
        (p, seen)
    }

    fn ui(root: Node) -> (FromPlugin, Vec<u8>) {
        (FromPlugin::Ui { tree: Tree { root } }, Vec::new())
    }

    fn node(id: &str, kind: Kind) -> Node {
        Node { id: id.into(), kind }
    }

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ft-plugin-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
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
        let seen: Seen = Rc::default();
        let mut p = Plugins::new(Box::new(Once(plugins.to_vec(), Some(Scripted(Box::new(|_, _| vec![ui(node("r", Kind::Divider))]), seen)))), quiet());
        p.text_changed("tiny");
        assert_eq!(p.selected(), Some(0));
        assert!(p.open_row(0, "tiny"));
        assert_eq!(p.open_plugin().map(|x| x.id.as_str()), Some("tiny"));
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
        let p = Plugins::new(Box::new(Once(many, None)), quiet());
        assert_eq!(p.lines("kw", rows_shown(6, 8)).len(), MAX_ROWS);
    }

    /// Fix round 1, item 4: the program putting a text in the box (Esc clearing it) forgets a row selected for the
    /// text before.
    #[test]
    fn a_text_set_by_the_program_forgets_the_rows_selection() {
        let mut p = Plugins::new(Box::new(mock::MockRuntime::new()), quiet());
        p.text_changed("mock");
        assert_eq!(p.selected(), Some(0));
        p.text_changed("");
        assert_eq!(p.selected(), None);
    }

    /// Fix round 1, item 7: two events queued behind each other, the first of which changed the tree: the second is
    /// checked against the tree on screen and dropped when its button went, was disabled, its row or row button
    /// went, its field became something else, or its drop zone went (no file is numbered then).
    #[test]
    fn an_event_that_no_longer_fits_the_tree_is_dropped() {
        let full = || {
            node(
                "root",
                Kind::Column {
                    children: vec![
                        node("go", Kind::Button { label: "go".into(), enabled: true }),
                        node("f", Kind::TextField { value: String::new(), placeholder: String::new() }),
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
                        node("drop", Kind::DropZone { label: "d".into(), accept: vec!["png".into()], multiple: false }),
                    ],
                },
            )
        };
        let bare = || {
            node(
                "root",
                Kind::Column {
                    children: vec![
                        node("go", Kind::Button { label: "go".into(), enabled: false }),
                        node("f", Kind::Text { text: String::new(), style: TextStyle::Body }),
                        node("l", Kind::List { rows: vec![] }),
                    ],
                },
            )
        };
        let (mut p, seen) = scripted(Box::new(move |m, _| match m {
            ToPlugin::Open { .. } => vec![ui(full())],
            ToPlugin::Event { event: pui::Event::Clicked { .. } } => vec![ui(bare())],
            _ => Vec::new(),
        }));
        assert!(p.open_row(0, "p"));
        let events = |seen: &Seen| seen.borrow().iter().filter(|(m, _)| matches!(m, ToPlugin::Event { .. })).count();
        assert!(!p.panel_event(PanelEvent::Component(pui::Event::Clicked { id: "go".into() })).closed);
        assert_eq!(events(&seen), 1);
        let stale = [
            pui::Event::Clicked { id: "go".into() },
            pui::Event::Clicked { id: "gone".into() },
            pui::Event::Changed { id: "f".into(), value: "x".into() },
            pui::Event::Submitted { id: "f".into(), value: "x".into() },
            pui::Event::RowClicked { list: "l".into(), row: "a".into() },
            pui::Event::RowButton { list: "l".into(), row: "a".into(), button: "rm".into() },
        ];
        for e in stale {
            p.panel_event(PanelEvent::Component(e));
        }
        let dir = temp_dir("stale");
        let png = dir.join("a.png");
        std::fs::write(&png, b"x").unwrap();
        p.panel_event(PanelEvent::Dropped { id: "drop".into(), paths: vec![png] });
        assert_eq!(events(&seen), 1, "none of them reached the plug-in: {:?}", seen.borrow());
        assert_eq!(p.open.as_ref().unwrap().next_file, 1, "no file was numbered");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The drop is checked again on the host's side: folders and gone paths out first, then the zone's extensions,
    /// then one file for a zone that takes one, so a folder first in the drop does not take the one place.
    #[test]
    fn a_drop_leaves_out_folders_before_it_takes_the_one_file() {
        let dir = temp_dir("drop");
        let folder = dir.join("folder.png");
        std::fs::create_dir_all(&folder).unwrap();
        let (txt, png) = (dir.join("b.txt"), dir.join("c.png"));
        std::fs::write(&txt, b"t").unwrap();
        std::fs::write(&png, b"pp").unwrap();
        let tree = Tree { root: node("drop", Kind::DropZone { label: "d".into(), accept: vec!["png".into()], multiple: false }) };
        let got = dropped_files(&tree, "drop", vec![folder.clone(), dir.join("gone.png"), txt.clone(), png.clone()]);
        assert_eq!(got, [(png.clone(), 2)]);
        assert_eq!(dropped_files(&tree, "other", vec![png.clone()]), [], "no such zone");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Fix round 1, item 5: reads go to the plug-ins' thread; while their bytes are on their way, a read past the
    /// host's limit (in bytes, or in reads) is answered `failed` at once instead of waiting with them.
    #[test]
    fn reads_on_their_way_are_bounded() {
        let dir = temp_dir("reads");
        let small = dir.join("s.bin");
        std::fs::write(&small, b"12345").unwrap();
        let (mut p, seen) = scripted(Box::new(|m, _| match m {
            ToPlugin::Open { .. } => vec![ui(node("r", Kind::Divider))],
            ToPlugin::Input { text } if text == "big" => vec![(FromPlugin::Read { request: RequestId(1), file: FileId(50) }, Vec::new()), (FromPlugin::Read { request: RequestId(2), file: FileId(50) }, Vec::new())],
            ToPlugin::Input { text } if text == "many" => (10..10 + MAX_READS as u32 + 1).map(|r| (FromPlugin::Read { request: RequestId(r), file: FileId(51) }, Vec::new())).collect(),
            _ => Vec::new(),
        }));
        assert!(p.open_row(0, "p"));
        let o = p.open.as_mut().unwrap();
        // Counted by its size when dropped: a file that was as large as the limit then.
        o.files.push((FileId(50), small.clone(), MAX_READING));
        o.files.push((FileId(51), small.clone(), 5));
        p.input("big");
        assert_eq!(p.pending, 1, "the first read went to the thread");
        let answered = |seen: &Seen| seen.borrow().iter().filter_map(|(m, n)| if let ToPlugin::File { request, outcome } = m { Some((request.0, outcome.clone(), *n)) } else { None }).collect::<Vec<_>>();
        assert_eq!(answered(&seen), [(2, FileOutcome::Failed, 0)], "the second would go past the bytes on their way");
        p.settle();
        assert_eq!(answered(&seen)[1], (1, FileOutcome::Data { size: 5 }, 5));
        assert_eq!(p.open.as_ref().unwrap().reading, 0, "nothing is counted once answered");
        seen.borrow_mut().clear();
        p.input("many");
        let now = answered(&seen);
        assert_eq!(now, [(10 + MAX_READS as u32, FileOutcome::Failed, 0)], "one more than the reads on their way");
        p.settle();
        assert_eq!(answered(&seen).len(), MAX_READS + 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Fix round 1, item 5: hundreds of dropped pictures are decoded on the plug-ins' thread a few at a time and
    /// within the pictures' limit; pictures the plug-in sends past the limit are not kept; what the tree stops
    /// showing is let go at once.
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
        let icons = Rc::new(std::cell::Cell::new(true));
        let shown = icons.clone();
        let mut dropped: Vec<FileId> = Vec::new();
        let (mut p, _seen) = scripted(Box::new(move |m, _| {
            let mut out = Vec::new();
            match m {
                ToPlugin::Event { event: pui::Event::Dropped { files, .. } } => dropped.extend(files.iter().map(|f| f.file)),
                ToPlugin::Event { event: pui::Event::Clicked { id } } if id == "clear" => shown.set(false),
                ToPlugin::Event { event: pui::Event::Clicked { id } } if id == "send" => {
                    let mut big = Vec::new();
                    image_png(&mut big);
                    out.extend((1..=40).map(|i| (FromPlugin::Picture { picture: PictureId(i) }, big.clone())));
                }
                _ => {}
            }
            let rows = if shown.get() {
                dropped.iter().map(|f| pui::ListRow { id: format!("f{}", f.0), icon: Some(pui::Picture::File { file: *f }), title: "x".into(), subtitle: String::new(), right: String::new(), buttons: vec![] }).collect()
            } else {
                Vec::new()
            };
            let sent: Vec<Node> = (1..=40).map(|i| node(&format!("s{i}"), Kind::Picture { picture: pui::Picture::Sent { picture: PictureId(i) }, caption: String::new() })).collect();
            let mut children = vec![
                node("drop", Kind::DropZone { label: "d".into(), accept: vec![], multiple: true }),
                node("clear", Kind::Button { label: "c".into(), enabled: true }),
                node("send", Kind::Button { label: "s".into(), enabled: true }),
                node("l", Kind::List { rows }),
            ];
            if shown.get() {
                children.extend(sent);
            }
            out.push(ui(node("root", Kind::Column { children })));
            out
        }));
        assert!(p.open_row(0, "p"));
        p.panel_event(PanelEvent::Dropped { id: "drop".into(), paths });
        let o = p.open.as_ref().unwrap();
        assert_eq!(o.files.len(), 200);
        assert!(o.decoding.len() <= MAX_DECODING && p.pending <= MAX_DECODING, "a few at a time: {} {}", o.decoding.len(), p.pending);
        assert!(o.decoded.is_empty(), "nothing decoded on the window's thread");
        // As the results come back, more start, until every one is decoded.
        while p.pending > 0 {
            p.settle();
            let o = p.open.as_ref().unwrap();
            assert!(o.decoding.len() <= MAX_DECODING && o.picture_bytes <= MAX_PICTURE_BYTES);
        }
        assert_eq!(p.panel_scene().unwrap().pictures.len(), 200);
        p.panel_event(PanelEvent::Component(pui::Event::Clicked { id: "send".into() }));
        let o = p.open.as_ref().unwrap();
        assert!(o.picture_bytes <= MAX_PICTURE_BYTES, "{}", o.picture_bytes);
        assert!(o.sending.len() < 40, "the ones past the limit are not kept: {}", o.sending.len());
        p.settle();
        assert!(p.open.as_ref().unwrap().picture_bytes <= MAX_PICTURE_BYTES);
        p.panel_event(PanelEvent::Component(pui::Event::Clicked { id: "clear".into() }));
        let o = p.open.as_ref().unwrap();
        assert!(o.decoded.is_empty() && o.sent.is_empty(), "let go with the tree that stopped showing them");
        assert_eq!(o.picture_bytes, 0);
        p.close();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A small PNG, written by hand: the signature, a header, one row of three red pixels, the end.
    pub(super) fn image_png(out: &mut Vec<u8>) {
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
        header.extend_from_slice(&3u32.to_be_bytes());
        header.extend_from_slice(&1u32.to_be_bytes());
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
/// setting: `url\t<releases address>` (a loopback address; anything else is refused) and `key\t<64 bytes of hex>`.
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
        Ok(Response { status, .. }) => return Err(format!("{} GitHub 返回了 {status}。", text::DOWNLOAD_FAILED)),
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
    let allow = |u: &str| may_follow(u, releases);
    http::get_guarded(url, agent, limit, &http::Redirects { allow: &allow, max: index::MAX_REDIRECTS }, stop)
}

/// What a thread brought back.
enum Arrived {
    Index(Result<Index, FetchFailure>),
    /// The package of the plug-in with this id, verified, or the line that says why not.
    Package(String, Result<Box<Package>, String>),
}

/// The step under way.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Job {
    Index,
    /// Fetching, then installing, the plug-in with this id and name.
    Install { id: String, name: String },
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
    index: Option<(Index, u64)>,
    /// The last fetch failed; with an index in hand, the page shows that index under a 刷新失败 line.
    index_failed: Option<FetchFailure>,
    job: Option<Job>,
    line: String,
    hwnd: isize,
    mailbox: Arc<Mutex<Vec<Arrived>>>,
    worker: Option<JoinHandle<()>>,
    /// The step under way's own stop: set when the pages are left (an index fetch), when 允许连接插件商店 is turned
    /// off (any step) or at exit; its thread sends no request after it is set, and its result is dropped.
    job_stop: Arc<AtomicBool>,
    /// Set at exit: a thread's result is dropped.
    cancel: Arc<AtomicBool>,
}

thread_local! {
    static LIVE: RefCell<Option<Live>> = const { RefCell::new(None) };
}

fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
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
}

/// A normal build: the one address, unless 03's gate places this copy as a development build, which reaches nothing.
#[cfg(not(feature = "desktop-tests"))]
fn setting(_data_dir: &Path, place: Place) -> Setting {
    Setting { releases: (place != Place::Development).then(|| ft_plugin_store::RELEASES.to_string()), key: PUBLIC_KEY }
}

/// A test build: no network unless the test file names a loopback server.
#[cfg(feature = "desktop-tests")]
fn setting(data_dir: &Path, _place: Place) -> Setting {
    let mut s = Setting { releases: None, key: PUBLIC_KEY };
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
    let Setting { releases, key } = setting(data_dir, place);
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
    let disabled = read_disabled(&StdFs, &plugins_dir);
    for f in &found {
        if let Err(why) = &f.plugin {
            log(&format!("plugins: {} does not load: {why}", f.id));
        }
    }
    log(&format!(
        "plugins: {} installed, 允许连接插件商店 {}, network {}, key {}",
        found.len(),
        if record.store_allowed { "on" } else { "off" },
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
        line: String::new(),
        hwnd: hwnd.0 as isize,
        mailbox: Arc::new(Mutex::new(Vec::new())),
        worker: None,
        job_stop: Arc::new(AtomicBool::new(false)),
        cancel: Arc::new(AtomicBool::new(false)),
    };
    LIVE.with(|l| *l.borrow_mut() = Some(live));
    if !forgotten.is_empty() || !recorded.is_empty() {
        save_record();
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
    let result = with_live(|l| l.found.iter().any(|f| f.id == id).then(|| install::set_disabled(fs, &l.plugins_dir, id, !on))).flatten();
    match result {
        Some(Ok(list)) => {
            log(&format!("plugins: {id} {}", if on { "enabled" } else { "disabled" }));
            with_live(|l| {
                l.disabled = Some(list);
                l.line.clear();
            });
        }
        Some(Err(e)) => {
            log(&format!("plugins: {} not written ({e}); {id} stays as it was", install::DISABLED));
            with_live(|l| l.line = text::NOT_SAVED.to_string());
        }
        None => {}
    }
    rescan_with(fs);
}

/// What the threads brought back, applied; [`WM_PLUGINS`]'s body, and part of every mailbox drain.
pub(super) fn drain() {
    let arrived: Vec<Arrived> = with_live(|l| std::mem::take(&mut *l.mailbox.lock().unwrap_or_else(|e| e.into_inner()))).unwrap_or_default();
    for a in arrived {
        match a {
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
                    take_index(&mut l.index, &mut l.index_failed, result, now_secs());
                });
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
                match result {
                    // The switch was turned off while the package came: nothing of it is installed, even whole.
                    _ if stopped => {
                        log(&format!("plugins: the download of {id} was stopped; nothing installed"));
                        with_live(|l| l.line = text::DOWNLOAD_STOPPED.to_string());
                    }
                    Ok(package) => install_package(&package, &name),
                    Err(line) => {
                        log(&format!("plugins: {id} not installed: {line}"));
                        with_live(|l| l.line = line);
                    }
                }
                with_live(|l| l.job = None);
            }
        }
        changed();
    }
}

/// A fetch's result into the state: a verified index replaces the one in hand and clears the failure; a failure is
/// kept beside the index in hand (which stays shown); a stopped fetch changes nothing.
fn take_index(index: &mut Option<(Index, u64)>, failed: &mut Option<FetchFailure>, result: Result<Index, FetchFailure>, now: u64) {
    match result {
        Ok(i) => {
            *index = Some((i, now));
            *failed = None;
        }
        Err(FetchFailure::Cancelled) => {}
        Err(why) => *failed = Some(why),
    }
}

/// The index as the pages show it.
fn index_now(fetching: bool, index: &Option<(Index, u64)>, failed: &Option<FetchFailure>, now: u64) -> IndexNow {
    match (fetching, index, failed) {
        (true, _, _) => IndexNow::Fetching,
        (_, Some((i, at)), failed) => IndexNow::Ready { entries: i.plugins.clone(), age_secs: now.saturating_sub(*at), refresh_failed: failed.as_ref().map(FetchFailure::line) },
        (_, None, Some(f)) => IndexNow::Failed(f.line()),
        (_, None, None) => IndexNow::NotFetched,
    }
}

/// A verified package written into the plug-ins folder, the record given the plug-in (an update keeps its settings;
/// another installation does not take over the settings of one removed: [`install::install_recorded`]), the pages
/// told.
fn install_package(package: &Package, name: &str) {
    let had = with_live(|l| l.found.iter().any(|f| f.id == package.plugin.id && f.plugin.is_ok())).unwrap_or(false);
    let result = with_live(|l| install::install_recorded(&StdFs, &l.plugins_dir, &mut l.record, package, &nonce())).unwrap_or_else(|| Err(install::Failure::Folder("no state".into())));
    match result {
        Ok(_) => {
            let v = package.plugin.version;
            log(&format!("plugins: {} {} installed", package.plugin.id, v));
            with_live(|l| l.line = if had { text::updated(name, &v) } else { text::installed(name, &v) });
            save_record();
        }
        Err(e) => {
            log(&format!("plugins: {} not installed: {e}", package.plugin.id));
            with_live(|l| l.line = text::install_failed(&e.to_string()));
        }
    }
    rescan();
}

/// The pages follow the state, and a test build writes it.
fn changed() {
    settings::plugins_changed();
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

/// Whether a network step may start: the switch on, an address and a key, no step under way. The line says why not.
fn may_connect(l: &mut Live) -> bool {
    if l.job.is_some() {
        l.line = text::BUSY.to_string();
        return false;
    }
    if !l.record.store_allowed {
        l.line = text::STORE_OFF.to_string();
        return false;
    }
    if l.releases.is_none() {
        l.line = text::DEV_BUILD.to_string();
        return false;
    }
    if l.key.is_none() {
        l.line = text::NO_KEY.to_string();
        return false;
    }
    true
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
                l.job = None;
                l.line = text::UNREACHABLE.to_string();
            });
        }
    }
}

/// The index on a thread of its own.
fn start_index() {
    let Some((releases, agent, key, mailbox, cancel, stop, hwnd)) = with_live(|l| {
        if !may_connect(l) {
            return None;
        }
        let (releases, key) = (l.releases.clone()?, l.key?);
        l.job = Some(Job::Index);
        l.line.clear();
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

/// The package of the index entry `id` at `version` (the one the page showed and the person agreed to) on a thread of
/// its own; installed when it comes back verified. An index that lists another version now is not installed from.
fn start_install(id: &str, version: Version) {
    let Some((entry, releases, agent, mailbox, cancel, stop, hwnd)) = with_live(|l| {
        if !may_connect(l) {
            return None;
        }
        let Some(entry) = l.index.as_ref().and_then(|(i, _)| i.plugins.iter().find(|e| e.id == id)).cloned() else {
            l.line = text::NOT_LISTED.to_string();
            return None;
        };
        if entry.version != version {
            l.line = text::LIST_CHANGED.to_string();
            return None;
        }
        if !entry.runnable() {
            l.line = text::NEEDS_NEWER.to_string();
            return None;
        }
        let releases = l.releases.clone()?;
        l.job = Some(Job::Install { id: entry.id.clone(), name: entry.name.clone() });
        l.line.clear();
        Some((entry, releases, l.user_agent.clone(), l.mailbox.clone(), l.cancel.clone(), new_stop(l), l.hwnd))
    })
    .flatten() else {
        return;
    };
    log(&format!("plugins: fetching {} {} ({} bytes)", entry.id, entry.version, entry.size));
    spawn("ft-plugins-package", move || {
        let get = |url: &str, limit: usize| guarded_get(url, &agent, limit, &releases, &stop);
        let result = fetch_package(&get, &entry).map(Box::new);
        deliver(&mailbox, &cancel, hwnd, Arrived::Package(entry.id.clone(), result));
    });
}

/// The plug-in taken out: its folder renamed away first (the commit: a rename that fails changes nothing and says
/// so), then its settings, then the renamed folder removed, or left for the next start if a file of it is held
/// ([`install::remove_recorded`]).
fn remove(id: &str) {
    let Some(result) = with_live(|l| {
        if l.job.is_some() {
            l.line = text::BUSY.to_string();
            return None;
        }
        let name = l.found.iter().find(|f| f.id == id).and_then(|f| f.plugin.as_ref().ok()).map(|p| p.name.clone()).unwrap_or_else(|| id.to_string());
        Some((install::remove_recorded(&StdFs, &l.plugins_dir, &mut l.record, id, &nonce()), name))
    })
    .flatten() else {
        return;
    };
    let (result, name) = result;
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
            with_live(|l| l.line = text::removed(&name));
            save_record();
        }
        Err(e) => {
            log(&format!("plugins: {id} not removed: {e}"));
            with_live(|l| l.line = text::remove_failed(&e.to_string()));
        }
    }
    rescan();
}

/// The 插件 pages were left (another page, or the window closed): an index fetch under way sends no further request
/// and its result is dropped. A package being fetched for an install the person confirmed goes on (turning
/// 允许连接插件商店 off stops it: [`store_switch_apply`]).
pub(super) fn leave() {
    with_live(|l| {
        if l.job == Some(Job::Index) {
            l.job_stop.store(true, Ordering::SeqCst);
            log("plugins: the pages were left; the index fetch stops");
        }
    });
}

/// At exit: a transfer's result is dropped and its thread given [`STOP_WITHIN`] to end.
pub(super) fn stop() {
    let Some((cancel, job_stop, worker)) = with_live(|l| (l.cancel.clone(), l.job_stop.clone(), l.worker.take())) else { return };
    cancel.store(true, Ordering::SeqCst);
    job_stop.store(true, Ordering::SeqCst);
    if let Some(handle) = worker {
        let until = Instant::now() + STOP_WITHIN;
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
    let index = l.index.as_ref().map(|(i, _)| i.plugins.as_slice()).unwrap_or(&[]);
    let (mut loaded, mut broken) = (Vec::new(), Vec::new());
    for f in &l.found {
        match &f.plugin {
            Ok(p) => {
                let s = l.record.settings(&f.id);
                loaded.push(InstalledNow {
                    id: p.id.clone(),
                    name: p.name.clone(),
                    version: p.version,
                    author: p.author.clone(),
                    description: p.description.clone(),
                    keywords: s.keywords.clone().unwrap_or_else(|| p.keywords.clone()),
                    custom_keywords: s.keywords.is_some(),
                    enabled: l.disabled.as_ref().map(|d| !d.contains(&f.id)),
                    files: p.files,
                    net: p.net.clone(),
                    update: ft_plugin_store::catalog::update_for(p, index).cloned(),
                });
            }
            Err(why) => broken.push(BrokenNow { id: f.id.clone(), why: why.clone(), entry: index.iter().find(|e| e.id == f.id).cloned() }),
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
    let index = index_now(l.job == Some(Job::Index), &l.index, &l.index_failed, now_secs());
    let busy = match &l.job {
        Some(Job::Index) => Some(text::LOADING.to_string()),
        Some(Job::Install { name, .. }) => Some(text::downloading(name)),
        None => None,
    };
    let mut notes: Vec<&str> = Vec::new();
    if !l.record_known {
        notes.push(text::RECORD_UNKNOWN);
    } else if l.record_unsaved {
        notes.push(text::RECORD_NOT_SAVED);
    }
    if l.disabled.is_none() && l.found.iter().any(|f| f.plugin.is_ok()) {
        notes.push(text::STATE_UNKNOWN);
    }
    if !l.line.is_empty() {
        notes.push(&l.line);
    }
    let line = notes.join(" ");
    let (installed, broken) = installed_now(l);
    PluginsNow { store_allowed: l.record.store_allowed, offline, index, installed, broken, busy, line }
}

/// The pages: the values as they stand; `None` before [`start`].
pub(super) fn current() -> Option<PluginsNow> {
    with_live(|l| now_of(l))
}

/// The pages: one act. The answer is the values after it; a step that goes to the network reports later.
pub(super) fn act(a: PluginsAct) -> PluginsNow {
    match a {
        PluginsAct::Refresh => start_index(),
        PluginsAct::Install { id, version } => start_install(&id, version),
        PluginsAct::Remove(id) => remove(&id),
        PluginsAct::Enable(id, on) => set_enabled(&StdFs, &id, on),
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
                    with_live(|l| l.line.clear());
                    log(&format!("plugins: keywords of {id} changed"));
                    save_record();
                }
                Err(line) => {
                    with_live(|l| l.line = line);
                }
            }
        }
    }
    super::write_test_state();
    current().unwrap_or(PluginsNow { store_allowed: true, offline: Some(text::DEV_BUILD.into()), index: IndexNow::NotFetched, installed: Vec::new(), broken: Vec::new(), busy: None, line: String::new() })
}

/// The 常规 page: the switch as stored; `None` before [`start`].
pub(super) fn store_switch_current() -> Option<bool> {
    with_live(|l| l.record.store_allowed)
}

/// The 常规 page: the switch clicked. The record is written first; a write that fails leaves the switch as it was.
/// Turned off, it stops the step under way, the index or a package: no request after this, and its result dropped.
pub(super) fn store_switch_apply(on: bool) -> Result<bool, String> {
    let Some(was) = store_switch_current() else { return Err(text::NOT_SAVED.to_string()) };
    with_live(|l| l.record.store_allowed = on);
    if !save_record() {
        with_live(|l| l.record.store_allowed = was);
        return Err(text::NOT_SAVED.to_string());
    }
    log(&format!("plugins: 允许连接插件商店 {}", if on { "on" } else { "off" }));
    if !on {
        with_live(|l| {
            if l.job.is_some() {
                l.job_stop.store(true, Ordering::SeqCst);
                log("plugins: the step under way stops");
            }
        });
    }
    changed();
    Ok(on)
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
        let mut out = format!("plugins\t{}\t{index}\t{}\t{}\n", if now.store_allowed { "on" } else { "off" }, if now.busy.is_some() { "busy" } else { "idle" }, esc(&now.line));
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
    use ft_plugin_core::manifest::{self, Manifest, Permissions};
    use ft_update_win::crypto::KeyPair;
    use std::collections::HashMap;

    const R: &str = "http://127.0.0.1:1/r";

    fn manifest() -> Manifest {
        Manifest {
            api: ft_plugin_core::API,
            id: "echo".into(),
            name: "Echo".into(),
            version: "0.1.0".into(),
            author: "FinalTools".into(),
            description: "Shows the files you drop on it.".into(),
            keywords: vec!["echo".into()],
            entry: "echo.wasm".into(),
            permissions: Permissions::default(),
            icon: None,
        }
    }

    fn package(m: &Manifest) -> Vec<u8> {
        let text = manifest::encode(m);
        ft_plugin_store::zip::write(&[(manifest::FILE, text.as_bytes()), (&m.entry, b"\0asm\x01\0\0\0")], true)
    }

    fn entry_of(m: &Manifest, bytes: &[u8]) -> index::EntryFile {
        index::EntryFile {
            id: m.id.clone(),
            name: m.name.clone(),
            version: m.version.clone(),
            author: m.author.clone(),
            description: m.description.clone(),
            api: m.api,
            keywords: m.keywords.clone(),
            permissions: m.permissions.clone(),
            icon: None,
            package: index::PackageFile { url: format!("{R}/download/echo-v{}/echo.zip", m.version), size: bytes.len() as u64, sha256: ft_update_core::hex::encode(&ft_update_win::crypto::sha256(bytes).unwrap()) },
        }
    }

    /// A server in memory: addresses to (status, body).
    fn server(files: HashMap<String, (u32, Vec<u8>)>) -> impl Fn(&str, usize) -> Result<Response, FetchError> {
        move |url, limit| match files.get(url) {
            Some((200, body)) if body.len() > limit => Err(FetchError::TooLarge),
            Some((status, body)) => Ok(Response { status: *status, body: if *status == 200 { body.clone() } else { Vec::new() } }),
            None => Ok(Response { status: 404, body: Vec::new() }),
        }
    }

    fn signed(pair: &KeyPair, index_text: &str) -> HashMap<String, (u32, Vec<u8>)> {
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
        let text = index::encode(&index::File { v: 1, generated: 7, plugins: vec![entry_of(&m, &bytes)] });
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
        let text = index::encode(&index::File { v: 1, generated: 7, plugins: vec![entry_of(&m, &package(&m))] });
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
        let pair = KeyPair::generate().unwrap();
        let m = manifest();
        let text = index::encode(&index::File { v: 1, generated: 7, plugins: vec![entry_of(&m, &package(&m))] });
        let got = fetch_index(&server(signed(&pair, &text)), R, &pair.public().unwrap()).unwrap();
        let (mut index, mut failed) = (None, None);
        assert_eq!(index_now(false, &index, &failed, 100), IndexNow::NotFetched);
        // The first fetch fails: nothing in hand, the failure shown alone.
        take_index(&mut index, &mut failed, Err(FetchFailure::Unreachable("down".into())), 100);
        assert_eq!(index_now(false, &index, &failed, 100), IndexNow::Failed(text::UNREACHABLE.into()));
        // One succeeds.
        take_index(&mut index, &mut failed, Ok(got.clone()), 100);
        assert_eq!(index_now(false, &index, &failed, 130), IndexNow::Ready { entries: got.plugins.clone(), age_secs: 30, refresh_failed: None });
        // A refresh fails: the list stays, with the failure beside it; it is not a plain Ready.
        take_index(&mut index, &mut failed, Err(FetchFailure::Http(503)), 200);
        assert_eq!(index_now(false, &index, &failed, 200), IndexNow::Ready { entries: got.plugins.clone(), age_secs: 100, refresh_failed: Some(text::http(503)) });
        // A stopped fetch changes nothing; a fetch under way shows as such.
        take_index(&mut index, &mut failed, Err(FetchFailure::Cancelled), 300);
        assert_eq!(index_now(false, &index, &failed, 200), IndexNow::Ready { entries: got.plugins.clone(), age_secs: 100, refresh_failed: Some(text::http(503)) });
        assert_eq!(index_now(true, &index, &failed, 200), IndexNow::Fetching);
        // The next good fetch clears the failure.
        take_index(&mut index, &mut failed, Ok(got.clone()), 400);
        assert_eq!(index_now(false, &index, &failed, 400), IndexNow::Ready { entries: got.plugins, age_secs: 0, refresh_failed: None });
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
            index: Some((index, 0)),
            index_failed: None,
            job: None,
            line: String::new(),
            hwnd: 0,
            mailbox: Arc::new(Mutex::new(Vec::new())),
            worker: None,
            job_stop: Arc::new(AtomicBool::new(false)),
            cancel: Arc::new(AtomicBool::new(false)),
        }
    }

    /// Until the step's thread delivered, then its result applied.
    fn wait_and_drain() {
        let until = Instant::now() + Duration::from_secs(20);
        while with_live(|l| l.mailbox.lock().unwrap().is_empty()).unwrap() {
            assert!(Instant::now() < until, "the step never came back");
            std::thread::sleep(Duration::from_millis(10));
        }
        drain();
        if let Some(h) = with_live(|l| l.worker.take()).flatten() {
            h.join().unwrap();
        }
    }

    /// 允许连接插件商店 turned off while a package is coming (the server holds its answer until the switch is off):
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
        let index = index::decode(&index::encode(&index::File { v: 1, generated: 0, plugins: vec![e] }), &releases).unwrap();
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
        assert!(target.join("plugin.json").exists(), "{:?}", with_live(|l| l.line.clone()));

        // Turned off while the answer is held: the step stops, and nothing more is asked.
        LIVE.with(|l| *l.borrow_mut() = Some(live_at(&dir, &releases, index.clone())));
        act(PluginsAct::Install { id: "echo".into(), version });
        assert!(asked_rx.recv_timeout(Duration::from_secs(20)).unwrap().ends_with("/echo.zip"));
        assert_eq!(store_switch_apply(false), Ok(false));
        assert!(with_live(|l| l.job_stop.load(Ordering::SeqCst)).unwrap(), "the package's stop is set");
        go_tx.send(()).unwrap();
        wait_and_drain();
        assert!(!target.exists(), "nothing installed");
        assert_eq!(with_live(|l| (l.job.clone(), l.line.clone(), l.record.store_allowed)).unwrap(), (None, text::DOWNLOAD_STOPPED.to_string(), false));
        assert_eq!(asked_rx.recv_timeout(Duration::from_millis(300)), Err(mpsc::RecvTimeoutError::Timeout), "no request after the stop");
        assert_eq!(act(PluginsAct::Install { id: "echo".into(), version }).line, text::STORE_OFF, "and none started while off");

        // A package that came whole before the switch was turned off: dropped all the same.
        let whole = package::read(&bytes).unwrap();
        LIVE.with(|l| *l.borrow_mut() = Some(live_at(&dir, &releases, index.clone())));
        with_live(|l| l.job = Some(Job::Install { id: "echo".into(), name: "Echo".into() }));
        assert_eq!(store_switch_apply(false), Ok(false));
        with_live(|l| l.mailbox.lock().unwrap().push(Arrived::Package("echo".into(), Ok(Box::new(whole)))));
        drain();
        assert!(!target.exists());
        assert_eq!(with_live(|l| l.line.clone()).unwrap(), text::DOWNLOAD_STOPPED);
        // The index likewise: the list in hand stays as it was.
        let mut empty = index.clone();
        empty.plugins.clear();
        LIVE.with(|l| *l.borrow_mut() = Some(live_at(&dir, &releases, index.clone())));
        with_live(|l| l.job = Some(Job::Index));
        assert_eq!(store_switch_apply(false), Ok(false));
        with_live(|l| l.mailbox.lock().unwrap().push(Arrived::Index(Ok(empty))));
        drain();
        assert_eq!(with_live(|l| (l.job.clone(), l.index.as_ref().map(|(i, _)| i.plugins.len()))).unwrap(), (None, Some(1)));

        LIVE.with(|l| *l.borrow_mut() = None);
        drop(go_tx);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 停用 and 启用 are `plugins/disabled.txt`, one id a line, the file the plug-in panel reads: written whole, read
    /// back for the pages; a write that fails says so and changes nothing; 移除 takes the id off.
    #[test]
    fn enabling_and_disabling_write_the_list_the_panel_reads() {
        let dir = std::env::temp_dir().join(format!("ft-plugins-disabled-{}", std::process::id()));
        let index = index::decode(&index::encode(&index::File { v: 1, generated: 0, plugins: vec![] }), R).unwrap();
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
        assert_eq!(act(PluginsAct::Enable("echo".into(), false)).line, text::NOT_SAVED);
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
        let index = index::decode(&index::encode(&index::File { v: 1, generated: 0, plugins: vec![] }), R).unwrap();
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
        assert!(now.line.contains(text::STATE_UNKNOWN), "{:?}", now.line);
        assert_eq!(act(PluginsAct::Enable("echo".into(), true)).line, format!("{} {}", text::STATE_UNKNOWN, text::NOT_SAVED));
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
        assert!(act(PluginsAct::Refresh).line.starts_with(text::RECORD_UNKNOWN));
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
            assert!(now.line.starts_with(text::RECORD_UNKNOWN), "{shown}: {:?}", now.line);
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
        let index = index::decode(&index::encode(&index::File { v: 1, generated: 0, plugins: vec![] }), R).unwrap();
        LIVE.with(|l| *l.borrow_mut() = Some(live_at(&dir, R, index)));
        let plugins_dir = install::folder(&dir);
        let placed = install::install(&StdFs, &plugins_dir, &package::read(&package(&manifest())).unwrap(), "1").unwrap();
        rescan();
        with_live(|l| l.record.store_allowed = false);
        // The mark cannot be read (a folder in its place): nothing set, try again later.
        std::fs::remove_file(placed.target.join(install::MARK)).unwrap();
        std::fs::create_dir_all(placed.target.join(install::MARK)).unwrap();
        let now = act(PluginsAct::Keywords("echo".into(), Some(vec!["mine".into()])));
        assert_eq!(now.line, text::KEYWORDS_LATER);
        assert!(with_live(|l| l.record.plugins.is_empty()).unwrap());
        std::fs::remove_dir(placed.target.join(install::MARK)).unwrap();
        std::fs::write(placed.target.join(install::MARK), "1").unwrap();
        let now = act(PluginsAct::Keywords("echo".into(), Some(vec!["mine".into()])));
        assert_eq!((now.line.as_str(), now.installed[0].keywords.clone()), ("", vec!["mine".to_string()]));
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
        fn read(&self, p: &Path) -> std::io::Result<Vec<u8>> {
            if self.0.get() && p.file_name().is_some_and(|n| n == install::DISABLED) {
                return Err(std::io::Error::other("refused"));
            }
            StdFs.read(p)
        }
        fn dir_names(&self, p: &Path) -> std::io::Result<Vec<String>> {
            StdFs.dir_names(p)
        }
    }

    /// The suggestion of round 5: 停用 written, and the very first read of the list after it fails. The page shows
    /// the plug-in off, from the list as written, not on from the list read before.
    #[test]
    fn a_list_written_shows_even_when_the_first_read_after_it_fails() {
        let dir = std::env::temp_dir().join(format!("ft-plugins-first-reread-{}", std::process::id()));
        let index = index::decode(&index::encode(&index::File { v: 1, generated: 0, plugins: vec![] }), R).unwrap();
        LIVE.with(|l| *l.borrow_mut() = Some(live_at(&dir, R, index)));
        install::install(&StdFs, &install::folder(&dir), &package::read(&package(&manifest())).unwrap(), "1").unwrap();
        rescan();
        assert_eq!(current().unwrap().installed[0].enabled, Some(true));
        let fs = ListUnreadableAfterWrite(std::cell::Cell::new(false));
        set_enabled(&fs, "echo", false);
        assert!(fs.0.get() && fs.read(&install::folder(&dir).join(install::DISABLED)).is_err(), "written, and the reread refused");
        assert_eq!(current().unwrap().installed[0].enabled, Some(false), "off, as written");
        assert_eq!(std::fs::read_to_string(install::folder(&dir).join(install::DISABLED)).unwrap(), "echo\n");
        LIVE.with(|l| *l.borrow_mut() = None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 安装 for an id the list in hand does not have says so; it never comes to nothing.
    #[test]
    fn an_install_of_what_the_list_does_not_have_says_so() {
        let dir = std::env::temp_dir().join(format!("ft-plugins-unlisted-{}", std::process::id()));
        let index = index::decode(&index::encode(&index::File { v: 1, generated: 0, plugins: vec![] }), R).unwrap();
        LIVE.with(|l| *l.borrow_mut() = Some(live_at(&dir, R, index)));
        with_live(|l| l.record.store_allowed = true);
        assert_eq!(act(PluginsAct::Install { id: "echo".into(), version: Version::parse("0.1.0").unwrap() }).line, text::NOT_LISTED);
        with_live(|l| l.index = None);
        assert_eq!(act(PluginsAct::Install { id: "echo".into(), version: Version::parse("0.1.0").unwrap() }).line, text::NOT_LISTED);
        LIVE.with(|l| *l.borrow_mut() = None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_package_is_taken_only_whole_hashed_and_matching_its_entry() {
        let m = manifest();
        let bytes = package(&m);
        let e = entry_of(&m, &bytes);
        let text = index::encode(&index::File { v: 1, generated: 0, plugins: vec![e.clone()] });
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
        let text = index::encode(&index::File { v: 1, generated: 0, plugins: vec![e2.clone()] });
        let entry2 = index::decode(&text, R).unwrap().plugins.remove(0);
        let mut files2 = HashMap::new();
        files2.insert(e2.package.url.clone(), (200, other_bytes));
        assert!(fetch_package(&server(files2), &entry2).unwrap_err().contains("name"));
    }
}
