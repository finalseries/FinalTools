//! The selected file beside the results (14, section 2.6): when there is a place for it, which file is to be seen there and since
//! when, and what stands there without the plug-in that shows files. What a file looks like is that plug-in's
//! ([`super::plugins::Previewer`]); FinalTools never opens the file.
//!
//! The place comes with the first file that is selected and stays until the list goes, so the window does not change its size with
//! every arrow key. What is in it follows the selection as [`Pane`] says.

use std::fmt;

use ft_common::placement::{beside, with_preview};
use ft_launcher_core::files::FilePath;
use ft_launcher_core::placement::Placement;
use ft_launcher_core::settings::Settings;
use ft_ui::input_window::preview::{FileCard, Info, Offer, Preview, PreviewAct};
use windows::core::PCWSTR;
use windows::Win32::Foundation::FILETIME;
use windows::Win32::Storage::FileSystem::{GetFileAttributesExW, GetFileExInfoStandard, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL, WIN32_FILE_ATTRIBUTE_DATA};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE};
use windows::Win32::UI::Shell::{SHFormatDateTimeW, SHGetFileInfoW, SHFILEINFOW, SHGFI_TYPENAME, SHGFI_USEFILEATTRIBUTES};

use super::hosted::Window;
use super::plugins::{Previewer, Shows};
use super::*;
use crate::centre::plugins::{IndexNow, PluginsAct, PluginsNow};

/// The plug-in that shows files.
pub(super) const ID: &str = "preview";

/// How long a file is selected before it is read, and how long the one before it is seen at most (REQ-1436).
const WAIT: Duration = Duration::from_millis(150);
const LATEST: Duration = Duration::from_millis(500);
/// How long a plug-in that was put in place has until it is there to be used.
const SETTLES: Duration = Duration::from_secs(5);

// ---- what is in the place

/// A selected file. Results that are looked for again and name it again make no other of it.
#[derive(Clone, PartialEq, Eq)]
struct File {
    path: FilePath,
    name: String,
    folder: String,
    is_folder: bool,
}

/// Nothing of it is ever printed (SAFE-1404).
impl fmt::Debug for File {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.path.fmt(f)
    }
}

/// What is selected.
#[derive(Clone, Debug, PartialEq, Eq)]
enum At {
    /// There is no list, or nothing may stand beside it.
    Away,
    /// Something that is no file.
    Other,
    /// The same, while the files for the text that was just typed are still looked for.
    Between,
    File(File),
}

/// What the plug-in says of the file it was given last. `W` is its window.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Says<W> {
    Nothing,
    Window(W),
    Trouble(String),
}

/// What is seen in the place.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
enum View<W> {
    /// No file is selected.
    #[default]
    Nothing,
    /// A file is, and it is not yet time to say anything of it.
    Blank,
    Window(W),
    Reading(File),
    Trouble(File, String),
    /// The plug-in is not there to be used.
    Offer(File),
}

#[derive(Debug)]
struct Pane<W> {
    there: bool,
    view: View<W>,
    /// The selected file, and since when it is.
    file: Option<(File, Instant)>,
    /// What the plug-in was given last.
    given: Option<File>,
    /// Since when what is seen is not of the selected file.
    behind: Option<Instant>,
    /// Since when it is not known whether a file will be selected.
    unsure: Option<Instant>,
}

impl<W> Default for Pane<W> {
    fn default() -> Pane<W> {
        Pane { there: false, view: View::Nothing, file: None, given: None, behind: None, unsure: None }
    }
}

impl<W: Clone + PartialEq> Pane<W> {
    /// `here`: the plug-in is there to be used. Gives what it is to be told: another file, or that none is to be seen any more.
    fn turn(&mut self, at: At, here: bool, says: Says<W>, now: Instant) -> Option<Option<File>> {
        let passed = |since: Option<Instant>, how_long: Duration| since.is_some_and(|s| now >= s + how_long);
        let file = match at {
            At::Away => {
                let told = self.given.is_some().then_some(None);
                *self = Pane::default();
                return told;
            }
            At::Between if self.there => {
                self.unsure.get_or_insert(now);
                // Every letter would show nothing for a moment otherwise.
                if !passed(self.unsure, WAIT) && !passed(self.behind, LATEST) {
                    return None;
                }
                None
            }
            At::Between | At::Other => {
                self.unsure = None;
                None
            }
            At::File(f) => {
                self.unsure = None;
                Some(f)
            }
        };
        let Some(file) = file else {
            (self.file, self.behind, self.view) = (None, None, View::Nothing);
            return self.given.take().map(|_| None);
        };
        self.there = true;
        if self.file.as_ref().is_none_or(|(f, _)| *f != file) {
            self.file = Some((file.clone(), now));
            self.behind.get_or_insert(now);
        }
        if !here {
            (self.behind, self.view) = (None, View::Offer(file));
            return self.given.take().map(|_| None);
        }
        if matches!(self.view, View::Nothing | View::Offer(_)) {
            // It says something of no file, or of the plug-in that has come.
            self.view = View::Blank;
            self.behind = Some(now);
        }
        let mut told = None;
        if self.given.as_ref() == Some(&file) {
            let seen = match says {
                Says::Window(w) => Some(View::Window(w)),
                Says::Trouble(why) => Some(View::Trouble(file.clone(), why)),
                Says::Nothing => None,
            };
            if let Some(view) = seen {
                (self.behind, self.view) = (None, view);
                return None;
            }
            // Its window went: it is not known when, but it is not seen any more.
            self.behind.get_or_insert(now);
        } else if passed(self.file.as_ref().map(|(_, since)| *since), WAIT) {
            self.given = Some(file.clone());
            told = Some(Some(file.clone()));
        } else if self.given.is_some() && passed(self.behind, WAIT) {
            // Gone over one after another: what plays stops meanwhile, and its window is the plug-in's again.
            self.given = None;
            told = Some(None);
            if matches!(self.view, View::Window(_)) {
                self.view = View::Blank;
            }
        }
        if passed(self.behind, LATEST) || matches!(self.view, View::Reading(_)) {
            self.view = View::Reading(file);
        }
        told
    }

    /// When the next [`Pane::turn`] finds another state though nothing happened.
    fn due(&self, now: Instant) -> Option<Instant> {
        let selected = self.file.as_ref().map(|(_, since)| *since + WAIT);
        let left = self.behind.filter(|_| self.given.is_some()).map(|s| s + WAIT);
        let late = self.behind.filter(|_| !matches!(self.view, View::Reading(_))).map(|s| s + LATEST);
        let unsure = self.unsure.map(|s| s + WAIT);
        [selected, left, late, unsure].into_iter().flatten().filter(|t| *t > now).min()
    }

