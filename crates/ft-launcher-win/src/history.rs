//! The history mode (02-clipboard, plan 1.6): what the app keeps while the history is shown, the search and
//! preview worker, and the scene the history window draws (`ft_ui::history_window`). The window calls stay in
//! `app`; nothing here sends a message to one of our windows, so it may run while the app state is borrowed.
//!
//! The pure session (`ft_clip_core::session`) decides; this module feeds it the history from the engine and
//! turns its view into a [`Scene`]. The worker (`clip-search`) lives only while the mode is shown: it builds the
//! fast index of plan 1.5 from the search names, answers search requests with their row texts, and reads previews,
//! a picture scaled to the pane before it reaches the window (S2).

use ft_common::{lang, tr, trf};
use std::collections::HashMap;
use std::ops::Range;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{SystemTime, UNIX_EPOCH};

use ft_clip_core::content::PathKind;
use ft_clip_core::history::{Readouts, Refusal};
use ft_clip_core::model::{Entry, ItemId, Kind, Measure, SourceId, Time, Zone};
use ft_clip_core::search::{Caps, Cost, FastIndex, NameSource};
use ft_clip_core::search::names::RowText;
use ft_clip_core::search::{Filter, Item};
use ft_clip_core::session::layout::{Layout, PREVIEW_PAD_DIP};
use ft_clip_core::session::{Hit, ItemInfo, MenuItem, Request, Session, Status, View};
use ft_clip_core::settings::TakeMode;
use ft_clip_win::engine::{Engine, Preview, RowSummary};
use ft_common::matcher::Matcher;
use ft_common::text::Query;
use ft_ui::history_window::{Lines, Marked, Preview as PreviewScene, PreviewBody, Row, Scene, PREVIEW_INFO};
use ft_ui::listing::Extent;
use ft_ui::picture::Picture;

use crate::util::{guarded, log};

/// Rows of a search answer that come with their row text (REQ-270); the rows after them show their summary.
pub const ROW_TEXTS: usize = 200;
/// A logical line of the text preview longer than this many UTF-16 units is laid out in pieces of it (S6).
pub const PIECE_UNITS: usize = 4_096;
/// Search names fetched from the engine per call while the index is built.
const NAMES_PER_CALL: usize = 128;

/// What a row shows of an item when the search gave no row text for it.
#[derive(Clone)]
pub enum Summary {
    Text(RowText),
    /// The thumbnail, ready for the window, and its size in pixels.
    Image { picture: Picture, width: u32, height: u32 },
    Files { name: RowText, first: PathKind, paths: usize },
    Unavailable,
}

/// The preview pane's content (REQ-263).
pub enum Doc {
    /// The text, or the path list, as lines the window scrolls.
    Lines { info: String, lines: Lines },
    /// The picture scaled to the pane, and its size in pixels.
    Picture { info: String, picture: Picture, width: u32, height: u32 },
    Waiting { info: String },
    Unavailable { info: String, text: &'static str },
}

impl Doc {
    fn info(&self) -> &str {
        match self {
            Doc::Lines { info, .. } | Doc::Picture { info, .. } | Doc::Waiting { info } | Doc::Unavailable { info, .. } => info,
        }
    }

    /// Whether it is, or may become, a picture scaled to one pane size: such a preview is for that size alone.
    fn sized(&self) -> bool {
        matches!(self, Doc::Picture { .. } | Doc::Waiting { .. })
    }
}

/// The room a preview's body has in the pane, in pixels, at this layout; `None` without a pane. A picture is scaled
/// to it (REQ-263).
pub fn preview_pane(l: &Layout) -> Option<(u32, u32)> {
    let p = l.preview?;
    let pad = l.dpi.px(PREVIEW_PAD_DIP);
    let info = l.dpi.px(PREVIEW_INFO as u32);
    Some(((p.width() - 2 * pad).max(1) as u32, (p.height() - info - pad).max(1) as u32))
}

/// Where the item a row was drawn for is in the list now: the list may have changed between the frame the person
/// pressed on and the press being handled (REQ-258). `None` once the item has left the list; the press is then
/// nobody's, never the item's that took its place.
pub fn row_of(view: &View, id: ItemId) -> Option<usize> {
    view.rows.iter().position(|r| r.id == id)
}

/// The history mode's part of the app.
pub struct HistoryMode {
    pub session: Session,
    pub engine: Option<Arc<Engine>>,
    /// The history as last read from the engine, by id.
    pub entries: HashMap<ItemId, Entry>,
    pub items: Vec<ItemInfo>,
    pub summaries: HashMap<ItemId, Summary>,
    pub sources: HashMap<SourceId, Option<String>>,
    /// The item the preview shows, the pane size in pixels it was read for, and what it shows.
    pub preview: Option<(ItemId, (u32, u32), Doc)>,
    pub worker: Option<Worker>,
    /// Workers of earlier summons, joined when the app ends.
    pub retired: Vec<JoinHandle<()>>,
    /// Test builds only: the next loss of activation does not hide the window (CW-12's scene).
    pub hold: bool,
    /// REQ-298's readouts as of the last read.
    pub readouts: Readouts,
    /// Preview texts handed to the window so far: each gets a number of its own, so the window starts it at its top.
    texts: u64,
    /// What the status line says of the rows shown, as of the last answer.
    counted: String,
}

impl HistoryMode {
    pub fn new(session: Session, engine: Option<Arc<Engine>>) -> HistoryMode {
        HistoryMode {
            session,
            engine,
            entries: HashMap::new(),
            items: Vec::new(),
            summaries: HashMap::new(),
            sources: HashMap::new(),
            preview: None,
            worker: None,
            retired: Vec::new(),
            hold: false,
            readouts: Readouts::default(),
            texts: 0,
            counted: String::new(),
        }
    }