    /// The file whose name is seen there, or beside it with `info`, once it was selected long enough to be looked at. Not while it
    /// may be among the results no more.
    fn card(&self, info: bool, now: Instant) -> Option<&File> {
        let (file, since) = self.file.as_ref().filter(|_| self.unsure.is_none())?;
        let named = matches!(&self.view, View::Reading(f) | View::Trouble(f, _) | View::Offer(f) if f == file);
        ((named || info) && now >= *since + WAIT).then_some(file)
    }
}

// ---- the plug-in, on its way here

/// What 安装, 启用 or 更新 is at.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Get {
    /// The store's list was asked for again.
    asked: bool,
    /// The step that brings the plug-in was asked for.
    begun: bool,
    /// Since when that is over.
    over: Option<Instant>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Got {
    On(Get),
    Failed(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Next {
    /// Something of it is under way.
    Wait,
    Ask,
    Begin(PluginsAct),
    /// It is through, and the plug-ins are read again.
    Settles,
    Failed(String),
    Done,
}

fn next(get: &Get, from: &Previewer, now: &PluginsNow) -> Next {
    let id = match from {
        Previewer::Here => return Next::Done,
        Previewer::Missing => ID,
        Previewer::Off(id) | Previewer::Old(id) => id.as_str(),
    };
    if now.wanted.iter().any(|w| w == id) || now.getting(id).is_some() || now.index == IndexNow::Fetching {
        return Next::Wait;
    }
    let failed = || now.outcomes.iter().rev().find(|o| !o.ok && o.plugin.as_deref().is_none_or(|p| p == id)).map(|o| o.text.clone());
    let no_list = || match &now.index {
        IndexNow::Failed(why) | IndexNow::Ready { refresh_failed: Some(why), .. } => Some(why.clone()),
        _ => None,
    };
    if get.begun {
        return failed().map_or(Next::Settles, Next::Failed);
    }
    let loads = now.installed.iter().find(|p| p.id == id);
    match (from, loads) {
        (Previewer::Off(_), _) => Next::Begin(PluginsAct::Enable(id.to_string(), true)),
        (Previewer::Old(_), Some(p)) => match &p.update {
            Some(e) => Next::Begin(PluginsAct::Install { id: id.to_string(), version: e.version }),
            None if !get.asked => Next::Ask,
            None => Next::Failed(failed().or_else(no_list).unwrap_or_else(|| tr!("商店里还没有新的版本。", "There’s no newer version in the store yet.").into())),
        },
        // Also one that does not load: the store's takes its place.
        _ => Next::Begin(PluginsAct::Want(id.to_string())),
    }
}

/// What the place, and the settings page, say of the plug-in; nothing while it is here.
fn offer(from: &Previewer, got: Option<&Got>) -> Option<Offer> {
    match (from, got) {
        (Previewer::Here, _) => None,
        (_, Some(Got::On(_))) => Some(Offer::Getting(None)),
        (_, Some(Got::Failed(why))) => Some(Offer::Failed(why.clone())),
        (Previewer::Missing, None) => Some(Offer::Install),
        (Previewer::Off(_), None) => Some(Offer::Enable),
        (Previewer::Old(_), None) => Some(Offer::Update),
    }
}

// ---- the size and the date of a file, without opening it

#[derive(Clone, Debug, PartialEq, Eq)]
struct Facts {
    size: Option<u64>,
    changed: FILETIME,
    /// What Windows calls this kind of file.
    kind: String,
}

/// Asked of its folder's drive on a thread of its own: one that sleeps takes seconds to answer.
struct Asked {
    path: FilePath,
    /// Those from before stay until there are newer ones.
    facts: Option<Facts>,
    answer: Option<Receiver<Option<Facts>>>,
    /// The file was not to be seen since: it may be another by now.
    old: bool,
}

/// The file whose size and date are to be found out now, if one's are: `card` is the one whose name is seen.
fn to_ask(asked: &mut Option<Asked>, card: Option<&FilePath>) -> Option<FilePath> {
    if let Some(x) = asked {
        x.old |= card != Some(&x.path);
        if x.answer.is_some() || !x.old {
            return None;
        }
    }
    card.cloned()
}

/// Of the end of its name alone, which Windows looks up among the kinds it knows; the file is not touched. The path itself may be
/// longer than what Windows takes here. COM is there on this thread, see [`with_com`].
fn kind(path: &FilePath, is_folder: bool) -> String {
    let name = path.0.rsplit(|c| *c == u16::from(b'\\')).next().unwrap_or_default();
    let ending = name.iter().rposition(|c| *c == u16::from(b'.')).filter(|_| !is_folder).map_or(&[][..], |at| &name[at..]);
    let short: Vec<u16> = [u16::from(b'x')].iter().chain(ending).copied().chain([0]).collect();
    let attributes = if is_folder { FILE_ATTRIBUTE_DIRECTORY } else { FILE_ATTRIBUTE_NORMAL };
    let mut i = SHFILEINFOW::default();
    // SAFETY: a terminated name, and the structure with its size.
    let n = unsafe { SHGetFileInfoW(PCWSTR(short.as_ptr()), attributes, Some(&mut i), size_of::<SHFILEINFOW>() as u32, SHGFI_TYPENAME | SHGFI_USEFILEATTRIBUTES) };
    if n == 0 {
        return String::new();
    }
    let end = i.szTypeName.iter().position(|c| *c == 0).unwrap_or(i.szTypeName.len());
    String::from_utf16_lossy(&i.szTypeName[..end])
}

/// `f` on this thread with COM, which the shell needs to name a kind. Where COM cannot be had it is not asked: `None`.
fn with_com<T>(f: impl FnOnce() -> T) -> Option<T> {
    // SAFETY: COM is set up on this thread, and torn down below when that worked.
    if unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) }.is_err() {
        return None;
    }
    let is = f();
    // SAFETY: once for the one above.
    unsafe { CoUninitialize() };
    Some(is)
}

fn facts(path: &FilePath) -> Option<Facts> {
    let whole: Vec<u16> = path.0.iter().copied().chain([0]).collect();
    let mut d = WIN32_FILE_ATTRIBUTE_DATA::default();
    // SAFETY: a terminated path, and the structure the level names.
    unsafe { GetFileAttributesExW(PCWSTR(whole.as_ptr()), GetFileExInfoStandard, std::ptr::from_mut(&mut d).cast()) }.ok()?;
    let is_folder = d.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY.0 != 0;
    let size = u64::from(d.nFileSizeHigh) << 32 | u64::from(d.nFileSizeLow);
    let kind = with_com(|| kind(path, is_folder)).unwrap_or_default();
    Some(Facts { size: (!is_folder).then_some(size), changed: d.ftLastWriteTime, kind })
}

fn size_text(bytes: u64) -> String {
    let units = ["KB", "MB", "GB", "TB"];
    if bytes < 1024 {
        return trf!("{bytes} 字节", "{bytes} bytes");
    }
    let mut size = bytes as f64 / 1024.0;
    let mut unit = 0;
    // What would be written as 1024.0 is one of the next.
    while size >= 1023.95 && unit + 1 < units.len() {
        size /= 1024.0;
        unit += 1;
    }
    format!("{size:.1} {}", units[unit])
}

/// The local date and time as Windows writes them for the person; empty for a file that has none.
fn date_text(at: FILETIME) -> String {
    if (at.dwHighDateTime, at.dwLowDateTime) == (0, 0) {
        return String::new();
    }
    let mut text = [0u16; 80];
    // SAFETY: a buffer with its length. The default format is the short date and the short time.
    let n = unsafe { SHFormatDateTimeW(&at, None, &mut text) };
    let end = usize::try_from(n).unwrap_or(0).min(text.len());
    // It marks the direction of what it wrote, which no font has to know.
    String::from_utf16_lossy(&text[..end]).chars().filter(|c| !matches!(c, '\0' | '\u{200E}' | '\u{200F}')).collect()
}

fn detail(f: &Facts) -> String {
    let date = date_text(f.changed);
    let date = (!date.is_empty()).then(|| trf!("修改于 {date}", "Modified {date}"));
    [f.size.map(size_text), date].into_iter().flatten().collect::<Vec<_>>().join("  ·  ")
}

/// The rows of 信息, from the top: what is known, each with what it is.
fn rows(f: &Facts) -> Vec<(String, String)> {
    let all = [
        (tr!("类型", "Kind"), f.kind.clone()),
        (tr!("大小", "Size"), f.size.map(size_text).unwrap_or_default()),
        (tr!("修改时间", "Modified"), date_text(f.changed)),
    ];
    all.into_iter().filter(|(_, is)| !is.is_empty()).map(|(what, is)| (what.to_string(), is)).collect()
}

// ---- in the program

thread_local! {
    static PANE: RefCell<Pane<Window>> = RefCell::new(Pane::default());
    static GOT: RefCell<Option<Got>> = const { RefCell::new(None) };
    static ASKED: RefCell<Option<Asked>> = const { RefCell::new(None) };
    /// The place came or went, and the window does not have its size yet.
    static FLIPPED: Cell<bool> = const { Cell::new(false) };
    /// Something else is to be drawn than was last.
    static CHANGED: Cell<bool> = const { Cell::new(false) };
    static DUE: Cell<Option<Instant>> = const { Cell::new(None) };
    static ADVANCES: Cell<bool> = const { Cell::new(false) };
    /// What the settings page was told of the plug-in last.
    static TOLD: RefCell<Option<Offer>> = const { RefCell::new(None) };
}

/// The placement of the window with the place beside its lines, where the work area has room for that.
fn placed(a: &App) -> Option<Placement> {
    let p = a.session.placement()?;
    let m = a.monitors.infos.get(p.monitor)?;
    beside(&below_strip(*p, m, a.strip_at_summon, strip_height(a)), with_preview(p.surface), m)
}

/// Whether the session has a list beside which a file may stand: one for what was typed, and the person wants it.
fn may_stand(s: &Session) -> bool {
    let wanted = s.settings().preview_files && s.settings().files.wanted().is_some();
    wanted && s.visible() && !s.text().trim().is_empty() && s.attachment().is_none() && s.confirm().is_none()
}

fn at(a: &App) -> At {
    if !may_stand(&a.session) || a.surface.shown() == Some(Mode::History) || a.plugins.is_open() || placed(a).is_none() {
        return At::Away;
    }
    selected(&a.session, plugin_selected(a).is_some())
}

/// `elsewhere`: a plug-in's row is selected, which is none of the session's.
fn selected(s: &Session, elsewhere: bool) -> At {
    let v = s.view();
    match v.selected.filter(|_| !elsewhere).and_then(|n| v.pick(n)) {
        Some(Pick::File(f)) => At::File(File { path: f.path.clone(), name: f.name.clone(), folder: f.folder.clone(), is_folder: f.is_folder }),
        _ if s.files_awaited() => At::Between,
        _ => At::Other,
    }
}

/// Neither a panel nor a confirm step has the window.
fn is_free(a: &App) -> bool {
    !a.plugins.is_open() && a.session.confirm().is_none()
}

/// Whether the window has the place beside its lines.
pub(super) fn shows(a: &App) -> bool {
    is_free(a) && PANE.with(|p| p.borrow().there)
}

/// How many result lines the window has room for.
pub(super) fn line_room(a: &App) -> usize {
    let lines = |p: &Placement| p.max_lines as usize;
    a.session.placement().map_or(1, lines) + more_lines(a)
}

/// How many of them are due to the place beside them: the window is higher with it, and as high whatever it lists.
fn more_lines(a: &App) -> usize {
    let more = || Some(placed(a)?.max_lines.saturating_sub(a.session.placement()?.max_lines) as usize);
    shows(a).then(more).flatten().unwrap_or(0)
}

/// The selection, the settings or the plug-in may be others than before: the place follows, and the plug-in is told. Before the
/// lines are counted, which are more with the place.
pub(super) fn look(a: &mut App) {
    let (at, now) = (at(a), Instant::now());
    if at == At::Away {
        // Why it did not come is not said again the next time.
        GOT.with(|g| {
            let mut g = g.borrow_mut();
            if matches!(*g, Some(Got::Failed(_))) && !a.session.visible() {
                *g = None;
            }
        });
    }
    let (here, says) = match &at {
        At::File(_) => (a.plugins.previewer() == Previewer::Here, a.plugins.preview_shows()),
        _ => (false, Shows::Nothing),
    };
    let says = match says {
        Shows::Nothing | Shows::Waits(_) => Says::Nothing,
        Shows::Window(w) => Says::Window(w),
        Shows::Trouble(why) => Says::Trouble(why),
    };
    let told = PANE.with(|p| {
        let mut p = p.borrow_mut();
        let was = (p.there, p.view.clone());
        let told = p.turn(at, here, says, now);
        if was.0 != p.there {
            FLIPPED.with(|f| f.set(!f.get()));
        }
        if was != (p.there, p.view.clone()) {
            CHANGED.with(|c| c.set(true));
        }
        told
    });
    if let Some(file) = told {
        a.plugins.preview(file.map(|f| (f.is_folder, f.path.0)));
    }
    let more = more_lines(a);
    a.session.set_more_lines(more);
}