    /// Reads the history from the engine; returns it as the session lists it.
    pub fn load(&mut self) -> Vec<ItemInfo> {
        let Some(engine) = &self.engine else { return Vec::new() };
        let snap = engine.snapshot();
        self.readouts = snap.readouts;
        self.entries = snap.pinned.iter().chain(&snap.normal).map(|e| (e.id(), e.clone())).collect();
        self.items = snap
            .pinned
            .iter()
            .chain(&snap.normal)
            .map(|e| ItemInfo { id: e.id(), kind: e.kind(), zone: e.zone() })
            .collect();
        if let Some(w) = &self.worker {
            w.send(Job::Items(self.kinds()));
        }
        self.items.clone()
    }

    fn kinds(&self) -> Vec<(ItemId, Kind)> {
        self.items.iter().map(|i| (i.id, i.kind)).collect()
    }

    /// Starts the worker for a summon.
    pub fn start_worker(&mut self, hwnd: isize, msg: u32) {
        self.stop_worker();
        let Some(engine) = self.engine.clone() else { return };
        match Worker::start(engine, self.kinds(), hwnd, msg) {
            Some(w) => self.worker = Some(w),
            None => log("history: the search worker could not be started"),
        }
    }

    /// At a hide: the worker goes, and with it the index; the rows' and the preview's content is dropped.
    pub fn release(&mut self) {
        self.stop_worker();
        self.summaries.clear();
        self.summaries.shrink_to_fit();
        self.preview = None;
        self.sources.clear();
        self.hold = false;
    }

    fn stop_worker(&mut self) {
        if let Some(w) = self.worker.take() {
            self.retired.retain(|t| !t.is_finished());
            self.retired.push(w.stop());
        }
    }

    /// Joins every worker; at the end of the program, before the engine stops.
    pub fn shutdown(&mut self) {
        self.stop_worker();
        for t in self.retired.drain(..) {
            let _ = t.join();
        }
    }

    pub fn send(&self, job: Job) {
        if let Some(w) = &self.worker {
            w.send(job);
        }
    }

    /// The answers the worker has posted.
    pub fn answers(&self) -> Vec<Answer> {
        self.worker.as_ref().map(|w| w.rx.try_iter().collect()).unwrap_or_default()
    }

    /// The summaries of these items, read from the engine when not known yet.
    pub fn ensure_summaries(&mut self, ids: &[ItemId]) {
        let missing: Vec<ItemId> = ids.iter().copied().filter(|id| !self.summaries.contains_key(id)).collect();
        if missing.is_empty() {
            return;
        }
        let Some(engine) = &self.engine else { return };
        for (id, s) in missing.iter().zip(engine.summaries(missing.clone())) {
            let s = match s {
                RowSummary::Text(t) => Summary::Text(t),
                RowSummary::Image(i) => match Picture::from_straight_bgra(i.width(), i.height(), i.pixels()) {
                    Some(picture) => Summary::Image { picture, width: i.width(), height: i.height() },
                    None => Summary::Unavailable,
                },
                RowSummary::Files { name, first, paths } => Summary::Files { name, first, paths },
                RowSummary::Unavailable => Summary::Unavailable,
            };
            self.summaries.insert(*id, s);
        }
    }

    pub fn source_name(&mut self, id: SourceId) -> Option<String> {
        if id == SourceId::UNKNOWN {
            return None;
        }
        if let Some(n) = self.sources.get(&id) {
            return n.clone();
        }
        let n = self.engine.as_ref().and_then(|e| e.source_name(id));
        self.sources.insert(id, n.clone());
        n
    }

    /// The selected item when it is not the one the preview shows: the preview starts over for it. `pane` is the
    /// preview pane's size in pixels; `None` without a pane. A picture is scaled to the pane it was read for: when
    /// the pane has another size now (the window is on a monitor of another scale), it is read again; a text is kept.
    pub fn preview_wanted(&mut self, pane: Option<(u32, u32)>) -> Option<(ItemId, (u32, u32))> {
        let selected = self.session.view().selected_id();
        let pane = pane?;
        match (selected, &self.preview) {
            (None, _) => {
                self.preview = None;
                None
            }
            (Some(id), Some((shown, at, doc))) if *shown == id && (*at == pane || !doc.sized()) => None,
            (Some(id), _) => {
                let info = self.info(id);
                self.preview = Some((id, pane, Doc::Waiting { info }));
                Some((id, pane))
            }
        }
    }

    /// Source, time of last use, and size (REQ-263).
    fn info(&mut self, id: ItemId) -> String {
        let Some(e) = self.entries.get(&id).cloned() else { return String::new() };
        let source = self.source_name(e.source()).unwrap_or_else(|| tr!("未知来源", "Unknown source").into());
        let size = match e.measure() {
            Measure::Text { .. } => String::new(),
            Measure::Image { width, height } => format!("{width} × {height}"),
            Measure::Files { files, folders, unknown } => trf!(zh: ("{} 个路径", files + folders + unknown), en: ("{}", lang::count(files + folders + unknown, "path", "paths"))),
        };
        let mut parts = vec![source, ago(now(), e.last_used())];
        if !size.is_empty() {
            parts.push(size);
        }
        parts.join("  ·  ")
    }