/// The window takes its size now: whether the place came or went since it did last.
pub(super) fn take_flipped() -> bool {
    FLIPPED.with(|f| f.take())
}

/// What stands beside the lines.
pub(super) fn scene(a: &App) -> Option<Preview> {
    if !shows(a) {
        return None;
    }
    let card = |f: &File| {
        // SAFETY: a plain query of our own window.
        let dpi = unsafe { GetDpiForWindow(handles().input) }.max(96);
        let icon = a.icons.get(&(crate::icons::IconOf::found(&f.name, f.is_folder), px(dpi, ICON_DIP) as u32)).cloned().flatten();
        let detail = ASKED.with(|x| x.borrow().as_ref().filter(|x| x.path == f.path).and_then(|x| x.facts.as_ref().map(detail)));
        FileCard { name: f.name.clone(), folder: f.folder.clone(), detail: detail.unwrap_or_default(), icon }
    };
    PANE.with(|p| {
        Some(match &p.borrow().view {
            View::Nothing => Preview::Nothing,
            View::Blank | View::Window(_) => Preview::Window,
            View::Reading(f) => Preview::Reading(card(f)),
            View::Trouble(f, why) => Preview::Trouble(card(f), why.clone()),
            View::Offer(f) => match offer_now(a) {
                Some(offer) => Preview::Offer(card(f), offer),
                None => Preview::Window,
            },
        })
    })
}

/// What is known of the selected file, with 显示信息 on.
pub(super) fn info(a: &App) -> Option<Info> {
    if !shows(a) || !a.session.settings().preview_info {
        return None;
    }
    PANE.with(|p| {
        let p = p.borrow();
        let Some((f, _)) = &p.file else { return Some(Info::default()) };
        let rows = ASKED.with(|x| x.borrow().as_ref().filter(|x| x.path == f.path).and_then(|x| x.facts.as_ref().map(rows)));
        Some(Info { name: f.name.clone(), rows: rows.unwrap_or_default(), folder: f.folder.clone() })
    })
}

/// The plug-in's window that is to stand in the place.
pub(super) fn window(a: &App) -> Option<Window> {
    if !shows(a) {
        return None;
    }
    PANE.with(|p| if let View::Window(w) = p.borrow().view { Some(w) } else { None })
}

fn offer_now(a: &App) -> Option<Offer> {
    GOT.with(|g| offer(&a.plugins.previewer(), g.borrow().as_ref()))
}

/// What the settings page shows of it.
pub(super) fn on_the_page(a: &App) -> settings::files::PreviewNow {
    settings::files::PreviewNow { on: a.session.settings().preview_files, offer: offer_now(a), other: a.plugins.other_previewer() }
}

/// Time went by, or something came back: the place is what it is to be now, and the window has the size for it. Whether something
/// else is to be drawn. Nothing while the app's state is in use: what is changed then is drawn after it.
pub(super) fn settle() -> bool {
    advance();
    let now = Instant::now();
    let looked = APP.with(|cell| {
        let mut state = cell.try_borrow_mut().ok()?;
        let a = state.as_mut()?;
        reserve_lines(a);
        // A hidden window is placed when it shows, and one that is being changed for a panel once that has something to show.
        let sized = a.surface.shown() == Some(Mode::Launcher) && !glide::holds(a);
        Some((a.session.placement().copied().filter(|_| sized), offer_now(a), a.session.settings().preview_info))
    });
    let Some((placement, offer, info)) = looked else { return false };
    if let Some(p) = placement.filter(|_| FLIPPED.with(Cell::get) && !gui::dragged()) {
        resize(p);
        ask_icons();
    }
    ask_facts(info, now);
    wake_at(now);
    if TOLD.with(|t| t.replace(offer.clone()) != offer) {
        CHANGED.with(|c| c.set(true));
        settings::files_changed();
    }
    CHANGED.with(|c| c.take())
}

/// The next look at it, when nothing else brings one.
fn wake_at(now: Instant) {
    let over = GOT.with(|g| if let Some(Got::On(Get { over: Some(at), .. })) = &*g.borrow() { Some(*at + SETTLES) } else { None });
    let due = PANE.with(|p| p.borrow().due(now)).into_iter().chain(over).min();
    if DUE.with(|d| d.replace(due)) == due {
        return;
    }
    // SAFETY: our own timer.
    unsafe {
        match due {
            Some(at) => drop(SetTimer(Some(handles().hwnd), PREVIEW_TIMER, at.saturating_duration_since(now).as_millis() as u32 + 1, None)),
            None => drop(KillTimer(Some(handles().hwnd), PREVIEW_TIMER)),
        }
    }
}

/// [`PREVIEW_TIMER`].
pub(super) fn tick() {
    // SAFETY: our own timer.
    unsafe {
        let _ = KillTimer(Some(handles().hwnd), PREVIEW_TIMER);
    }
    DUE.with(|d| d.set(None));
    gui::refresh();
}

/// Has the size and the date of the file whose name is seen found out, one after another.
fn ask_facts(info: bool, now: Instant) {
    let came = ASKED.with(|x| {
        let mut x = x.borrow_mut();
        let x = x.as_mut()?;
        x.facts = x.answer.as_ref()?.try_recv().ok()?;
        x.answer = None;
        Some(())
    });
    if came.is_some() {
        CHANGED.with(|c| c.set(true));
    }
    let next = PANE.with(|p| ASKED.with(|x| to_ask(&mut x.borrow_mut(), p.borrow().card(info, now).map(|f| &f.path))));
    let Some(path) = next else { return };
    let (told, answer) = std::sync::mpsc::channel();
    let (hwnd, of) = (handles().hwnd.0 as isize, path.clone());
    let asks = std::thread::Builder::new().name("preview-facts".into()).spawn(move || {
        let _ = told.send(facts(&of));
        post_to(hwnd, gui::WM_UI);
    });
    ASKED.with(|x| {
        let mut x = x.borrow_mut();
        let facts = x.take().filter(|x| x.path == path).and_then(|x| x.facts);
        *x = Some(Asked { path, facts, answer: asks.is_ok().then_some(answer), old: false });
    });
}

// ---- what the person does

/// In the place beside the lines, or Alt+P.
pub(super) fn done(act: PreviewAct) {
    match act {
        PreviewAct::Toggle => {
            // Where files are not looked for there is nothing to switch (REQ-1441), and in a panel the keys are the plug-in's.
            let on = with(|a| (a.session.settings().files.wanted().is_some() && is_free(a)).then(|| !a.session.settings().preview_files)).flatten();
            if let Some(on) = on {
                set(on);
            }
        }
        PreviewAct::Info => {
            // It is beside the preview, so there is nothing to switch without one.
            if let Some(on) = with(|a| shows(a).then(|| !a.session.settings().preview_info)).flatten() {
                inform(on);
            }
        }
        PreviewAct::Take => take(),
        PreviewAct::Decline => set(false),
    }
}

/// 预览文件 is on or off from now on, wherever that was said.
pub(super) fn set(on: bool) {
    let Some(next) = with(|a| switched(a.settings_link.take(), a.session.settings(), on)).flatten() else { return };
    log(&format!("preview: {}", if on { "on" } else { "off" }));
    apply_settings(next);
}

/// 信息 is beside the preview from now on, or no more.
pub(super) fn inform(on: bool) {
    let next = with(|a| {
        let (waiting, now) = (a.settings_link.take(), a.session.settings());
        let next = Settings { preview_info: on, ..waiting.unwrap_or_else(|| now.clone()) };
        (next != *now).then_some(next)
    });
    if let Some(next) = next.flatten() {
        log(&format!("preview: info {}", if on { "on" } else { "off" }));
        apply_settings(next);
    }
}

/// The settings with it, and with those that still wait to be applied, or they would undo it later. None when nothing is another.
fn switched(waiting: Option<Settings>, now: &Settings, on: bool) -> Option<Settings> {
    let next = Settings { preview_files: on, ..waiting.unwrap_or_else(|| now.clone()) };
    (next != *now).then_some(next)
}

/// The plug-in was removed: nobody is asked to install it again (REQ-1445).
pub(super) fn removed() {
    GOT.with(|g| *g.borrow_mut() = None);
    set(false);
}

/// 安装, 重试, 启用 or 更新.
pub(super) fn take() {
    let begins = GOT.with(|g| {
        let mut g = g.borrow_mut();
        let begins = !matches!(*g, Some(Got::On(_)));
        if begins {
            *g = Some(Got::On(Get::default()));
        }
        begins
    });
    if begins {
        gui::refresh();
    }
}

/// On with it, as far as it goes without waiting.
fn advance() {
    if ADVANCES.with(Cell::get) {
        return;
    }
    let Some(Got::On(mut get)) = GOT.with(|g| g.borrow().clone()) else { return };
    let Some(from) = APP.with(|cell| cell.try_borrow().ok().and_then(|a| a.as_ref().map(|a| a.plugins.previewer()))) else { return };
    let Some(now) = plugins::current() else { return };
    // What it asks for tells of every change at once.
    ADVANCES.with(|x| x.set(true));
    let got = match next(&get, &from, &now) {
        Next::Wait => Some(Got::On(Get { over: None, ..get })),
        Next::Ask => {
            log("preview: the store's list is asked for");
            plugins::act(PluginsAct::Refresh);
            Some(Got::On(Get { asked: true, ..get }))
        }
        Next::Begin(act) => {
            log(&format!("preview: the plug-in is brought in; it was {}", match from {
                Previewer::Off(_) => "off",
                Previewer::Old(_) => "old",
                _ => "missing",
            }));
            plugins::act(act);
            Some(Got::On(Get { begun: true, ..get }))
        }
        Next::Settles => {
            let over = *get.over.get_or_insert_with(Instant::now);
            (over.elapsed() < SETTLES).then_some(Got::On(get))
        }
        Next::Failed(why) => {
            log("preview: the plug-in did not come");
            Some(Got::Failed(why))
        }
        Next::Done => None,
    };
    let is_new = GOT.with(|g| g.replace(got.clone()) != got);
    ADVANCES.with(|x| x.set(false));
    // An answer may be there already.
    if is_new && matches!(got, Some(Got::On(Get { over: None, .. }))) {
        let _ = post_to(handles().hwnd.0 as isize, gui::WM_UI);
    }
}