    /// The worker's preview of `id`, read for a pane of `pane` pixels: shown when that is still what the preview
    /// waits for. True when the preview found a text damaged: the engine has removed it, and the user is to be told
    /// (REQ-243), even when the list has already followed the removal and the preview wants another item.
    pub fn preview_read(&mut self, id: ItemId, pane: (u32, u32), preview: Preview) -> bool {
        let wanted = self.preview.as_ref().is_some_and(|(p, at, _)| *p == id && *at == pane);
        if matches!(preview, Preview::Damaged) {
            if wanted {
                self.preview = None;
            }
            self.summaries.remove(&id);
            return true;
        }
        if !wanted {
            return false;
        }
        let mut info = self.info(id);
        let kind = self.entries.get(&id).map(|e| e.kind());
        let doc = match preview {
            Preview::Text { text, chars } => {
                info.push_str(&trf!(zh: ("  ·  {chars} 个字符"), en: ("  ·  {}", lang::count(chars, "character", "characters"))));
                let pieces = pieces(&text);
                Doc::Lines { info, lines: self.lines(text, pieces) }
            }
            Preview::Image { shown, .. } => match Picture::from_straight_bgra(shown.width(), shown.height(), shown.pixels()) {
                Some(picture) => Doc::Picture { info, picture, width: shown.width(), height: shown.height() },
                None => Doc::Unavailable { info, text: tr!("图片不可用", "Image not available") },
            },
            Preview::Files(paths) => {
                let mut body = String::new();
                let mut pieces = Vec::with_capacity(paths.len());
                for (p, exists) in paths {
                    let start = body.len();
                    body.push_str(&p.path);
                    body.push_str(match p.kind {
                        PathKind::File => tr!("（文件）", " (file)"),
                        PathKind::Folder => tr!("（文件夹）", " (folder)"),
                        PathKind::Unknown => "",
                    });
                    if !exists {
                        body.push_str(tr!("（已失效）", " (missing)"));
                    }
                    pieces.push(start..body.len());
                }
                Doc::Lines { info, lines: self.lines(body, pieces) }
            }
            Preview::Unavailable => {
                // The row read again: an image found damaged here shows 图片不可用 in its row too (REQ-243).
                self.summaries.remove(&id);
                Doc::Unavailable { info, text: if kind == Some(Kind::Image) { tr!("图片不可用", "Image not available") } else { tr!("内容不可用", "Content not available") } }
            }
            // Handled above.
            Preview::Damaged => return true,
        };
        self.preview = Some((id, pane, doc));
        false
    }

    /// A take of `id` was refused for `refusal`. A picture found unavailable by the take's check shows the
    /// placeholder in its row at once, as a preview that finds it does (REQ-243).
    pub fn take_refused(&mut self, id: ItemId, refusal: Refusal) {
        if refusal == Refusal::ImageUnavailable {
            self.summaries.remove(&id);
        }
    }

    /// A text for the window's preview pane, under a number of its own.
    fn lines(&mut self, body: String, pieces: Vec<Range<usize>>) -> Lines {
        self.texts += 1;
        Lines { token: self.texts, body: body.into(), pieces: pieces.into() }
    }

    /// What one frame of the history window draws; `None` before the first summon.
    pub fn scene(&mut self) -> Option<Scene> {
        let layout = self.session.layout()?;
        let dpi = layout.dpi.0;
        let view = self.session.view().clone();
        let on_screen: Vec<usize> = (view.top..view.rows.len()).take(layout.rows as usize).collect();
        let ids: Vec<ItemId> = on_screen.iter().map(|&k| view.rows[k].id).filter(|id| !self.summaries.contains_key(id)).collect();
        self.ensure_summaries(&ids);
        let now = now();
        let mut rows = Vec::with_capacity(on_screen.len());
        for &k in &on_screen {
            let row = &view.rows[k];
            let Some(entry) = self.entries.get(&row.id).cloned() else { continue };
            let source = self.source_name(entry.source()).unwrap_or_else(|| tr!("未知来源", "Unknown source").into());
            let (text, thumb) = row_text(row.text.as_ref(), self.summaries.get(&row.id), &entry, &layout, dpi);
            rows.push(Row {
                id: row.id.0,
                selected: view.selected == Some(k),
                kind: kind_mark(row.kind),
                text,
                thumb,
                detail: format!("{source}  ·  {}", ago(now, entry.last_used())),
                pinned: row.zone == Zone::Pinned,
                rule_above: row.zone == Zone::Normal && k > 0 && view.rows[k - 1].zone == Zone::Pinned,
            });
        }
        let empty = view.status.map(|s| status_text(s).to_string());
        let pane = preview_pane(&layout);
        let preview = layout.preview.map(|_| match &self.preview {
            None => PreviewScene { info: String::new(), body: PreviewBody::Waiting },
            // A picture scaled for a pane of another size is not drawn in this one: the pane waits for its own.
            Some((_, at, doc @ Doc::Picture { .. })) if Some(*at) != pane => PreviewScene { info: doc.info().to_string(), body: PreviewBody::Waiting },
            Some((_, _, doc)) => PreviewScene { info: doc.info().to_string(), body: paint_body(doc, dpi) },
        });
        // Until the answer to a new query comes the rows are the last one's, and so is what is said of them.
        if !self.session.searching() {
            let pinned = self.items.iter().filter(|i| i.zone == Zone::Pinned).count();
            let narrowed = view.filter != Filter::All || Query::parse(self.session.text()).is_some();
            self.counted = count_text(self.items.len(), pinned, narrowed.then_some(view.rows.len()));
        }
        let hints = hints(self.session.settings().take, view.selected.and_then(|s| view.rows.get(s)).map(|r| r.zone), self.items.is_empty());
        let extent = Extent { top: view.top, shown: on_screen.len(), total: view.rows.len() };
        let chips = Filter::ORDER.iter().map(|f| (filter_label(*f), *f == view.filter)).collect();
        Some(Scene { chips, rows, extent, empty, preview, status: self.counted.clone(), hints })
    }

    /// Test builds only: the history's lines of the state file the desktop tests read.
    #[cfg(feature = "desktop-tests")]
    pub fn test_lines(&mut self) -> String {
        let mut out = String::new();
        let Some(layout) = self.session.layout() else { return out };
        let dpi = layout.dpi.0;
        let view = self.session.view().clone();
        let filter = format!("{:?}", view.filter);
        out.push_str(&format!("htext\t{}\n", self.session.text()));
        out.push_str(&format!("hsearching\t{}\n", u8::from(self.session.searching())));
        out.push_str(&format!("hfilter\t{filter}\n"));
        out.push_str(&format!("hselected\t{}\n", view.selected.map_or("-".to_string(), |s| s.to_string())));
        out.push_str(&format!("htop\t{}\n", view.top));
        out.push_str(&format!("hstatus\t{}\n", view.status.map_or("-", status_text)));
        let r = self.readouts;
        out.push_str(&format!("hreadouts\t{}\t{}\t{}\t{}\t{}\n", r.total, r.text, r.image, r.files, r.pinned));
        if let Some(p) = self.session.placement() {
            out.push_str(&format!(
                "hplace\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
                p.monitor,
                p.x,
                p.y,
                p.width,
                p.max_height,
                layout.rows,
                u8::from(layout.preview.is_some())
            ));
        }
        let shown: Vec<ItemId> = view.rows.iter().take(64).map(|r| r.id).collect();
        self.ensure_summaries(&shown);
        for row in view.rows.iter().take(64) {
            let Some(entry) = self.entries.get(&row.id).cloned() else { continue };
            let (text, thumb) = row_text(row.text.as_ref(), self.summaries.get(&row.id), &entry, &layout, dpi);
            let marks: Vec<String> = text.marks.iter().map(|m| m.to_string()).collect();
            let source = self.source_name(entry.source()).unwrap_or_else(|| tr!("未知来源", "Unknown source").into());
            out.push_str(&format!(
                "hrow\t{}\t{:?}\t{}\t{}\t{}\t{}\n",
                kind_mark(row.kind),
                row.zone,
                text.text.replace(['\t', '\n', '\r'], " "),
                marks.join(","),
                u8::from(thumb.is_some()),
                source.replace('\t', " ")
            ));
        }
        match &self.preview {
            None => out.push_str("hpreview\t-\n"),
            Some((id, _, doc)) => {
                let what = match doc {
                    Doc::Lines { lines, .. } => {
                        let shown: Vec<String> = lines.pieces.iter().take(20).map(|r| lines.body[r.clone()].replace('\t', " ")).collect();
                        format!("lines\t{}\t{}", lines.pieces.len(), shown.join(" | "))
                    }
                    Doc::Picture { width, height, .. } => format!("picture\t{width}\t{height}"),
                    Doc::Waiting { .. } => "waiting".into(),
                    Doc::Unavailable { text, .. } => format!("unavailable\t{text}"),
                };
                out.push_str(&format!("hpreview\t{}\t{}\t{what}\n", id.0, doc.info()));
                if let Doc::Lines { lines, .. } = doc {
                    // The pieces of a long preview and the last piece's length in code units. Where the view is
                    // scrolled to is the window's own.
                    let last = lines.pieces.last().map_or(0, |r| lines.body[r.clone()].encode_utf16().count());
                    out.push_str(&format!("hscroll\t0\t{}\t{last}\n", lines.pieces.len()));
                }
            }
        }
        out
    }
}

fn paint_body(doc: &Doc, dpi: u32) -> PreviewBody {
    match doc {
        Doc::Lines { lines, .. } => PreviewBody::Lines(lines.clone()),
        Doc::Picture { picture, width, height, .. } => {
            let s = 96.0 / dpi as f32;
            PreviewBody::Picture(picture.clone(), *width as f32 * s, *height as f32 * s)
        }
        Doc::Waiting { .. } => PreviewBody::Waiting,
        Doc::Unavailable { text, .. } => PreviewBody::Unavailable(text.to_string()),
    }
}

/// A row's text and thumbnail: the search's row text when it gave one (REQ-270), else the summary.
fn row_text(hit: Option<&RowText>, summary: Option<&Summary>, entry: &Entry, layout: &Layout, dpi: u32) -> (Marked, Option<(Picture, f32, f32)>) {
    if let Some(t) = hit {
        let suffix = match (summary, entry.measure()) {
            (_, Measure::Files { files, folders, unknown }) if files + folders + unknown > 1 => files_suffix(None, files, folders, unknown),
            (Some(Summary::Files { first, .. }), Measure::Files { .. }) => files_suffix(Some(*first), 0, 0, 0),
            _ => String::new(),
        };
        let mut m = marked(t);
        m.text.push_str(&suffix);
        return (m, None);
    }
    match (summary, entry.measure()) {
        (Some(Summary::Text(t)), _) => (marked(t), None),
        (Some(Summary::Image { picture, width: pw, height: ph }), Measure::Image { width, height }) => {
            let (w, h) = layout.thumbnail_size(*pw, *ph);
            let s = 96.0 / dpi as f32;
            (Marked { text: format!("{width} × {height}"), marks: Vec::new() }, Some((picture.clone(), w as f32 * s, h as f32 * s)))
        }
        (Some(Summary::Files { name, first, paths }), Measure::Files { files, folders, unknown }) => {
            let mut m = marked(name);
            let suffix = if *paths > 1 { files_suffix(None, files, folders, unknown) } else { files_suffix(Some(*first), 0, 0, 0) };
            m.text.push_str(&suffix);
            (m, None)
        }
        (Some(Summary::Unavailable), Measure::Image { .. }) => (Marked { text: tr!("图片不可用", "Image not available").into(), marks: Vec::new() }, None),
        (Some(Summary::Unavailable), _) => (Marked { text: tr!("内容不可用", "Content not available").into(), marks: Vec::new() }, None),
        _ => (Marked::default(), None),
    }
}

/// A row text as the window marks it: an ellipsis mark where the text is cut (REQ-260, REQ-270), the marked
/// characters as indices.
pub fn marked(t: &RowText) -> Marked {
    let lead = u32::from(t.cut_before);
    let mut text = String::with_capacity(t.text.len() + 6);
    if t.cut_before {
        text.push('…');
    }
    text.push_str(&t.text);
    if t.cut_after {
        text.push('…');
    }
    let marks = t.marks.iter().flat_map(|r| r.clone()).map(|i| i + lead).collect();
    Marked { text, marks }
}

/// What a file row says after the first path's name (REQ-262): one path, whether it is a file or a folder (an
/// unknown kind says nothing); several, how many files and folders, a count of 0 left out.
pub fn files_suffix(single: Option<PathKind>, files: u32, folders: u32, unknown: u32) -> String {
    match single {
        Some(PathKind::File) => tr!("（文件）", " (file)").into(),
        Some(PathKind::Folder) => tr!("（文件夹）", " (folder)").into(),
        Some(PathKind::Unknown) => String::new(),
        None => {
            let mut parts = Vec::new();
            if files > 0 {
                parts.push(trf!(zh: ("{files} 个文件"), en: ("{}", lang::count(files, "file", "files"))));
            }
            if folders > 0 {
                parts.push(trf!(zh: ("{folders} 个文件夹"), en: ("{}", lang::count(folders, "folder", "folders"))));
            }
            let n = files + folders + unknown;
            if parts.is_empty() {
                trf!(zh: ("  等 {n} 项"), en: ("  ·  {} in total", lang::count(n, "item", "items")))
            } else {
                trf!(zh: ("  等 {n} 项：{}", parts.join("，")), en: ("  ·  {} in total: {}", lang::count(n, "item", "items"), parts.join(", ")))
            }
        }
    }
}

/// The time of last use as the row shows it (REQ-259; the format is the implementation's).
pub fn ago(now: Time, then: Time) -> String {
    let minutes = (now.0 - then.0).max(0) / 60_000;
    match minutes {
        0 => tr!("刚刚", "just now").into(),
        1..=59 => trf!("{minutes} 分钟前", "{minutes} min ago"),
        60..=1_439 => trf!("{} 小时前", "{} h ago", minutes / 60),
        _ => trf!(zh: ("{} 天前", minutes / 1_440), en: ("{} ago", lang::count(minutes / 1_440, "day", "days"))),
    }
}

fn now() -> Time {
    Time(SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0))
}