/// For the tests' state file: what stands beside the lines.
#[cfg(feature = "desktop-tests")]
pub(super) fn state(a: &App) -> String {
    let what = match scene(a) {
        None => return String::new(),
        Some(Preview::Nothing) => "nothing",
        Some(Preview::Window) => if window(a).is_some() { "window" } else { "blank" },
        Some(Preview::Reading(_)) => "reading",
        Some(Preview::Trouble(..)) => "trouble",
        Some(Preview::Offer(_, Offer::Install)) => "install",
        Some(Preview::Offer(_, Offer::Getting(_))) => "getting",
        Some(Preview::Offer(_, Offer::Failed(_))) => "failed",
        Some(Preview::Offer(_, Offer::Enable)) => "enable",
        Some(Preview::Offer(_, Offer::Update)) => "update",
    };
    format!("preview\t{what}\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::centre::plugins::{tests as pages, GettingNow, LastStep};

    fn file(name: &str) -> File {
        File { path: FilePath(format!(r"D:\{name}").encode_utf16().collect()), name: name.into(), folder: r"D:\".into(), is_folder: false }
    }

    /// REQ-1434: a file among the results may stand beside them, with 预览文件 and the file search on, until the box is empty.
    #[test]
    fn beside_which_list_a_file_may_stand() {
        use ft_launcher_core::files::FileRow;
        use ft_launcher_core::settings::{FileRange, FileSearch};
        let (mut s, _) = super::super::tests::shown_session();
        let settings = |range, preview_files| Settings { files: FileSearch { range, ..FileSearch::default() }, preview_files, ..Settings::default() };
        s.handle(1, Event::SettingsChanged(settings(FileRange::All, true)));
        s.handle(1, Event::FilesOn(true));
        assert!(!may_stand(&s), "nothing is typed");
        let fx = s.handle(2, Event::TextChanged("报告".into()));
        let id = fx.iter().find_map(|e| if let Effect::FindFiles { id, .. } = e { Some(*id) } else { None }).unwrap();
        assert!(may_stand(&s) && selected(&s, false) == At::Between);
        let row = |name: &str| FileRow { name: name.into(), name_marks: vec![0], folder: r"D:\".into(), is_folder: false, changed: None, path: file(name).path };
        s.handle(3, Event::FilesFound { id, total: 1, files: vec![row("报告.docx")] });
        while !matches!(s.view().selected.and_then(|n| s.view().pick(n)), Some(Pick::File(_))) {
            let was = s.view().selected;
            s.handle(4, Event::Key { key: Key::Up, composing: false });
            assert_ne!(s.view().selected, was);
        }
        assert_eq!((selected(&s, false), selected(&s, true)), (At::File(file("报告.docx")), At::Other));
        for (range, preview, stands) in [(FileRange::All, false, false), (FileRange::Off, true, false), (FileRange::All, true, true)] {
            s.handle(5, Event::SettingsChanged(settings(range, preview)));
            assert_eq!(may_stand(&s), stands, "{range:?} {preview}");
        }
        s.handle(6, Event::TextChanged("  ".into()));
        assert!(!may_stand(&s));
        s.handle(7, Event::TextChanged("报告".into()));
        s.handle(8, Event::Deactivated);
        assert!(!may_stand(&s), "the window is hidden");
    }

    /// The place with a plug-in that takes `reads` to show a file; its window is the file's name.
    struct Desk {
        pane: Pane<String>,
        start: Instant,
        now: u64,
        here: bool,
        at: At,
        reads: u64,
        given: Option<(String, u64)>,
        /// What the plug-in was told, and when.
        told: Vec<(u64, Option<String>)>,
    }

    impl Desk {
        fn new(reads: u64) -> Desk {
            Desk { pane: Pane::default(), start: Instant::now(), now: 0, here: true, at: At::Away, reads, given: None, told: Vec::new() }
        }

        fn time(&self, ms: u64) -> Instant {
            self.start + Duration::from_millis(ms)
        }

        fn turn(&mut self) {
            let says = match &self.given {
                Some((name, since)) if self.now >= since + self.reads => {
                    if name.starts_with("bad") { Says::Trouble("读不了".into()) } else { Says::Window(name.clone()) }
                }
                _ => Says::Nothing,
            };
            let now = self.time(self.now);
            if let Some(f) = self.pane.turn(self.at.clone(), self.here, says, now) {
                let name = f.map(|f| f.name);
                self.given = name.clone().map(|n| (n, self.now));
                self.told.push((self.now, name));
            }
        }

        fn select(&mut self, at: At) {
            self.at = at;
            self.turn();
        }

        fn file(&mut self, name: &str) {
            self.select(At::File(file(name)));
        }

        /// On to `ms`, with a look only where one is due or the plug-in has something.
        fn until(&mut self, ms: u64) {
            loop {
                let due = self.pane.due(self.time(self.now)).map(|t| t.duration_since(self.start).as_millis() as u64);
                let ready = self.given.as_ref().map(|(_, since)| since + self.reads).filter(|t| *t > self.now);
                let Some(next) = due.into_iter().chain(ready).min().filter(|t| *t <= ms) else { break };
                assert!(next > self.now, "it would look again and again");
                self.now = next;
                self.turn();
            }
            self.now = ms;
            self.turn();
        }

        fn sees(&self) -> String {
            match &self.pane.view {
                _ if !self.pane.there => "away".into(),
                View::Nothing => "nothing".into(),
                View::Blank => "blank".into(),
                View::Window(w) => w.clone(),
                View::Reading(f) => format!("reading {}", f.name),
                View::Trouble(f, why) => format!("{} {why}", f.name),
                View::Offer(f) => format!("offer {}", f.name),
            }
        }

        fn told(&self) -> Vec<(u64, Option<&str>)> {
            self.told.iter().map(|(t, n)| (*t, n.as_deref())).collect()
        }
    }

    /// REQ-1434 and K-1421: it comes with a file and not with anything else, and stays until the list goes.
    #[test]
    fn it_comes_with_a_file_and_stays() {
        let mut d = Desk::new(100);
        for at in [At::Other, At::Between] {
            d.select(at);
            assert_eq!((d.sees().as_str(), d.pane.due(d.time(0))), ("away", None));
        }
        d.file("a");
        assert_eq!(d.sees(), "blank");
        d.until(400);
        assert_eq!((d.sees().as_str(), d.told()), ("a", vec![(150, Some("a"))]));
        d.select(At::Other);
        assert_eq!((d.sees().as_str(), d.told().last()), ("nothing", Some(&(400, None))));
        d.until(2_000);
        assert_eq!(d.sees(), "nothing", "it stays");
        d.file("a");
        assert_eq!(d.sees(), "blank", "and says no longer that nothing is selected");
        d.until(3_000);
        d.select(At::Away);
        assert_eq!((d.sees().as_str(), d.told().len(), d.told().last()), ("away", 4, Some(&(3_000, None))));
        d.select(At::Away);
        assert_eq!(d.told().len(), 4, "told once");
    }

    /// REQ-1436 and K-1420: the files that keys pass over are not read.
    #[test]
    fn only_the_file_one_stops_at_is_read() {
        let mut d = Desk::new(50);
        for (n, name) in ["1", "2", "3", "4", "5"].into_iter().enumerate() {
            d.until(n as u64 * 100);
            d.file(name);
        }
        d.until(2_000);
        assert_eq!((d.told(), d.sees().as_str()), (vec![(550, Some("5"))], "5"));
        // From one that is shown: it stops before the next is read, or what plays would go on.
        for (n, name) in ["4", "3", "2"].into_iter().enumerate() {
            d.until(2_000 + n as u64 * 100);
            d.file(name);
            assert_eq!(d.sees(), if n < 2 { "5" } else { "blank" }, "a window it is done with is not shown");
        }
        d.until(3_000);
        assert_eq!(d.told()[1..], [(2_150, None), (2_350, Some("2"))]);
        // Back within the wait: nothing was changed.
        d.file("3");
        d.until(3_100);
        d.file("2");
        d.until(5_000);
        assert_eq!((d.told().len(), d.sees().as_str()), (3, "2"));
    }

    /// REQ-1436: what was seen stays for the next, at most 500 ms from the change, and never under another name.
    #[test]
    fn what_was_seen_stays_half_a_second_at_most() {
        for (reads, at, sees) in [(0, 150, "b"), (349, 499, "b"), (900, 499, "a"), (900, 500, "reading b"), (900, 1_050, "b")] {
            let mut d = Desk::new(reads);
            d.file("a");
            d.until(2_000);
            d.file("b");
            assert_eq!(d.sees(), "a");
            d.until(2_000 + at);
            assert_eq!(d.sees(), sees, "{reads} {at}");
        }
        // The first one, before which there was nothing.
        let mut d = Desk::new(900);
        d.file("a");
        d.until(499);
        assert_eq!(d.sees(), "blank");
        d.until(500);
        assert_eq!(d.sees(), "reading a");
        // The name is at once that of the selected one.
        d.file("b");
        assert_eq!(d.sees(), "reading b");
        // Passing over files does not keep what was seen for longer.
        let mut d = Desk::new(10);
        d.file("a");
        d.until(1_000);
        for n in 0..6 {
            d.until(1_000 + n * 100);
            d.file(&n.to_string());
        }
        assert_eq!(d.sees(), "reading 5");
    }

    /// REQ-1446: what is wrong is said at once, of its own file, and the next one is tried.
    #[test]
    fn trouble_is_said_at_once() {
        let mut d = Desk::new(20);
        d.file("bad.pdf");
        d.until(170);
        assert_eq!(d.sees(), "bad.pdf 读不了");
        d.file("a.png");
        d.until(400);
        assert_eq!(d.sees(), "a.png");
    }

    /// Results that are looked for again in the background name the same file: it is not asked for again.
    #[test]
    fn a_renewed_result_is_the_same_file() {
        let mut d = Desk::new(10);
        for n in 0..50 {
            d.until(n * 40);
            d.file("a");
        }
        assert_eq!((d.told(), d.sees().as_str()), (vec![(150, Some("a"))], "a"));
        assert_eq!(d.pane.due(d.time(d.now)), None);
    }

    /// While one types the files go for a moment with every letter.
    #[test]
    fn it_does_not_flicker_while_one_types() {
        let mut d = Desk::new(10);
        d.file("a");
        d.until(1_000);
        d.select(At::Between);
        d.until(1_100);
        assert_eq!(d.sees(), "a");
        d.file("a");
        assert_eq!((d.sees().as_str(), d.told().len()), ("a", 1));
        // They do not come: nothing of a file is seen that is not there.
        d.select(At::Between);
        d.until(1_249);
        assert_eq!(d.sees(), "a");
        d.until(1_250);
        assert_eq!((d.sees().as_str(), d.told().last()), ("nothing", Some(&(1_250, None))));
        d.until(9_000);
        assert_eq!((d.sees().as_str(), d.told().len()), ("nothing", 2));
        // Never longer than for another file.
        let mut d = Desk::new(900);
        d.file("a");
        d.until(2_000);
        d.file("b");
        d.until(2_450);
        d.select(At::Between);
        d.until(2_500);
        assert_eq!(d.sees(), "nothing");
    }

    /// REQ-1442: without the plug-in it says so at once and asks for nothing; once it came, the file is shown.
    #[test]
    fn without_the_plug_in_it_is_offered() {
        let mut d = Desk::new(10);
        d.here = false;
        d.file("a");
        assert_eq!(d.sees(), "offer a");
        d.file("b");
        d.until(5_000);
        assert_eq!((d.sees().as_str(), d.told().len()), ("offer b", 0));
        d.here = true;
        d.turn();
        d.until(5_010);
        assert_eq!((d.sees().as_str(), d.told()), ("b", vec![(5_000, Some("b"))]));
        // Switched off meanwhile.
        d.here = false;
        d.turn();
        assert_eq!((d.sees().as_str(), d.told().last()), ("offer b", Some(&(5_010, None))));
        let card = |ms| d.pane.card(false, d.time(ms)).map(|f| f.name.as_str());
        assert_eq!(card(5_010), Some("b"), "its size is looked for");
    }

    #[test]
    fn the_size_is_looked_for_after_the_wait() {
        let mut d = Desk::new(10);
        d.here = false;
        d.file("a");
        assert!(d.pane.card(false, d.time(149)).is_none());
        assert_eq!(d.pane.due(d.time(0)), Some(d.time(150)));
        assert_eq!(d.pane.card(false, d.time(150)), Some(&file("a")));
        // One that is shown has no use for it.
        let mut d = Desk::new(10);
        d.file("a");
        d.until(1_000);
        assert_eq!(d.pane.card(false, d.time(1_000)), None);
        assert_eq!(d.pane.card(true, d.time(1_000)), Some(&file("a")), "信息 has");
    }

    fn over(now: PluginsNow, ok: bool, of: Option<&str>) -> PluginsNow {
        PluginsNow { outcomes: vec![LastStep { plugin: of.map(str::to_string), ok, text: "话".into() }], ..now }
    }

    /// REQ-1442: 安装 has the store bring it in, says why when it did not come, and is done once it is there.
    #[test]
    fn the_plug_in_is_brought_in() {
        let (new, begun) = (Get::default(), Get { begun: true, ..Get::default() });
        let page = PluginsNow { index: IndexNow::NotFetched, outcomes: Vec::new(), wanted: Vec::new(), getting: Vec::new(), installed: Vec::new(), ..pages::now() };
        assert_eq!(next(&new, &Previewer::Missing, &page), Next::Begin(PluginsAct::Want(ID.into())));
        for busy in [
            PluginsNow { wanted: vec![ID.into()], ..page.clone() },
            PluginsNow { index: IndexNow::Fetching, ..page.clone() },
            PluginsNow { getting: vec![GettingNow { id: ID.into(), line: String::new(), waits: false, part: None }], ..page.clone() },
        ] {
            assert_eq!([next(&new, &Previewer::Missing, &busy), next(&begun, &Previewer::Missing, &over(busy, false, Some(ID)))], [Next::Wait, Next::Wait]);
        }
        assert_eq!(next(&begun, &Previewer::Missing, &over(page.clone(), false, Some(ID))), Next::Failed("话".into()));
        assert_eq!(next(&begun, &Previewer::Missing, &over(page.clone(), false, None)), Next::Failed("话".into()), "the store is off, or was not reached");
        assert_eq!(next(&begun, &Previewer::Missing, &over(page.clone(), false, Some("echo"))), Next::Settles, "another one's");
        assert_eq!(next(&begun, &Previewer::Missing, &over(page.clone(), true, Some(ID))), Next::Settles);
        assert_eq!(next(&begun, &Previewer::Here, &page), Next::Done);
        assert_eq!(next(&new, &Previewer::Off(ID.into()), &page), Next::Begin(PluginsAct::Enable(ID.into(), true)));
    }

    /// REQ-1446: one that is too old is updated, from a list that is fetched again when the one at hand has nothing newer.
    #[test]
    fn an_old_one_is_updated() {
        let old = Previewer::Old(ID.into());
        let one = pages::installed_now(ID, "0.1.0");
        let list = |failed: Option<&str>| IndexNow::Ready { entries: Vec::new().into(), front: Default::default(), age_secs: 1, refresh_failed: failed.map(str::to_string) };
        let page = |update, index| PluginsNow { index, outcomes: Vec::new(), wanted: Vec::new(), getting: Vec::new(), installed: vec![crate::centre::plugins::InstalledNow { update, ..one.clone() }], ..pages::now() };
        let (new, asked) = (Get::default(), Get { asked: true, ..Get::default() });
        assert_eq!(next(&new, &old, &page(None, list(None))), Next::Ask);
        assert!(matches!(next(&asked, &old, &page(None, list(None))), Next::Failed(why) if why.contains("新的版本")));
        assert_eq!(next(&asked, &old, &page(None, list(Some("连不上")))), Next::Failed("连不上".into()));
        assert_eq!(next(&asked, &old, &page(None, IndexNow::Failed("连不上".into()))), Next::Failed("连不上".into()));
        let entry = pages::entry(ID, "0.2.0");
        let version = entry.version;
        assert_eq!(next(&new, &old, &page(Some(entry), list(None))), Next::Begin(PluginsAct::Install { id: ID.into(), version }));
        // One that does not load at all.
        assert_eq!(next(&new, &old, &PluginsNow { installed: Vec::new(), ..page(None, list(None)) }), Next::Begin(PluginsAct::Want(ID.into())));
    }

    #[test]
    fn what_is_offered() {
        let of = |from: Previewer, got: Option<Got>| offer(&from, got.as_ref());
        let on = || Some(Got::On(Get::default()));
        assert_eq!(of(Previewer::Missing, None), Some(Offer::Install));
        assert_eq!(of(Previewer::Off(ID.into()), None), Some(Offer::Enable));
        assert_eq!(of(Previewer::Old(ID.into()), None), Some(Offer::Update));
        assert_eq!(of(Previewer::Missing, on()), Some(Offer::Getting(None)));
        assert_eq!(of(Previewer::Missing, Some(Got::Failed("断网".into()))), Some(Offer::Failed("断网".into())));
        assert_eq!([of(Previewer::Here, None), of(Previewer::Here, on())], [None, None]);
    }

    /// REQ-1441: what still waits to be applied is not lost by the switch, and does not undo it.
    #[test]
    fn the_switch_keeps_the_other_settings() {
        let now = Settings::default();
        assert_eq!(switched(None, &now, true), None);
        assert_eq!(switched(None, &now, false), Some(Settings { preview_files: false, ..now.clone() }));
        let waiting = Settings { pinned_limit: 3, ..now.clone() };
        assert_eq!(switched(Some(waiting.clone()), &now, true), Some(waiting.clone()));
        assert_eq!(switched(Some(waiting.clone()), &now, false), Some(Settings { preview_files: false, ..waiting }));
    }

    #[test]
    fn the_size_and_the_date_of_a_file() {
        use ft_common::lang::{self, Lang};
        for (bytes, text) in [(0, "0 字节"), (1_023, "1023 字节"), (1_024, "1.0 KB"), (1_048_570, "1.0 MB"), (12_900_000, "12.3 MB"), (5 << 40, "5.0 TB"), (u64::MAX, "16777216.0 TB")] {
            assert_eq!(size_text(bytes), text);
        }
        lang::with(Lang::En, || assert_eq!(size_text(7), "7 bytes"));
        let dir = std::env::temp_dir().join(format!("ft-preview-facts-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("报告.txt");
        std::fs::write(&file, [0; 2_048]).unwrap();
        let of = |p: &std::path::Path| facts(&FilePath(std::os::windows::ffi::OsStrExt::encode_wide(p.as_os_str()).collect()));
        let there = of(&file).unwrap();
        assert_eq!(there.size, Some(2_048));
        let text = detail(&there);
        assert!(text.starts_with("2.0 KB  ·  修改于 ") && text.chars().filter(char::is_ascii_digit).count() > 6, "{text}");
        assert!(text.chars().all(|c| !matches!(c, '\u{200E}' | '\u{200F}' | '\0')), "{text:?}");
        assert!(!there.kind.is_empty());
        let known = rows(&there);
        assert_eq!(known.iter().map(|(what, _)| what.as_str()).collect::<Vec<_>>(), ["类型", "大小", "修改时间"]);
        assert_eq!(known[1].1, "2.0 KB");
        assert_eq!(rows(&of(&dir).unwrap()).len(), 2, "a folder has no size");
        assert_eq!(of(&dir).unwrap().size, None, "a folder");
        assert_eq!(of(&dir.join("gone")), None);
        assert_eq!(detail(&Facts { size: Some(0), changed: FILETIME::default(), kind: String::new() }), "0 字节");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// What Windows calls a file is asked with the end of its name only, however long its path is.
    #[test]
    fn a_kind_is_told_by_the_end_of_the_name() {
        let of = |path: &str, is_folder| with_com(|| kind(&FilePath(path.encode_utf16().collect()), is_folder)).expect("COM");
        let deep = format!("C:\\{}", "一个很深的文件夹.d\\".repeat(60));
        let text = of("C:\\a.txt", false);
        assert!(!text.is_empty());
        assert_eq!(of(&format!("{deep}报告.v2.txt"), false), text);
        assert_eq!(of(&format!("C:\\{}.txt", "长".repeat(251)), false), text);
        let folder = of("C:\\a", true);
        assert!(!folder.is_empty() && folder != text);
        assert_eq!(of(&format!("{deep}报告.txt"), true), folder, "a folder with a file's ending");
        assert_ne!(of(&format!("{deep}没有扩展名"), false), of("C:\\a.d", false), "the ending of a folder over it is not its own");
    }

    /// Once each time a file's name comes to be seen, one after another.
    #[test]
    fn the_size_and_the_date_are_asked_for_again_with_the_next_time() {
        let path = |name: &str| file(name).path;
        let (a, b) = (path("a"), path("b"));
        let begun = |path: &FilePath| Some(Asked { path: path.clone(), facts: None, answer: Some(std::sync::mpsc::channel().1), old: false });
        let mut asked = None;
        assert_eq!(to_ask(&mut asked, None), None);
        assert_eq!(to_ask(&mut asked, Some(&a)), Some(a.clone()));
        asked = begun(&a);
        assert_eq!(to_ask(&mut asked, Some(&b)), None, "one at a time");
        asked.as_mut().unwrap().answer = None;
        assert_eq!(to_ask(&mut asked, Some(&b)), Some(b.clone()));
        asked = begun(&b);
        asked.as_mut().unwrap().answer = None;
        assert_eq!(to_ask(&mut asked, Some(&b)), None, "it is known, or cannot be");
        assert_eq!(to_ask(&mut asked, None), None);
        assert_eq!(to_ask(&mut asked, Some(&b)), Some(b), "it may be another by now");
    }

    #[test]
    fn nothing_of_a_file_is_printed() {
        let view: View<String> = View::Reading(file("秘密.docx"));
        assert!(!format!("{view:?} {:?}", At::File(file("秘密.docx"))).contains("秘密"));
    }
}