/// The preview's lines: the text split at its line breaks (CR LF, CR, LF and REQ-260's other five), each line in
/// pieces of at most [`PIECE_UNITS`] UTF-16 units, never inside a character (S6). Byte ranges of `text`.
pub fn pieces(text: &str) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut units = 0;
    let mut chars = text.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        if matches!(c, '\r' | '\n' | '\u{0B}' | '\u{0C}' | '\u{85}' | '\u{2028}' | '\u{2029}') {
            out.push(start..i);
            let mut next = i + c.len_utf8();
            if c == '\r' && chars.peek().is_some_and(|(_, n)| *n == '\n') {
                chars.next();
                next += 1;
            }
            start = next;
            units = 0;
            continue;
        }
        if units + c.len_utf16() > PIECE_UNITS {
            out.push(start..i);
            start = i;
            units = 0;
        }
        units += c.len_utf16();
    }
    out.push(start..text.len());
    out
}

pub fn kind_mark(kind: Kind) -> &'static str {
    match kind {
        Kind::Text => tr!("文本", "Text"),
        Kind::Image => tr!("图片", "Image"),
        Kind::Files => tr!("文件", "Files"),
    }
}

pub fn filter_label(f: Filter) -> &'static str {
    match f {
        Filter::All => tr!("全部", "All"),
        Filter::Text => tr!("文本", "Text"),
        Filter::Image => tr!("图片", "Images"),
        Filter::Files => tr!("文件", "Files"),
    }
}

/// What the list area says without a row (REQ-256, REQ-271).
pub fn status_text(s: Status) -> &'static str {
    match s {
        Status::Empty => tr!("剪贴板历史为空", "The clipboard history is empty"),
        Status::NoMatch => tr!("没有匹配的历史项", "No matching history items"),
    }
}

/// What the status line says of the history: `found` is how many rows a query or a type filter left.
fn count_text(all: usize, pinned: usize, found: Option<usize>) -> String {
    match (found, pinned) {
        (Some(n), _) => trf!("找到 {n} 条，共 {all} 条", "{n} of {all} found"),
        (None, 0) => trf!(zh: ("共 {all} 条"), en: ("{}", lang::count(all, "item", "items"))),
        (None, _) => trf!(zh: ("共 {all} 条，置顶 {pinned} 条"), en: ("{}, {pinned} pinned", lang::count(all, "item", "items"))),
    }
}

/// The keys the status line names, the most used first: what Enter does by the preferences and the other way to take,
/// then what acts on the highlighted item, which is in `zone`. Without an item there is only the filter to change, and
/// with an empty history nothing.
fn hints(take: TakeMode, zone: Option<Zone>, empty: bool) -> Vec<(&'static str, &'static str)> {
    let mut hints = Vec::new();
    if let Some(zone) = zone {
        hints.extend(match take {
            TakeMode::Paste => [("Enter", tr!("粘贴", "Paste")), (MenuItem::CopyOnly.key_label(), tr!("仅复制", "Copy only"))],
            TakeMode::CopyOnly => [("Enter", tr!("仅复制", "Copy only")), (MenuItem::Paste.key_label(), tr!("粘贴", "Paste"))],
        });
        hints.push(match zone {
            Zone::Pinned => (MenuItem::Unpin.key_label(), tr!("取消置顶", "Unpin")),
            Zone::Normal => (MenuItem::Pin.key_label(), tr!("置顶", "Pin")),
        });
        hints.push((MenuItem::Delete.key_label(), tr!("删除", "Delete")));
    }
    if !empty {
        hints.push(("Tab", tr!("切换类型", "Switch type")));
    }
    hints
}

// ------------------------------------------------------------------------------------------------ worker

pub enum Job {
    /// The history changed: the index is built again before the next search.
    Items(Vec<(ItemId, Kind)>),
    Search(Request),
    Preview { id: ItemId, pane: (u32, u32) },
}

pub enum Answer {
    Found { generation: u64, hits: Vec<Hit> },
    /// The preview of `id` read for a pane of `pane` pixels.
    Preview { id: ItemId, pane: (u32, u32), preview: Preview },
}

/// The `clip-search` thread of one summon.
pub struct Worker {
    tx: Sender<Job>,
    rx: Receiver<Answer>,
    thread: JoinHandle<()>,
}

impl Worker {
    fn start(engine: Arc<Engine>, items: Vec<(ItemId, Kind)>, hwnd: isize, msg: u32) -> Option<Worker> {
        let (tx, jobs) = mpsc::channel();
        let (out, rx) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("clip-search".into())
            .spawn(move || {
                let mut w = Work { engine, items, index: None, out, hwnd, msg };
                while let Ok(first) = jobs.recv() {
                    let mut batch = vec![first];
                    batch.extend(jobs.try_iter());
                    if guarded("history worker", || w.run(batch)).is_none() {
                        log("history worker: a job failed");
                    }
                }
            })
            .ok()?;
        Some(Worker { tx, rx, thread })
    }

    fn send(&self, job: Job) {
        let _ = self.tx.send(job);
    }

    /// Ends the thread after the job it is on; its handle, to join later.
    fn stop(self) -> JoinHandle<()> {
        drop(self.tx);
        self.thread
    }
}

struct Work {
    engine: Arc<Engine>,
    items: Vec<(ItemId, Kind)>,
    index: Option<FastIndex>,
    out: Sender<Answer>,
    hwnd: isize,
    msg: u32,
}

/// The worker reads a search name the index does not keep from the engine.
struct Names<'a>(&'a Engine);

impl NameSource for Names<'_> {
    fn read(&mut self, id: ItemId, name: usize, piece: &mut dyn FnMut(&str) -> bool) -> bool {
        match self.0.search_name(id, name) {
            Some(s) => {
                piece(&s);
                true
            }
            None => false,
        }
    }
}

impl Work {
    /// Of several jobs waiting, only the newest of each kind matters (REQ-272): the preview first, so moving
    /// the highlight is not held up by a search.
    fn run(&mut self, batch: Vec<Job>) {
        let (mut search, mut preview) = (None, None);
        for job in batch {
            match job {
                Job::Items(items) => {
                    self.items = items;
                    self.index = None;
                }
                Job::Search(r) => search = Some(r),
                Job::Preview { id, pane } => preview = Some((id, pane)),
            }
        }
        if let Some((id, pane)) = preview {
            let p = self.engine.preview(id, pane);
            self.answer(Answer::Preview { id, pane, preview: p });
        }
        if let Some(r) = search {
            let hits = self.search(&r);
            self.answer(Answer::Found { generation: r.generation, hits });
        }
    }

    fn answer(&self, a: Answer) {
        if self.out.send(a).is_ok() {
            // SAFETY: posting to a window of this process; a window that is gone just loses the message.
            unsafe {
                let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                    Some(windows::Win32::Foundation::HWND(self.hwnd as *mut _)),
                    self.msg,
                    windows::Win32::Foundation::WPARAM(0),
                    windows::Win32::Foundation::LPARAM(0),
                );
            }
        }
    }

    /// The fast index of plan 1.5 over the history in zone order, built from the search names.
    fn build(&self) -> FastIndex {
        let mut all = Vec::with_capacity(self.items.len());
        for chunk in self.items.chunks(NAMES_PER_CALL) {
            let names = self.engine.search_names(chunk.iter().map(|(id, _)| *id).collect());
            for ((id, kind), names) in chunk.iter().zip(names) {
                all.push(Item { id: *id, kind: *kind, names });
            }
        }
        FastIndex::build(&all, Caps::PLAN)
    }

    fn search(&mut self, r: &Request) -> Vec<Hit> {
        let Some(q) = Query::parse(&r.query) else {
            return self.items.iter().filter(|(_, k)| r.filter.admits(*k)).map(|(id, _)| Hit { id: *id, text: None }).collect();
        };
        if self.index.is_none() {
            self.index = Some(self.build());
        }
        let Some(index) = &self.index else { return Vec::new() };
        let mut m = Matcher::new();
        let mut cost = Cost::default();
        let mut src = Names(&self.engine);
        let found = index.search(Some(&q), r.filter, &mut src, &mut m, &mut cost);
        found
            .into_iter()
            .enumerate()
            .map(|(k, f)| {
                let text = match f.name {
                    Some(n) if k < ROW_TEXTS => index.marks(&q, f.item, n, &mut src, &mut m).and_then(|marks| self.engine.hit_row(f.id, n, marks)),
                    _ => None,
                };
                Hit { id: f.id, text }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn req_259_the_time_of_last_use_reads_as_how_long_ago() {
        let t = |m: i64| Time(m * 60_000);
        assert_eq!(ago(t(10), t(10)), "刚刚");
        assert_eq!(ago(t(10), t(9)), "1 分钟前");
        assert_eq!(ago(t(100), t(41)), "59 分钟前");
        assert_eq!(ago(t(100), t(40)), "1 小时前");
        assert_eq!(ago(t(3_000), t(1_561)), "23 小时前");
        assert_eq!(ago(t(3_000), t(1_560)), "1 天前");
        // A time ahead of the clock (the clock was set back) reads as now.
        assert_eq!(ago(t(1), t(5)), "刚刚");
    }

    #[test]
    fn the_status_line_counts_what_was_found() {
        assert_eq!(count_text(128, 0, None), "共 128 条");
        assert_eq!(count_text(128, 2, None), "共 128 条，置顶 2 条");
        assert_eq!(count_text(128, 2, Some(0)), "找到 0 条，共 128 条");
    }

    /// The status line names the keys that do something now, and Enter by what the preferences make it do (REQ-278).
    #[test]
    fn req_277_the_status_line_names_the_keys_that_act_now() {
        let keys = |h: &[(&'static str, &'static str)]| h.iter().map(|(k, d)| format!("{k} {d}")).collect::<Vec<_>>();
        assert_eq!(
            keys(&hints(TakeMode::Paste, Some(Zone::Normal), false)),
            ["Enter 粘贴", "Shift+Enter 仅复制", "Ctrl+P 置顶", "Ctrl+D 删除", "Tab 切换类型"]
        );
        assert_eq!(
            keys(&hints(TakeMode::CopyOnly, Some(Zone::Pinned), false)),
            ["Enter 仅复制", "Ctrl+Enter 粘贴", "Ctrl+P 取消置顶", "Ctrl+D 删除", "Tab 切换类型"]
        );
        assert_eq!(keys(&hints(TakeMode::Paste, None, false)), ["Tab 切换类型"]);
        assert!(hints(TakeMode::Paste, None, true).is_empty());
    }

    #[test]
    fn req_262_a_file_row_says_what_its_paths_are() {
        assert_eq!(files_suffix(Some(PathKind::File), 0, 0, 0), "（文件）");
        assert_eq!(files_suffix(Some(PathKind::Folder), 0, 0, 0), "（文件夹）");
        assert_eq!(files_suffix(Some(PathKind::Unknown), 0, 0, 0), "");
        assert_eq!(files_suffix(None, 2, 1, 0), "  等 3 项：2 个文件，1 个文件夹");
        assert_eq!(files_suffix(None, 3, 0, 0), "  等 3 项：3 个文件");
        assert_eq!(files_suffix(None, 0, 2, 1), "  等 3 项：2 个文件夹");
        assert_eq!(files_suffix(None, 0, 0, 2), "  等 2 项");
    }

    #[test]
    fn req_260_req_270_a_cut_row_text_has_its_ellipsis_marks_and_the_marks_move_with_them() {
        let t = RowText { text: "abcdef".into(), marks: vec![1..3, 4..5], cut_before: true, cut_after: true };
        let m = marked(&t);
        assert_eq!(m.text, "…abcdef…");
        assert_eq!(m.marks, vec![2, 3, 5]);
        let t = RowText { text: "abc".into(), marks: vec![0..1, 2..3], cut_before: false, cut_after: false };
        assert_eq!(marked(&t), Marked { text: "abc".into(), marks: vec![0, 2] });
    }

    #[test]
    fn req_263_the_preview_keeps_every_line_break_and_cuts_long_lines_into_pieces() {
        let text = "a\r\nb\rc\nd\u{0B}e\u{0C}f\u{85}g\u{2028}h\u{2029}i\n";
        let lines: Vec<&str> = pieces(text).into_iter().map(|r| &text[r]).collect();
        assert_eq!(lines, vec!["a", "b", "c", "d", "e", "f", "g", "h", "i", ""]);
        // Indentation and tabs stay.
        let text = "  x\n\ty";
        let lines: Vec<&str> = pieces(text).into_iter().map(|r| &text[r]).collect();
        assert_eq!(lines, vec!["  x", "\ty"]);
        // A long line: pieces of 4,096 units, a pair never split.
        let long = format!("{}{}", "x".repeat(PIECE_UNITS - 1), "😀".repeat(3));
        let p: Vec<&str> = pieces(&long).into_iter().map(|r| &long[r]).collect();
        assert_eq!(p.len(), 2);
        assert_eq!(p[0].encode_utf16().count(), PIECE_UNITS - 1);
        assert_eq!(p[1], "😀😀😀");
        let all = "y".repeat(2 * PIECE_UNITS + 1);
        let n: Vec<usize> = pieces(&all).into_iter().map(|r| r.len()).collect();
        assert_eq!(n, vec![PIECE_UNITS, PIECE_UNITS, 1]);
    }

    struct Allow;
    impl ft_common::summon::SummonGate for Allow {
        fn allows_summon(&self) -> bool {
            true
        }
    }

    /// REQ-243, CI-10: a text the preview found damaged is told to the user even when the list has already
    /// followed its removal and the preview waits for another item; that item's preview is kept.
    #[test]
    fn req_243_a_damaged_text_is_told_even_after_the_list_moved_on() {
        let settings = ft_clip_core::session::Settings {
            take: ft_clip_core::settings::TakeMode::Paste,
            position: ft_common::summon::SummonPosition::PointerMonitor,
            hotkey: ft_common::summon::Hotkey::DEFAULT,
        };
        let mut h = HistoryMode::new(Session::new(settings, Vec::new(), None, Box::new(Allow)), None);
        let (damaged, next) = (ItemId(1), ItemId(2));
        let pane = (300, 200);
        h.preview = Some((next, pane, Doc::Waiting { info: String::new() }));
        assert!(h.preview_read(damaged, pane, Preview::Damaged), "the notice is due");
        assert!(matches!(h.preview, Some((id, _, Doc::Waiting { .. })) if id == next), "the other item's preview stays");
        // The answer for the item the preview wants clears it.
        assert!(h.preview_read(next, pane, Preview::Damaged));
        assert!(h.preview.is_none());
        // A picture refused by a take shows the placeholder at once: its summary is read again (REQ-243).
        let row = || Summary::Text(RowText { text: "x".into(), marks: Vec::new(), cut_before: false, cut_after: false });
        h.summaries.insert(damaged, row());
        h.summaries.insert(next, row());
        h.take_refused(damaged, Refusal::ClipboardBusy);
        assert!(h.summaries.contains_key(&damaged), "another refusal keeps the row");
        h.take_refused(damaged, Refusal::ImageUnavailable);
        assert!(!h.summaries.contains_key(&damaged) && h.summaries.contains_key(&next));
        // Any other stale answer is dropped.
        h.preview = Some((next, pane, Doc::Waiting { info: String::new() }));
        assert!(!h.preview_read(damaged, pane, Preview::Unavailable));
        assert!(matches!(h.preview, Some((_, _, Doc::Waiting { .. }))));
    }

    /// REQ-258, REQ-276, REQ-278: a press on a row is a press on the item that was drawn there. The list may change
    /// between the frame and the press being handled: the item is found where it is now, and an item that is gone
    /// takes the press with it.
    #[test]
    fn a_press_on_a_row_follows_its_item_through_a_change_of_the_list() {
        let row = |id| ft_clip_core::session::Row { id: ItemId(id), kind: Kind::Text, zone: Zone::Normal, text: None };
        // The frame showed 7 over 8. Before the press is handled, 9 is collected and comes first, and 8 is deleted.
        let view = View { rows: vec![row(9), row(7)], ..View::default() };
        assert_eq!(row_of(&view, ItemId(7)), Some(1), "the item pressed on, not the one now in its place");
        assert_eq!(row_of(&view, ItemId(8)), None, "gone: the press takes nothing");
        assert_eq!(row_of(&View::default(), ItemId(7)), None);
    }

    /// REQ-263, WIN-202: a picture is scaled to the pane it was read for. When the window comes to a monitor of
    /// another scale the pane has another size in pixels: the picture is read again for it, an answer for the old
    /// size is dropped, and nothing scaled for the other size is drawn meanwhile. A text is kept.
    #[test]
    fn req_263_a_preview_picture_is_for_the_pane_it_was_scaled_to() {
        use ft_clip_core::content::{Alpha, ImageBody};
        use ft_clip_core::session::Event;
        use ft_common::placement::{Dpi, MonitorInfo, PlaceInput, PointPx, RectPx};
        let settings = ft_clip_core::session::Settings {
            take: ft_clip_core::settings::TakeMode::Paste,
            position: ft_common::summon::SummonPosition::PointerMonitor,
            hotkey: ft_common::summon::Hotkey::DEFAULT,
        };
        let monitor = |left: i32, dpi: u32| {
            let bounds = RectPx { left, top: 0, right: left + 1920, bottom: 1080 };
            MonitorInfo { primary: left == 0, bounds, work: bounds, dpi: Dpi(dpi) }
        };
        let mut h = HistoryMode::new(Session::new(settings, vec![monitor(0, 144), monitor(1920, 96)], None, Box::new(Allow)), None);
        let id = ItemId(1);
        h.session.handle(Event::HistoryChanged(vec![ItemInfo { id, kind: Kind::Image, zone: Zone::Normal }]));
        h.session.handle(Event::Hotkey { focused: false, at: PlaceInput { pointer_monitor: 0, foreground_monitor: 0 } });
        let pane = |h: &HistoryMode| h.session.layout().as_ref().and_then(preview_pane).expect("a pane");
        let picture = |w: u32, h: u32| Preview::Image { shown: ImageBody::new(w, h, vec![0; (w * h * 4) as usize], Alpha::Padding).expect("a picture"), width: 1920, height: 1080 };
        let drawn = |h: &mut HistoryMode| h.scene().and_then(|s| s.preview).map(|p| p.body);

        let at_150 = pane(&h);
        assert_eq!(h.preview_wanted(Some(at_150)), Some((id, at_150)));
        assert!(!h.preview_read(id, at_150, picture(30, 21)));
        assert_eq!(h.preview_wanted(Some(at_150)), None, "shown, for this pane");
        assert!(matches!(drawn(&mut h), Some(PreviewBody::Picture(_, w, he)) if (w, he) == (20.0, 14.0)), "30 x 21 pixels at 150%");

        // Dragged to the monitor at 100%.
        h.session.handle(Event::DragEnded { top_left: PointPx { x: 2000, y: 100 }, monitor: 1, moved: true });
        let at_100 = pane(&h);
        assert_ne!(at_100, at_150);
        assert!(matches!(drawn(&mut h), Some(PreviewBody::Waiting)), "the picture scaled for 150% is not drawn at 100%");
        assert_eq!(h.preview_wanted(Some(at_100)), Some((id, at_100)), "read again for this pane");
        assert!(!h.preview_read(id, at_150, picture(30, 21)));
        assert!(matches!(h.preview, Some((_, _, Doc::Waiting { .. }))), "an answer for the other size is dropped");
        assert!(!h.preview_read(id, at_100, picture(20, 14)));
        assert!(matches!(drawn(&mut h), Some(PreviewBody::Picture(_, w, he)) if (w, he) == (20.0, 14.0)), "20 x 14 pixels at 100%");
        assert_eq!(h.preview_wanted(Some(at_100)), None);

        // A text does not depend on the pane's size: it stays, with where it is scrolled to.
        let lines = h.lines("x\ny".into(), vec![0..1, 2..3]);
        h.preview = Some((id, at_100, Doc::Lines { info: String::new(), lines }));
        assert_eq!(h.preview_wanted(Some(at_150)), None);
    }
}
