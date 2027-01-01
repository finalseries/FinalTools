//! The host of the notes' window (`specs/11-notes.md`): it joins what the window works on ([`Desk`]), the thread that has
//! the files ([`Keeper`]) and the window itself (`ft_ui::notes_window`) to the program. How it works is in
//! `docs/11-notes/design.md`, section 8.
//!
//! The window is made once, hidden, and kept; opening shows it, closing hides it. As with the management centre, it is never
//! touched from inside one of GPUI's callbacks: what it tells is queued, and handled in a message to the launcher's own
//! window. What the keeper reports comes the same way.
//!
//! Nothing here calls the window, a menu or a dialog while it holds [`STATE`]: the window asks its host for things at once.

use ft_common::lang::Text;
use ft_common::tr;
use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::PoisonError;
use std::thread::JoinHandle;

use ft_clip_win::tap::clipboard_number;
use ft_notes_core::desk::{Choice, Desk, Hit};
use ft_notes_core::edit::Editor;
use ft_notes_core::library::{self, Folder, Place};
use ft_notes_core::note::{self, FolderId, Head, Line, NoteId, Picture, Source, Title};
use ft_launcher_core::session::{NoteRow as FoundNote, MAX_NOTES};
use ft_notes_core::notes::{Now, Task};
use ft_notes_core::saves::File;
use ft_notes_core::search::{Excerpt, Index};
use ft_notes_win::export::{export, Exported, Part as Exports};
use ft_notes_win::files::{self, Unusable};
use ft_notes_win::intake::Taken;
use ft_notes_win::keeper::{Keeper, Told};
use ft_notes_win::picture::Refused;
use ft_prefs_core::diagnostics::NoteCounts;
use ft_ui::album::PictureLoader;
use ft_ui::note_editor::{NoteHost, PicturePlace};
use ft_ui::notes_window::{self as ui, Event as Asked, FolderRow, Naming, NoteRow, NotesHandle, NotesHost, Part, Said};
use windows::Win32::Graphics::Gdi::{ClientToScreen, GetMonitorInfoW, MonitorFromRect, MonitorFromWindow, HMONITOR, MONITORINFO, MONITOR_DEFAULTTONEAREST};
use windows::Win32::UI::Controls::{DRAWITEMSTRUCT, MEASUREITEMSTRUCT};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::Ime::{ImmAssociateContext, HIMC};
use windows::Win32::UI::Input::KeyboardAndMouse::SetFocus;

use super::*;
use crate::tool::{after_hide, check, Lost};

mod place;
mod words;

#[cfg(test)]
mod tests;

use place::{Kept, Spot};

/// The window's title.
const TITLE: Text = Text::new("笔记", "Notes");
/// The window told something, or the keeper did: both wait in queues.
pub(super) const WM_NOTES: u32 = WM_APP + 37;
/// The timer of the launcher's window that goes off when something is to be saved, and now and then besides.
pub(super) const NOTES_TIMER: usize = 7;
/// How often the times in the list are looked at again while the window shows.
const LOOK_AGAIN: u64 = 60 * 1000;
/// How often the notes whose 30 days are over are looked for (REQ-1133).
const EXPIRE_EVERY: u64 = 60 * 60 * 1000;
/// How long the clipboard may be kept by another program while a picture is to go there.
const COPY_WITHIN: Duration = Duration::from_secs(3);
/// What a row of the list gets of a text: more than there is room for.
const ROW_TEXT: usize = 120;

/// What another thread has to say.
enum News {
    Loaded { folders: Option<Vec<Folder>>, notes: Vec<(Head, Vec<Line>, Index)>, unusable: Vec<(PathBuf, Unusable)> },
    Keeper(Told),
    /// A picture is on the clipboard with this number, or was when there is none, or why not.
    Copied(u64, Result<Option<u32>, &'static str>),
    /// This file of [`State::saving_as`] is written, or could not be.
    SavedAs(u64, bool),
    /// [`State::exporting`] has ended.
    Exported(Exported),
}

type Mailbox = Arc<Mutex<VecDeque<News>>>;

/// A picture that was copied alone (REQ-1120).
#[derive(Clone, Copy, PartialEq, Eq)]
enum CopiedPicture {
    No,
    /// It is being decoded. The clipboard had this number when it was asked for.
    OnItsWay(u32),
    There(u32),
}

/// What the threads that put a picture on the clipboard know of each other.
#[derive(Default)]
struct Copies {
    /// The number of the last thing that was copied in the window: only that one still goes there.
    latest: AtomicU64,
    /// The clipboard's number after the last of them wrote. Held while one writes.
    wrote: Mutex<Option<u32>>,
}

/// The lines at the foot of the window.
#[derive(Default)]
struct Foot {
    /// The files that could not be read.
    unreadable: Vec<(PathBuf, Unusable)>,
    /// What is said about the last thing that did not work.
    said: Option<String>,
    /// How the last export went, when all of it did.
    exported: Option<String>,
    /// The last deletion is said, while it can be undone.
    trashed: bool,
}

const FAILING: u32 = 1;
const UNREADABLE: u32 = 2;
const SAID: u32 = 3;
const TRASHED: u32 = 4;
const EXPORTED: u32 = 5;

/// Pictures that were asked for.
struct Wanted {
    note: NoteId,
    place: PicturePlace,
    /// What is said already of the others that were chosen with them.
    left_out: String,
}

/// What failed while the window did not show it, so the person cannot know.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Untold {
    /// A picture did not come into its note.
    pictures: bool,
    /// A file of 另存为 was not written.
    files: bool,
    /// An export ended before it was done.
    exports: bool,
}

/// An export that runs (REQ-1137). There is one at a time.
struct Exporting {
    thread: JoinHandle<()>,
    /// It was asked for in the notes' window.
    here: bool,
}

/// What is exported.
#[derive(Clone, Copy)]
enum Export {
    Chosen,
    Folder(Place),
    All,
}

struct State {
    desk: Desk,
    /// `None` when its thread could not be started: then nothing can be saved, and the window says so.
    keeper: Option<Keeper>,
    mailbox: Mailbox,
    data_dir: PathBuf,
    /// `<data folder>\notes`.
    dir: PathBuf,
    began: Instant,
    /// The folders' file is read and can be written.
    folders_known: bool,
    naming: Option<Naming>,
    /// Another one for each [`Naming`], each copied picture and each request for pictures.
    number: u64,
    /// What the search box has, and the number of times it was put there from here.
    boxed: (String, u32),
    foot: Foot,
    failing: bool,
    /// The pictures that are being read, with the note each request is for.
    asked: HashMap<u64, Wanted>,
    copied: (u64, CopiedPicture),
    copies: Arc<Copies>,
    /// The files that 另存为 is writing.
    saving_as: Vec<(u64, JoinHandle<bool>)>,
    exporting: Option<Exporting>,
    /// The bytes that the notes' files take, as far as that was asked for ([`facts`]).
    size: Option<u64>,
    /// The notes that 存为笔记 made and that are not on the disk yet, with the action's number.
    texts: Vec<(NoteId, u64)>,
    /// The actions that are done, and whether the note is on the disk: to be told.
    told: Vec<(u64, bool)>,
    untold: Untold,
    /// [`flush_each`] waits: what the window is given to say now is not drawn before the program may end.
    flushing: bool,
    /// What is to be said of the choice of files that begins with this one, until they are asked for.
    left_out: Option<(PathBuf, String)>,
    /// When the notes whose days are over were looked for last.
    expired: u64,
    kept: Kept,
    /// [`State::kept`] as it is in the file.
    written: Kept,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
    static WINDOW: RefCell<Option<NotesHandle>> = const { RefCell::new(None) };
    /// GPUI's own procedure of the window, which ours stands in front of.
    static GPUI_PROC: Cell<WNDPROC> = const { Cell::new(None) };
    static EVENTS: RefCell<VecDeque<Asked>> = const { RefCell::new(VecDeque::new()) };
    /// Set while an event is handled: a dialog it opened dispatches the messages for the next ones.
    static HANDLING: Cell<bool> = const { Cell::new(false) };
    /// What the window draws, until something changes.
    static SCENE: RefCell<Option<Rc<ui::Scene>>> = const { RefCell::new(None) };
    /// The window shows (it may be minimised).
    static OPEN: Cell<bool> = const { Cell::new(false) };
    /// Set for the whole of an open: the window then counts as one of ours, as the management centre does.
    static OPENING: Cell<bool> = const { Cell::new(false) };
    static LOST: Cell<Lost> = const { Cell::new(Lost::Nothing) };
    /// The question whether to leave without saving is asked.
    static ASKING: Cell<bool> = const { Cell::new(false) };
}

/// The state, for a moment. `None` before [`start`], and after [`stop`].
fn on<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with(|s| match s.try_borrow_mut() {
        Ok(mut state) => state.as_mut().map(f),
        Err(_) => {
            log("notes: asked for while in use; nothing is done");
            None
        }
    })
}

fn window() -> Option<NotesHandle> {
    WINDOW.with(|w| w.borrow().clone())
}

fn hwnd() -> Option<HWND> {
    WINDOW.with(|w| w.borrow().as_ref().map(|h| HWND(h.hwnd() as *mut _)))
}

pub(super) fn is_open() -> bool {
    OPEN.with(|o| o.get())
}

/// The person can read what the window says.
fn is_seen() -> bool {
    // SAFETY: a plain query.
    is_open() && hwnd().is_some_and(|h| !unsafe { IsIconic(h) }.as_bool())
}

impl State {
    fn now(&self) -> Now {
        let date = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
        Now { date: date.as_millis() as u64, tick: self.began.elapsed().as_millis() as u64 }
    }

    fn next_number(&mut self) -> u64 {
        self.number += 1;
        self.number
    }

    /// Hands the keeper what is due. False when that was nothing.
    fn hand_out(&mut self) -> bool {
        let now = self.now();
        let jobs = self.desk.saving().jobs(now);
        let some = !jobs.is_empty();
        for job in jobs {
            match &self.keeper {
                Some(keeper) => keeper.run(job),
                None => {
                    self.done(job.task(), false);
                }
            }
        }
        some
    }

    /// The keeper did a task, or could not. True when that changes what the window says about saving.
    fn done(&mut self, task: Task, done: bool) -> bool {
        let now = self.now();
        self.desk.saving().done(task, done, now);
        if let Task::File(File::Note(note)) = task {
            // One that was not written is tried again, and that is said in the window. The action has its answer.
            let answered = self.texts.extract_if(.., |(id, _)| *id == note);
            self.told.extend(answered.map(|(_, ticket)| (ticket, done)));
        }
        let failing = self.desk.notes().failing();
        let turned = std::mem::replace(&mut self.failing, failing) != failing;
        if turned {
            log("notes: saving began to fail, or works again");
        }
        turned
    }

    fn expire(&mut self) {
        let now = self.now();
        self.expired = now.tick;
        self.desk.expire(now);
    }

    /// What the search box is to have, when it is not what was typed there.
    fn follow_box(&mut self) {
        if self.desk.searched() != self.boxed.0 {
            self.boxed = (self.desk.searched().to_owned(), self.boxed.1.wrapping_add(1));
        }
    }

    fn scene(&self) -> ui::Scene {
        let desk = &self.desk;
        let notes = desk.list();
        let shown = desk.shown();
        let head = shown.and_then(|id| desk.library().head(id));
        ui::Scene {
            folders: self.folders(),
            place: desk.place(),
            folders_change: self.folders_known,
            naming: self.naming.clone(),
            empty: self.empty().into(),
            notes: notes.into(),
            shown,
            searched: self.boxed.clone(),
            everywhere: desk.searches_everywhere(),
            editable: desk.editable(),
            pinned: head.is_some_and(|h| h.pinned),
            several: desk.chosen().len(),
            said: self.said(),
        }
    }

    /// A folder made earlier may have the name a fixed place has in the other language, and is shown by it, unchanged:
    /// 04's REQ-442, 「切换前已有的同名文件夹保持原样」. Its icon tells the two
    /// apart (`place_glyph` of the notes window). New names are checked against both languages.
    fn folders(&self) -> Vec<FolderRow> {
        let library = self.desk.library();
        let all = library.list(Place::All);
        let mut counts: HashMap<Option<FolderId>, usize> = HashMap::new();
        for head in &all {
            *counts.entry(library.folder_of(head)).or_default() += 1;
        }
        let count = |of: Option<FolderId>| counts.get(&of).copied().unwrap_or(0);
        let row = |place, name: &str, count| FolderRow { place, name: name.into(), count };
        let own = library.folders().iter().map(|f| row(Place::Folder(f.id), &f.name, count(Some(f.id))));
        [row(Place::All, library::ALL.s(), all.len()), row(Place::Unfiled, library::UNFILED.s(), count(None))]
            .into_iter()
            .chain(own)
            .chain([row(Place::Trash, library::TRASH.s(), library.list(Place::Trash).len())])
            .collect()
    }

    fn empty(&self) -> &'static str {
        if !self.desk.is_loaded() {
            tr!("正在读取笔记…", "Loading notes…")
        } else if !self.desk.searched().trim().is_empty() {
            tr!("没有找到", "No Results")
        } else {
            tr!("没有笔记", "No Notes")
        }
    }

    fn said(&self) -> Vec<Said> {
        let line = |id, text: &str| Said { id, text: text.into(), warning: true, button: None, closes: true };
        let mut said = Vec::new();
        if self.failing {
            // REQ-1136: it stays for as long as it is so.
            said.push(Said { closes: false, ..line(FAILING, words::FAILING.s()) });
        }
        said.extend(words::unreadable(&self.foot.unreadable, &self.dir).map(|text| line(UNREADABLE, &text)));
        said.extend(self.foot.said.as_ref().map(|text| line(SAID, text)));
        said.extend(self.foot.exported.as_ref().map(|text| Said { warning: false, ..line(EXPORTED, text) }));
        // Some of them may have been restored one by one.
        let back = self.desk.to_take_back();
        if self.foot.trashed && back > 0 {
            let text = words::trashed(back);
            said.push(Said { warning: false, button: Some(words::TAKE_BACK.s()), ..line(TRASHED, &text) });
        }
        said
    }

    fn row(&self, id: NoteId) -> Option<NoteRow> {
        let head = self.desk.library().head(id)?;
        let lines = self.desk.lines(id)?;
        let now = self.now().date;
        let time = library::days_left(head, now).map(words::days);
        Some(NoteRow {
            name: match note::title(lines) {
                Title::Words(name) => words::clipped(name, ROW_TEXT),
                Title::Picture => tr!("图片", "Image").into(),
                Title::Empty => tr!("新笔记", "New Note").into(),
            },
            preview: note::preview(lines).map_or(String::new(), |text| words::clipped(text, ROW_TEXT)),
            time: time.unwrap_or_else(|| {
                let at = |ms: u64| ft_clip_core::model::Time(i64::try_from(ms).unwrap_or(i64::MAX));
                crate::history::ago(at(now), at(head.modified))
            }),
            pinned: head.pinned,
            chosen: self.desk.is_chosen(id),
        })
    }
}

// ---------------------------------------------------------------------------------------------------------------
// The window's questions.

struct Host;

impl NotesHost for Host {
    fn scene(&self) -> Rc<ui::Scene> {
        if let Some(scene) = SCENE.with(|s| s.borrow().clone()) {
            return scene;
        }
        let scene = Rc::new(on(|n| n.scene()).unwrap_or_default());
        SCENE.with(|s| *s.borrow_mut() = Some(scene.clone()));
        scene
    }

    fn row(&self, note: NoteId) -> Option<NoteRow> {
        on(|n| n.row(note)).flatten()
    }

    fn note(&self) -> Rc<dyn NoteHost> {
        Rc::new(NoteShown)
    }

    fn event(&self, event: Asked) {
        tell(event);
    }
}

/// The note that the window shows.
struct NoteShown;

impl NoteHost for NoteShown {
    fn read(&self, look: &mut dyn FnMut(&Editor)) {
        on(|n| n.desk.read(|note| look(note)));
    }

    fn edit(&self, change: &mut dyn FnMut(&mut Editor)) {
        on(|n| {
            let now = n.now();
            n.desk.edit(now, |note| change(note))
        });
    }

    fn editable(&self) -> bool {
        on(|n| n.desk.editable()).unwrap_or(false)
    }

    fn pictures(&self) -> PictureLoader {
        let dir = on(|n| n.dir.clone()).unwrap_or_default();
        Arc::new(move |picture| files::picture_pixels(&dir, picture))
    }

    fn take_in(&self, place: PicturePlace, sources: Vec<Source>) {
        on(|n| {
            let Some(note) = n.desk.shown() else { return };
            let number = n.next_number();
            n.desk.saving().picture_arriving();
            let first = sources.first();
            let left_out = n.left_out.take_if(|(file, _)| matches!(first, Some(Source::File(path)) if path == file));
            let left_out = left_out.map_or(String::new(), |(_, text)| text);
            n.asked.insert(number, Wanted { note, place, left_out });
            match &n.keeper {
                Some(keeper) => keeper.take_in(number, sources),
                None => deliver(&n.mailbox, handles().hwnd.0 as isize, News::Keeper(Told::Taken(number, not_kept(sources)))),
            }
        });
    }

    fn copied(&self, pictures: &[Picture]) {
        on(|n| {
            n.copied.1 = CopiedPicture::No;
            let number = n.next_number();
            n.copies.latest.store(number, Ordering::SeqCst);
            n.desk.saving().copied(pictures.iter().map(|p| p.sha256));
        });
    }

    fn can_paste(&self, picture: &Picture) -> bool {
        on(|n| n.desk.notes().can_paste(picture.sha256)).unwrap_or(false)
    }

    fn copy_picture(&self, picture: &Picture) {
        on(|n| n.copy_picture(*picture));
    }

    fn picture_is_copied(&self) -> bool {
        on(|n| match n.copied.1 {
            CopiedPicture::No => false,
            CopiedPicture::OnItsWay(number) | CopiedPicture::There(number) => number == clipboard_number(),
        })
        .unwrap_or(false)
    }
}

/// The answer when there is no thread that could keep the pictures.
fn not_kept(sources: Vec<Source>) -> Taken {
    let file = |source| match source {
        Source::File(path) => Some(path),
        _ => None,
    };
    Taken { refused: sources.into_iter().map(|source| (file(source), Refused::NotKept)).collect(), ..Taken::default() }
}

impl State {
    /// Decoding a large picture takes a second: another thread does it, and leaves the clipboard alone when something else
    /// was copied meanwhile.
    fn copy_picture(&mut self, picture: Picture) {
        let (number, before) = (self.next_number(), clipboard_number());
        self.copied = (number, CopiedPicture::OnItsWay(before));
        self.copies.latest.store(number, Ordering::SeqCst);
        let copies = self.copies.clone();
        let (dir, mailbox, hwnd) = (self.dir.clone(), self.mailbox.clone(), handles().hwnd.0 as isize);
        let copy = move || {
            let result = match files::picture_dib(&dir, &picture) {
                None => Err(words::PICTURE_MISSING.s()),
                Some(bitmap) => {
                    let mut wrote = copies.wrote.lock().unwrap_or_else(PoisonError::into_inner);
                    let until = Instant::now() + COPY_WITHIN;
                    let go = || copies.latest.load(Ordering::SeqCst) == number && is_free(clipboard_number(), before, *wrote) && Instant::now() < until;
                    match ft_actions_win::write_bitmap(&bitmap, &go) {
                        (ActionOutcome::Done, now) => {
                            *wrote = now;
                            Ok(now)
                        }
                        _ => Err(words::NOT_COPIED.s()),
                    }
                }
            };
            deliver(&mailbox, hwnd, News::Copied(number, result));
        };
        if let Err(e) = std::thread::Builder::new().name("notes: copy".into()).spawn(copy) {
            log(&format!("notes: the thread that copies a picture could not start ({e})"));
            self.copied.1 = CopiedPicture::No;
        }
    }
}

/// Whether a picture may still go on the clipboard, whose number was `before` when it was asked for: nothing came there since,
/// or only a picture of ours that was asked for earlier, which left it at `wrote`.
fn is_free(now: u32, before: u32, wrote: Option<u32>) -> bool {
    now == before || Some(now) == wrote
}

/// Queues an event for the launcher's own message.
fn tell(event: Asked) {
    EVENTS.with(|q| q.borrow_mut().push_back(event));
    wake(handles().hwnd.0 as isize);
}

/// Leaves news for the window's thread; called on any thread.
fn deliver(mailbox: &Mailbox, hwnd: isize, news: News) {
    mailbox.lock().unwrap_or_else(PoisonError::into_inner).push_back(news);
    wake(hwnd);
}

fn wake(hwnd: isize) {
    // SAFETY: a post by value to the launcher's window; it carries no pointer.
    if unsafe { PostMessageW(Some(HWND(hwnd as *mut _)), WM_NOTES, WPARAM(0), LPARAM(0)) }.is_err() {
        log("notes: something is queued; its message could not be posted");
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Start, save, stop.

/// Begins to read the notes. The window comes later ([`make`]); a note can be made before all are read (PERF-1101).
pub(super) fn start(data_dir: &std::path::Path) {
    let dir = files::notes_dir(data_dir);
    let mailbox = Mailbox::default();
    let (theirs, hwnd) = (mailbox.clone(), handles().hwnd.0 as isize);
    let keeper = Keeper::start(dir.clone(), move |told| {
        let news = match told {
            // The indexes take a moment to make, so they are made on this thread, the keeper's.
            Told::Loaded(loaded) => News::Loaded {
                folders: loaded.folders,
                notes: loaded
                    .notes
                    .into_iter()
                    .map(|(head, lines)| {
                        let index = Index::new(&lines);
                        (head, lines, index)
                    })
                    .collect(),
                unusable: loaded.unusable,
            },
            other => News::Keeper(other),
        };
        deliver(&theirs, hwnd, news);
    });
    let keeper = keeper.inspect_err(|e| log(&format!("notes: their thread could not start ({e}); nothing can be saved"))).ok();
    if keeper.is_none() {
        deliver(&mailbox, hwnd, News::Loaded { folders: None, notes: Vec::new(), unusable: vec![(dir.clone(), Unusable::NoAccess)] });
    }
    let kept = place::read(data_dir);
    let state = State {
        desk: Desk::new(ft_notes_win::random_id, kept.note),
        keeper,
        mailbox,
        data_dir: data_dir.to_path_buf(),
        dir,
        began: Instant::now(),
        folders_known: false,
        naming: None,
        number: 0,
        boxed: (String::new(), 0),
        foot: Foot::default(),
        failing: false,
        asked: HashMap::new(),
        copied: (0, CopiedPicture::No),
        copies: Arc::default(),
        saving_as: Vec::new(),
        exporting: None,
        size: None,
        texts: Vec::new(),
        told: Vec::new(),
        untold: Untold::default(),
        flushing: false,
        left_out: None,
        expired: 0,
        kept,
        written: kept,
    };
    STATE.with(|s| *s.borrow_mut() = Some(state));
}

/// [`WM_NOTES`].
pub(super) fn on_message() {
    let _ = take_news();
    drain();
}

/// [`NOTES_TIMER`].
pub(super) fn tick() {
    let _ = take_news();
    let due = on(|n| n.now().tick.saturating_sub(n.expired) >= EXPIRE_EVERY).unwrap_or(false);
    if due {
        change(State::expire);
    } else {
        if is_open() {
            dirty();
        }
        pump();
    }
}

/// Hands out what is due and has the timer go off when the next thing is.
fn pump() {
    let next = on(|n| {
        let failing = n.failing;
        n.hand_out();
        let now = n.now().tick;
        (n.desk.notes().next_job().map(|at| at.saturating_sub(now)), n.failing != failing)
    });
    let Some((next, turned)) = next else { return };
    if turned {
        dirty();
    }
    tell_saved();
    let rest = if is_open() { LOOK_AGAIN } else { EXPIRE_EVERY };
    let wait = next.unwrap_or(rest).clamp(10, rest) as u32;
    // SAFETY: a timer of our own window.
    if unsafe { SetTimer(Some(handles().hwnd), NOTES_TIMER, wait, None) } == 0 {
        log("notes: the timer that saves could not be set");
    }
}

/// Tells the actions that are done, in a message of their own: this can run inside anything that waits for the notes.
fn tell_saved() {
    let told = on(|n| std::mem::take(&mut n.told)).unwrap_or_default();
    if told.is_empty() {
        return;
    }
    let Some(mailbox) = with(|a| a.acted.clone()) else { return };
    for (ticket, saved) in told {
        let outcome = if saved { ActionOutcome::Done } else { ActionOutcome::Failed(Failure::Unsaved) };
        if !mailbox.deliver(handles().hwnd.0 as isize, WM_ACTED, ticket, outcome) {
            log("notes: an action's outcome is queued; its message could not be posted");
        }
    }
}

/// The number of news there were.
fn take_news() -> usize {
    let mut count = 0;
    while let Some(news) = on(|n| n.mailbox.lock().unwrap_or_else(PoisonError::into_inner).pop_front()).flatten() {
        count += 1;
        if guarded("notes news", || on_news(news)).is_none() {
            break;
        }
    }
    count
}

fn on_news(news: News) {
    match news {
        News::Loaded { folders, notes, unusable } => {
            change(|n| {
                n.folders_known = folders.is_some();
                n.foot.unreadable = unusable;
                let now = n.now();
                n.desk.load(folders, notes, now);
                n.expire();
            });
            // The input window may show results that were found without them, and the 数据 page none.
            dispatch(Event::NotesChanged);
            settings::more::notes_changed();
        }
        News::Keeper(Told::Done(task, done)) => {
            if on(|n| n.done(task, done)) == Some(true) {
                dirty();
            }
            pump();
            // Whatever changes how many there are, or their size, is written.
            settings::more::notes_changed();
        }
        News::Keeper(Told::Taken(number, taken)) => arrived(number, taken),
        News::Keeper(Told::Size(size)) => {
            if on(|n| n.size.replace(size) != Some(size)) == Some(true) {
                settings::more::notes_changed();
            }
        }
        // [`News::Loaded`] took its place.
        News::Keeper(Told::Loaded(_)) => {}
        News::Copied(number, result) => {
            let failed = on(|n| {
                if n.copied.0 != number || n.copied.1 == CopiedPicture::No {
                    return None;
                }
                n.copied.1 = result.ok().flatten().map_or(CopiedPicture::No, CopiedPicture::There);
                result.err()
            });
            if let Some(why) = failed.flatten() {
                say(why);
            }
        }
        News::SavedAs(number, saved) => {
            on(|n| n.saving_as.retain(|(file, _)| *file != number));
            if !saved {
                failed(words::NOT_SAVED_AS.s(), Untold { files: true, ..Untold::default() });
            }
        }
        News::Exported(done) => exported(&done),
    }
}

/// REQ-1137: says how the export went, where it was asked for.
fn exported(done: &Exported) {
    let Some((here, flushing)) = on(|n| n.exporting.take().map(|e| (e.here, n.flushing))).flatten() else { return };
    log(&format!("notes: exported {}, pictures missing: {}, stopped: {:?}", done.notes, done.missing, done.stopped));
    let text = words::exported(done);
    let good = done.stopped.is_none() && done.missing == 0;
    if flushing && !good {
        failed(&text, Untold { exports: true, ..Untold::default() });
    } else if here && is_seen() && good {
        on(|n| n.foot.exported = Some(text));
        dirty();
    } else if here && is_seen() {
        say(&text);
    } else if !settings::more::notes_exported(if good { Ok(text.clone()) } else { Err(text.clone()) }) {
        // Neither shows any more.
        place_notice(&text);
    }
    settings::more::notes_changed();
}

/// REQ-1116: the copies of the pictures that are good are on the disk. They go into the note they were asked for, which may not
/// be the one shown any more.
fn arrived(number: u64, taken: Taken) {
    let Some(Wanted { note, place, left_out }) = on(|n| n.asked.remove(&number)).flatten() else { return };
    not_put_in(&left_out, &taken.refused);
    let here = on(|n| n.desk.shown() == Some(note) && n.desk.editable()).unwrap_or(false);
    let mut again = false;
    match window().filter(|_| here) {
        Some(window) => window.insert_pictures(place, taken.pictures),
        None => {
            let put = on(|n| {
                let now = n.now();
                n.desk.insert_pictures(note, now, place.spot, taken.pictures)
            });
            if let Some((result, shown)) = put {
                again = shown;
                if matches!(result, Some(Err(_))) {
                    failed(words::TOO_LONG.s(), Untold { pictures: true, ..Untold::default() });
                }
            }
        }
    }
    change(|n| n.desk.saving().picture_arrived());
    if let Some(window) = window().filter(|_| again) {
        window.show_another();
    }
}

/// REQ-1117: says which pictures did not come into the note, if any, and why.
fn not_put_in(left_out: &str, refused: &[(Option<PathBuf>, Refused)]) {
    if let Some(text) = words::refused(refused) {
        failed(&ft_common::lang::sentences([left_out, &text]), Untold { pictures: true, ..Untold::default() });
    }
}

/// Says one thing at the foot of the window, in place of the last one. What nobody could read yet stays before it.
fn say(text: &str) {
    on(|n| {
        let unread = n.foot.said.take().filter(|_| n.untold != Untold::default()).unwrap_or_default();
        n.foot.said = Some(if unread.contains(text) { unread } else { unread + text });
    });
    dirty();
}

/// Says what went wrong with a picture. When the person cannot read it now, it is not forgotten: no update starts by itself,
/// and they are asked before the program ends.
fn failed(text: &str, what: Untold) {
    say(text);
    on(|n| {
        if n.flushing || !is_seen() {
            n.untold = Untold {
                pictures: n.untold.pictures || what.pictures,
                files: n.untold.files || what.files,
                exports: n.untold.exports || what.exports,
            };
        }
    });
}

/// Something the window draws changed.
fn dirty() {
    SCENE.with(|s| *s.borrow_mut() = None);
    if let Some(window) = window().filter(|_| is_open()) {
        window.refresh();
    }
}

/// Does what may change the list, the note shown or the folders. The window follows, and what is to be saved is.
fn change<R>(act: impl FnOnce(&mut State) -> R) -> Option<R> {
    let (result, another, marks) = on(|n| {
        let seen = |n: &State| (n.desk.shown(), n.desk.editable());
        let (before, sought) = (seen(n), n.desk.searched().to_owned());
        let result = act(n);
        n.follow_box();
        let another = seen(n) != before;
        let now = n.desk.searched();
        (result, another, now != sought || (another && !now.trim().is_empty()))
    })?;
    if let Some(window) = window().filter(|_| another) {
        window.show_another();
    }
    if marks {
        mark();
    }
    dirty();
    pump();
    Some(result)
}

/// REQ-1130: marks what is searched for in the note shown.
fn mark() {
    let found = on(|n| n.desk.marks()).unwrap_or_default();
    if let Some(window) = window() {
        window.mark(found);
    }
}

/// Puts everything on the disk, and waits for that no longer than `within`. False when something is not there then: it is
/// tried again and again as before. What failed and the person does not know counts too, until they do.
pub(super) fn flush(within: Duration) -> bool {
    flush_each(within) == Flushed::ALL
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Flushed {
    notes: bool,
    /// Those that go into a note. False when one is still being read, or failed and the person does not know.
    pictures: bool,
    /// What 另存为 writes. False when a file is not done, or failed and the person does not know.
    files: bool,
    /// An export. False when it still runs, or ended early and the person does not know.
    exported: bool,
}

impl Flushed {
    const ALL: Flushed = Flushed { notes: true, pictures: true, files: true, exported: true };
}

fn flush_each(within: Duration) -> Flushed {
    let until = Instant::now() + within;
    on(|n| n.flushing = true);
    flush_notes(until);
    let runs = |n: &mut State| n.saving_as.iter().any(|(_, file)| !file.is_finished()) || n.exporting.as_ref().is_some_and(|e| !e.thread.is_finished());
    while on(runs).unwrap_or(false) && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(5));
    }
    // A thread leaves its news before it ends: one that has ended and is still here after them left none.
    let ended = on(|n| n.saving_as.iter().filter(|(_, file)| file.is_finished()).map(|(number, _)| *number).collect::<Vec<_>>());
    let export_ended = on(|n| n.exporting.as_ref().is_some_and(|e| e.thread.is_finished())).unwrap_or(false);
    let _ = take_news();
    if export_ended {
        // Nothing, when its news were among them.
        exported(&Exported { stopped: Some(std::io::ErrorKind::Other), ..Exported::default() });
    }
    for number in ended.unwrap_or_default() {
        if on(|n| n.saving_as.iter().any(|(file, _)| *file == number)).unwrap_or(false) {
            on_news(News::SavedAs(number, false));
        }
    }
    let notes = !unsaved();
    on(|n| {
        n.flushing = false;
        Flushed {
            notes,
            pictures: n.asked.is_empty() && !n.untold.pictures,
            files: n.saving_as.is_empty() && !n.untold.files,
            exported: n.exporting.is_none() && !n.untold.exports,
        }
    })
    .unwrap_or(Flushed::ALL)
}

fn flush_notes(until: Instant) {
    if on(|n| n.desk.saving().save_all()).is_none() {
        return;
    }
    loop {
        // Some work waits for the answer to other work, so an answer may be followed by more to do.
        let some = on(State::hand_out).unwrap_or(false);
        let left = until.saturating_duration_since(Instant::now());
        let done = on(|n| n.keeper.as_ref().is_none_or(|keeper| keeper.wait(left))).unwrap_or(false);
        let told = take_news();
        if !done || (!some && told == 0) {
            break;
        }
    }
    dirty();
}

/// A note is not on the disk yet (SAFE-1107).
pub(super) fn unsaved() -> bool {
    on(|n| !n.desk.notes().all_saved()).unwrap_or(false)
}

/// The window is open, or something is not saved: no update is installed by itself then (SAFE-1107).
pub(super) fn holds_update() -> bool {
    let busy = |n: &mut State| n.untold != Untold::default() || !n.asked.is_empty() || !n.saving_as.is_empty() || n.exporting.is_some();
    is_open() || unsaved() || on(busy).unwrap_or(false)
}

/// [`flush`], for an action that ends the Windows session. When it is false the action says that something is not saved, so
/// what failed for good does not hold the next try.
pub(super) fn may_end_session() -> bool {
    let saved = flush(FLUSH_WITHIN);
    on(|n| n.untold = Untold::default());
    saved
}

/// REQ-1136: whether the program may end now. It asks the person when something cannot be saved.
pub(super) fn may_close() -> bool {
    may_leave(words::QUIT_TITLE.s(), tr!("现在退出", "If you quit now"), words::QUIT.s())
}

/// [`may_close`], for the installer that the person has asked for.
pub(super) fn may_update() -> bool {
    may_leave(words::UPDATE_TITLE.s(), tr!("更新会关闭 FinalTools", "If you update now"), words::UPDATE.s())
}

fn may_leave(title: &str, when: &str, ok: &str) -> bool {
    // The question's own loop may bring the next ask to close.
    if ASKING.with(|a| a.replace(true)) {
        return false;
    }
    let done = flush_each(FLUSH_WITHIN);
    // The question tells it. What fails while it is asked is not in it.
    on(|n| n.untold = Untold::default());
    let may = words::leaving(done, when, ok).is_none_or(|text| confirm(title, &text, ok));
    ASKING.with(|a| a.set(false));
    if !may {
        log("notes: the program goes on, a note is not saved");
    }
    may
}

/// The Windows session ends: what is not saved is saved now, without a question.
/// The window's place is worth less than any of the data: it is written beside them, and [`place_kept`] waits for it when
/// they are done.
pub(super) fn session_ends(within: Duration) -> Option<JoinHandle<()>> {
    let place = on(|n| {
        n.kept.note = n.desk.last();
        (n.kept != n.written).then(|| (n.data_dir.clone(), n.kept))
    });
    let writing = place.flatten().and_then(|(dir, kept)| {
        let write = move || {
            if let Err(e) = place::write(&dir, &kept) {
                log(&format!("notes: the window's place was not written ({:?})", e.kind()));
            }
        };
        std::thread::Builder::new().name("notes place".into()).spawn(write).ok()
    });
    let saved = flush(within);
    log(&format!("notes: the Windows session ends; written: {saved}"));
    writing
}

/// Waits for the place that [`session_ends`] writes, no longer than `until`. False when it is not done then.
pub(super) fn place_kept(writing: &JoinHandle<()>, until: Instant) -> bool {
    while !writing.is_finished() && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(2));
    }
    writing.is_finished()
}

/// The program ends. False when something is not saved.
pub(super) fn stop() -> bool {
    hide_now();
    let saved = flush(FLUSH_WITHIN);
    // The keeper ends with it, after what it was asked for.
    drop(STATE.with(|s| s.borrow_mut().take()));
    if !saved {
        log("notes: ended with something not saved");
    }
    saved
}

// ---------------------------------------------------------------------------------------------------------------
// The input window.

/// 03's 存为笔记 takes a text that a note can hold.
const _: () = assert!(ft_actions_core::registry::NOTE_TEXT_LIMIT == note::TEXT_LIMIT);

/// REQ-1131: the notes that match what is typed in the input window. It can be asked while the program's state is in use.
pub(super) fn find(text: &str) -> Vec<FoundNote> {
    let hits = on(|n| n.desk.find(text, MAX_NOTES)).unwrap_or_default();
    let row = |hit: Hit| {
        let name = hit.name.unwrap_or_else(|| Excerpt { text: tr!("图片", "Image").into(), marks: Vec::new() });
        FoundNote { note: hit.id.0, name: name.text, name_marks: name.marks, text: hit.text.text, text_marks: hit.text.marks }
    };
    hits.into_iter().map(row).collect()
}

/// REQ-1104: the action `ticket` makes a note of a text. It is told how that went when the note is on the disk, or could not be
/// written ([`tell_saved`]).
pub(super) fn save_text(ticket: u64, text: &str) {
    let made = change(|n| {
        let now = n.now();
        let made = n.desk.add_text(text, now);
        n.texts.extend(made.map(|note| (note, ticket)));
        made
    });
    if made.flatten().is_none() {
        action_finished(ticket, ActionOutcome::Failed(Failure::Refused));
    }
}

// ---------------------------------------------------------------------------------------------------------------
// The window.

/// Has GPUI make the window, hidden. Called once, as GPUI starts.
pub(super) fn make(cx: &mut ft_ui::gpui::App) {
    ui::open(cx, Rc::new(Host), TITLE.s(), |opened| match opened {
        Ok(handle) => ready(handle),
        Err(e) => log(&format!("notes: the window was not made ({e:#}); it cannot open")),
    });
}

/// The window exists, hidden: this module's procedure goes in front of GPUI's.
fn ready(handle: NotesHandle) {
    let hwnd = HWND(handle.hwnd() as *mut _);
    // SAFETY: our own window on this thread; the procedure it had is kept and called for everything not taken here.
    unsafe {
        let ours: unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT = notes_proc;
        let old = SetWindowLongPtrW(hwnd, GWLP_WNDPROC, ours as *const () as isize);
        GPUI_PROC.with(|p| p.set(std::mem::transmute::<isize, WNDPROC>(old)));
        let round = DWMWCP_ROUND;
        let rounded = DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, std::ptr::from_ref(&round).cast(), std::mem::size_of_val(&round) as u32);
        handle.set_rounded(rounded.is_ok());
        if with(|a| a.detach_input_method).unwrap_or(false) {
            ImmAssociateContext(hwnd, HIMC::default());
        }
    }
    settings::set_frame(hwnd);
    WINDOW.with(|w| *w.borrow_mut() = Some(handle));
    log("notes: the window is made");
}

unsafe extern "system" fn notes_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let result = match guarded("notes message", || on_window_message(hwnd, msg, wp, lp)).flatten() {
        Some(r) => r,
        // SAFETY: the procedure the window had, called with the message as it came.
        None => unsafe { CallWindowProcW(GPUI_PROC.with(|p| p.get()), hwnd, msg, wp, lp) },
    };
    // GPUI turns the frame dark or light with the system, whatever the person chose here (04's REQ-412).
    if msg == WM_SETTINGCHANGE {
        guarded("notes frame", || settings::set_frame(hwnd));
    }
    result
}

/// What is taken of the window's messages before GPUI: `Some` when GPUI is not to see the message.
fn on_window_message(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
    match msg {
        // Closing hides the window, in the launcher's own message.
        WM_CLOSE => {
            tell(Asked::Close);
            return Some(LRESULT(0));
        }
        // The keyboard left GPUI's windows: the program's own loop takes over. A release of a drag will not come here.
        WM_KILLFOCUS => {
            cancel_drag();
            gui::ask_own_loop();
        }
        WM_CAPTURECHANGED => cancel_drag(),
        WM_ACTIVATE if (wp.0 & 0xFFFF) as u32 == WA_INACTIVE => {
            cancel_drag();
            if OPENING.with(|o| o.get()) {
                Lost::record(&LOST, Lost::Inactive);
            }
        }
        WM_MOVE | WM_SIZE => remember_place(hwnd),
        // The menus of ours that this window owns.
        WM_MEASUREITEM if wp.0 == 0 => {
            // SAFETY: the structure the system handed us for this message.
            let m = unsafe { &mut *(lp.0 as *mut MEASUREITEMSTRUCT) };
            return crate::dialogs::measure_menu_item(m).then_some(LRESULT(1));
        }
        WM_DRAWITEM if wp.0 == 0 => {
            // SAFETY: the structure the system handed us for this message.
            let d = unsafe { &*(lp.0 as *const DRAWITEMSTRUCT) };
            return crate::dialogs::draw_menu_item(d).then_some(LRESULT(1));
        }
        _ => {}
    }
    None
}

fn cancel_drag() {
    if let Some(window) = window() {
        window.cancel_drag();
    }
}

/// Remembers where the person has the window (REQ-1105).
fn remember_place(hwnd: HWND) {
    if is_open() && !OPENING.with(|o| o.get()) {
        place_is(hwnd);
    }
}

fn place_is(hwnd: HWND) {
    // SAFETY: plain queries of our own window.
    let (minimised, maximised, dpi) = unsafe { (IsIconic(hwnd).as_bool(), IsZoomed(hwnd).as_bool(), GetDpiForWindow(hwnd).max(96)) };
    if minimised {
        return;
    }
    let spot = settings::picture_of(hwnd).filter(|_| !maximised).map(|(rect, _)| Spot { rect, dpi });
    // It can come inside a call of the window that was made from here.
    STATE.with(|s| {
        if let Some(state) = s.try_borrow_mut().ok().as_deref_mut().and_then(Option::as_mut) {
            state.kept.maximised = maximised;
            state.kept.spot = spot.or(state.kept.spot);
        }
    });
}

/// The place the window got when it had none, which it comes back to though the person never moved it.
fn first_place(hwnd: HWND) {
    if on(|n| n.kept.spot.is_none()).unwrap_or(false) {
        place_is(hwnd);
    }
}

/// Writes down where the window is, and on which note.
fn keep_place() {
    on(|n| {
        n.kept.note = n.desk.last();
        if n.kept == n.written {
            return;
        }
        match place::write(&n.data_dir, &n.kept) {
            Ok(()) => n.written = n.kept,
            Err(e) => log(&format!("notes: the window's place was not written ({:?})", e.kind())),
        }
    });
}

/// The work area and the scale of a screen.
fn screen(monitor: HMONITOR) -> Option<(RECT, u32)> {
    let mut info = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
    let (mut x, mut y) = (0, 0);
    // SAFETY: plain queries into locals of the size they say.
    unsafe {
        GetMonitorInfoW(monitor, &mut info).as_bool().then_some(())?;
        GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut x, &mut y).ok()?;
    }
    Some((info.rcWork, x.max(96)))
}

/// Puts the window, which is hidden, where it was, or in the middle of the screen the person is at.
fn put_back(hwnd: HWND) {
    let spot = on(|n| n.kept.spot).flatten();
    // SAFETY: plain queries.
    let monitor = unsafe {
        match spot {
            Some(spot) => MonitorFromRect(&spot.rect, MONITOR_DEFAULTTONEAREST),
            None => MonitorFromWindow(GetForegroundWindow(), MONITOR_DEFAULTTONEAREST),
        }
    };
    if let Some((work, dpi)) = screen(monitor) {
        settings::put(hwnd, place::fit(spot, work, dpi));
    }
}

struct Opening;

impl Opening {
    fn enter() -> Opening {
        OPENING.with(|o| o.set(true));
        Opening
    }
}

impl Drop for Opening {
    fn drop(&mut self) {
        OPENING.with(|o| o.set(false));
    }
}

/// What the window opens on.
#[derive(Clone, Copy)]
pub(super) enum Show<'a> {
    /// REQ-1101: the note shown last.
    Last,
    /// REQ-1102.
    New,
    /// REQ-1131: a note that was found for this text of the input window.
    Found { note: [u8; 16], text: &'a str },
}

/// Opens the window or brings it forward. `launcher` is the input window when the action was run there; it must have the
/// foreground then, and `opened` runs once this window has it. However it was asked for, a window that did not get the
/// keyboard is not up: what is typed would go to another program.
pub(super) fn open(what: Show, launcher: Option<HWND>, opened: impl FnOnce()) -> Started {
    let (Some(hwnd), Some(window)) = (hwnd(), window()) else {
        log("notes: asked for before the window was made");
        return Started::Failed(Failure::Refused);
    };
    // SAFETY: a plain query.
    if launcher.is_some_and(|input| unsafe { GetForegroundWindow() } != input) {
        return Started::WentElsewhere;
    }
    let _opening = Opening::enter();
    LOST.with(|l| l.set(Lost::Nothing));
    let was_open = is_open();
    change(|n| {
        n.expire();
        // One that is gone since it was found leaves the window with the note shown last.
        let found = matches!(what, Show::Found { note, .. } if n.desk.open_on(NoteId(note)));
        if !found {
            n.desk.open();
        }
        if matches!(what, Show::New) {
            let now = n.now();
            n.desk.create(false, now);
        }
    });
    if !was_open {
        // Also where it was put away minimised, and is restored.
        health::windows(true);
        put_back(hwnd);
    }
    OPEN.with(|o| o.set(true));
    // The times in the list go on from now on.
    pump();
    if !matches!(what, Show::Last) || !was_open {
        // Before the window has the keyboard, so that not one key is lost (K-1101).
        let some = on(|n| n.desk.shown().is_some()).unwrap_or(false);
        window.focus(if some { Part::Note } else { Part::List });
    }
    if let Show::Found { text, .. } = what {
        // K-1108.
        window.mark(on(|n| n.desk.marks_of(text)).unwrap_or_default());
    }
    let maximised = on(|n| n.kept.maximised).unwrap_or(false);
    // SAFETY: showing, restoring and activating our own window.
    unsafe {
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        } else if !was_open {
            let _ = ShowWindow(hwnd, if maximised { SW_SHOWMAXIMIZED } else { SW_SHOW });
        }
        let _ = SetForegroundWindow(hwnd);
        if !was_open {
            let _ = SetFocus(Some(hwnd));
        }
    }
    dirty();
    let lost = || LOST.with(|l| l.get());
    let up = check(hwnd, hwnd, lost()).and_then(|()| {
        if launcher.is_none() {
            return Ok(());
        }
        opened();
        check(hwnd, hwnd, lost()).map_err(|found| after_hide(found, lost()))
    });
    match up {
        Ok(()) => {
            first_place(hwnd);
            on(|n| n.untold = Untold::default());
            Started::Up
        }
        Err(why) => {
            if !was_open {
                hide_now();
            }
            why
        }
    }
}

/// The window goes, and with it the undo steps (REQ-1113); what was written is saved at once (REQ-1135).
fn hide_now() {
    // One that is on its way up and does not get the keyboard goes again at once.
    let seen = is_seen() && !OPENING.with(|o| o.get());
    if !OPEN.with(|o| o.replace(false)) {
        return;
    }
    if let Some(hwnd) = hwnd() {
        // SAFETY: hiding our own window.
        unsafe {
            let _ = ShowWindow(hwnd, SW_HIDE);
        }
        health::windows(false);
    }
    EVENTS.with(|q| q.borrow_mut().clear());
    change(|n| {
        n.naming = None;
        if seen {
            n.untold = Untold::default();
        }
        if n.untold == Untold::default() {
            n.foot.said = None;
        }
        n.foot.trashed = false;
        n.foot.exported = None;
        n.desk.close();
    });
    if let Some(window) = window() {
        window.put_away();
    }
    keep_place();
}

/// Whether `hwnd` is this window, once it is up: as the management centre, it is a window like that of another program then
/// for 01's REQ-02 and REQ-03, and one that a history item can be pasted into (02's REQ-287).
pub(crate) fn is_other(hwnd: HWND) -> bool {
    !OPENING.with(|o| o.get()) && is_open() && WINDOW.with(|w| w.borrow().as_ref().is_some_and(|h| h.hwnd() == hwnd.0 as isize))
}

/// The palette changed: the frame follows, and the window is drawn in the new colours.
pub(super) fn palette_changed() {
    if let Some(hwnd) = hwnd() {
        settings::set_frame(hwnd);
    }
    dirty();
}

/// The window is in another language, its name in the taskbar too. What was said of an earlier step goes, except what the
/// person could not see yet.
pub(super) fn language_changed() {
    if let Some(hwnd) = hwnd() {
        // SAFETY: naming our own window.
        let _ = unsafe { SetWindowTextW(hwnd, &HSTRING::from(TITLE.s())) };
    }
    on(|n| {
        if n.untold == Untold::default() {
            n.foot.said = None;
        }
        n.foot.exported = None;
    });
    if let Some(window) = window() {
        window.language_changed();
    }
    dirty();
}

// ---------------------------------------------------------------------------------------------------------------
// What the person does.

fn drain() {
    // Inside a dialog that an event opened, the rest is left to the outer one.
    if HANDLING.with(|h| h.replace(true)) {
        return;
    }
    while let Some(event) = EVENTS.with(|q| q.borrow_mut().pop_front()) {
        if guarded("notes event", || on_event(event)).is_none() {
            break;
        }
    }
    HANDLING.with(|h| h.set(false));
    // What was done may have left the keyboard outside GPUI's windows.
    gui::ask_own_loop();
}

/// A change of the desk that needs the time.
fn desk<R>(act: impl FnOnce(&mut Desk, Now) -> R) -> Option<R> {
    change(|n| {
        let now = n.now();
        act(&mut n.desk, now)
    })
}

fn on_event(event: Asked) {
    // What was done in a showing that has ended is not for the next one.
    let Some(hwnd) = hwnd().filter(|_| is_open()) else { return };
    match event {
        Asked::Go(place) => drop(desk(|d, _| d.go_to(place))),
        Asked::Choose(note, how) => drop(desk(|d, _| d.choose(note, how))),
        Asked::Step { by, extend } => drop(desk(|d, _| d.step(by, extend))),
        Asked::ChooseAll => drop(desk(|d, _| d.choose_all())),
        Asked::Search(text) => {
            change(|n| {
                n.boxed.0.clone_from(&text);
                n.desk.search(&text);
            });
        }
        Asked::Everywhere(everywhere) => drop(desk(|d, _| d.search_everywhere(everywhere))),
        Asked::Create => {
            desk(|d, now| d.create(true, now));
            if let Some(window) = window() {
                window.focus(Part::Note);
            }
        }
        Asked::Pin => pin(),
        Asked::Delete => delete(),
        Asked::Restore => restore(),
        Asked::DeleteForGood => delete_for_good(),
        Asked::Empty => empty_trash(),
        Asked::Drop { note, to } => put_in(&dragged(note), to),
        Asked::NewFolder => name_folder(None),
        Asked::Named(name) => named(&name),
        Asked::NotNamed => drop(change(|n| n.naming = None)),
        Asked::MoveFolder { id, to } => folder_moved(id, to),
        Asked::NoteMenu { note, at } => note_menu(hwnd, note, at),
        Asked::FolderMenu { place, at } => folder_menu(hwnd, place, at),
        Asked::PictureMenu { at } => picture_menu(hwnd, at),
        Asked::AddPictures => add_pictures(hwnd),
        Asked::Answer(TRASHED) => {
            desk(|d, now| d.take_back(now));
        }
        Asked::Answer(_) => {}
        Asked::Dismiss(id) => {
            on(|n| match id {
                UNREADABLE => n.foot.unreadable.clear(),
                SAID => n.foot.said = None,
                TRASHED => n.foot.trashed = false,
                EXPORTED => n.foot.exported = None,
                _ => {}
            });
            dirty();
        }
        // It is in the note already: the list follows, and it is saved soon. What was searched for is not marked again: the
        // editor took the marks away as it changed the note, and marking moves the caret to the first of them.
        Asked::Changed => drop(change(|_| ())),
        Asked::TooLong => say(words::TOO_LONG.s()),
        Asked::PicturesGone => say(words::PICTURES_GONE.s()),
        // SAFETY: the state of our own window.
        Asked::Minimise => drop(unsafe { ShowWindow(hwnd, SW_MINIMIZE) }),
        // SAFETY: as above.
        Asked::Maximise => drop(unsafe { ShowWindow(hwnd, if IsZoomed(hwnd).as_bool() { SW_RESTORE } else { SW_MAXIMIZE }) }),
        Asked::Close => hide_now(),
    }
}

fn chosen() -> Vec<NoteId> {
    on(|n| n.desk.chosen()).unwrap_or_default()
}

fn in_trash() -> bool {
    on(|n| n.desk.place() == Place::Trash).unwrap_or(false)
}

/// The note that is dragged, or all chosen ones when it is one of them (REQ-1126).
fn dragged(note: NoteId) -> Vec<NoteId> {
    on(|n| if n.desk.is_chosen(note) { n.desk.chosen() } else { vec![note] }).unwrap_or_default()
}

/// The chosen notes are all pinned: then the button takes the pins away.
fn all_pinned(ids: &[NoteId]) -> bool {
    on(|n| n.desk.library().all_pinned(ids)).unwrap_or(false)
}

fn pin() {
    let ids = chosen();
    let pinned = !all_pinned(&ids);
    if !in_trash() {
        desk(|d, now| d.pin(&ids, pinned, now));
    }
}

fn delete() {
    if in_trash() {
        return delete_for_good();
    }
    trash(&chosen());
}

/// REQ-1132.
fn trash(ids: &[NoteId]) {
    change(|n| {
        let now = n.now();
        n.foot.trashed = n.desk.trash(ids, now) > 0;
    });
}

fn restore() {
    let ids = chosen();
    if in_trash() {
        desk(|d, now| d.restore(&ids, now));
    }
}

/// REQ-1134.
fn delete_for_good() {
    let ids = chosen();
    if !ids.is_empty() && in_trash() && confirm(words::DELETE_TITLE.s(), &words::delete_for_good(ids.len()), words::DELETE_TITLE.s()) {
        desk(|d, now| d.delete(&ids, now));
    }
}

/// REQ-1134.
fn empty_trash() {
    let ids: Vec<NoteId> = on(|n| n.desk.library().list(Place::Trash).iter().map(|h| h.id).collect()).unwrap_or_default();
    if !ids.is_empty() && confirm(words::EMPTY_TITLE.s(), &words::empty_trash(ids.len()), words::EMPTY.s()) {
        desk(|d, now| d.delete(&ids, now));
    }
}

/// REQ-1126: notes go to a folder, to 未分类 or to 最近删除. Out of 最近删除 they come back first.
fn put_in(ids: &[NoteId], to: Place) {
    let folder = match to {
        Place::All => return,
        Place::Trash if in_trash() => return,
        Place::Trash => return trash(ids),
        Place::Unfiled => None,
        Place::Folder(id) => Some(id),
    };
    let back = in_trash();
    desk(|d, now| {
        if back {
            d.restore(ids, now);
        }
        d.move_to(ids, folder, now);
    });
}

fn name_folder(folder: Option<FolderId>) {
    change(|n| {
        let name = n.desk.library().folders().iter().find(|f| Some(f.id) == folder).map_or(String::new(), |f| f.name.clone());
        let number = n.next_number() as u32;
        n.naming = Some(Naming { folder, name, number, refused: String::new() });
    });
}

/// REQ-1125: a name was typed.
fn named(name: &str) {
    change(|n| {
        let Some(naming) = &n.naming else { return };
        let (folder, now) = (naming.folder, n.now());
        let result = match folder {
            Some(id) => n.desk.rename_folder(id, name, now),
            None => n.desk.create_folder(name, now).map(drop),
        };
        match (result, &mut n.naming) {
            (Err(why), Some(naming)) => naming.refused = words::folder_refused(why).into(),
            (_, naming) => *naming = None,
        }
    });
}

fn folder_moved(id: FolderId, to: usize) {
    if let Some(Err(why)) = desk(|d, now| d.move_folder(id, to, now)) {
        say(words::folder_refused(why));
    }
}

/// REQ-1127.
fn delete_folder(id: FolderId) {
    let found = on(|n| {
        let library = n.desk.library();
        let name = library.folders().iter().find(|f| f.id == id)?.name.clone();
        Some((name, library.list(Place::Folder(id)).len()))
    });
    let Some((name, count)) = found.flatten() else { return };
    if count > 0 && !confirm(words::FOLDER_TITLE.s(), &words::delete_folder(&name, count), words::DELETE.s()) {
        return;
    }
    let result = change(|n| {
        let now = n.now();
        let result = n.desk.delete_folder(id, now);
        // One that stayed leaves the last deletion to be undone.
        n.foot.trashed &= result.is_err();
        result
    });
    if let Some(Err(why)) = result {
        say(words::folder_refused(why));
    }
}

// ---- Menus and dialogs ----

/// A confirm step with 取消 as its default, over the window when it shows.
fn confirm(title: &str, text: &str, ok: &str) -> bool {
    let owner = hwnd().filter(|_| is_open()).unwrap_or(handles().hwnd);
    let (dpi, font) = with(|a| (a.font_dpi, a.font)).unwrap_or((96, HFONT::default()));
    #[cfg(feature = "desktop-tests")]
    {
        with(|a| a.dialog_open = Some(title.to_string()));
        write_test_state();
    }
    let yes = crate::dialogs::ask_confirm(owner, title, text, ok, dpi, font);
    #[cfg(feature = "desktop-tests")]
    {
        with(|a| a.dialog_open = None);
        write_test_state();
    }
    yes
}

/// Shows a menu of these entries, and gives back what stands for the one chosen. `at` is in pixels of the window.
fn choose<T>(owner: HWND, at: (i32, i32), mut entries: Vec<(String, T)>) -> Option<T> {
    let mut point = POINT { x: at.0, y: at.1 };
    // SAFETY: a plain query of our own window.
    unsafe {
        let _ = ClientToScreen(owner, &mut point);
    }
    let shown: Vec<MenuEntry> = entries.iter().map(|(label, _)| MenuEntry::plain(label.as_str())).collect();
    let chosen = track_menu(owner, &shown, point)?;
    Some(entries.swap_remove(chosen).1)
}

fn note_menu(owner: HWND, note: NoteId, at: (i32, i32)) {
    #[derive(Clone, Copy)]
    enum Do {
        Pin,
        Move,
        Export,
        Delete,
        Restore,
        DeleteForGood,
    }
    // The menu is about the chosen notes: one that is not among them is chosen first.
    if !on(|n| n.desk.is_chosen(note)).unwrap_or(true) {
        desk(|d, _| d.choose(note, Choice::Only));
    }
    let entries = match in_trash() {
        true => vec![(tr!("恢复", "Restore"), Do::Restore), (tr!("永久删除", "Delete Permanently"), Do::DeleteForGood)],
        false => vec![
            (if all_pinned(&chosen()) { tr!("取消置顶", "Unpin") } else { tr!("置顶", "Pin") }, Do::Pin),
            (tr!("移动到…", "Move To…"), Do::Move),
            (tr!("导出…", "Export…"), Do::Export),
            (tr!("删除", "Delete"), Do::Delete),
        ],
    };
    let entries = entries.into_iter().map(|(label, act)| (label.to_string(), act)).collect();
    match choose(owner, at, entries) {
        Some(Do::Pin) => pin(),
        Some(Do::Move) => {
            let folders = on(|n| n.desk.library().folders().iter().map(|f| (words::clipped(&f.name, 40), Place::Folder(f.id))).collect::<Vec<_>>());
            let mut places = vec![(library::UNFILED.to_string(), Place::Unfiled)];
            places.extend(folders.unwrap_or_default());
            if let Some(to) = choose(owner, at, places) {
                put_in(&chosen(), to);
            }
        }
        Some(Do::Export) => say_if(begin_export(owner, Export::Chosen, true)),
        Some(Do::Delete) => delete(),
        Some(Do::Restore) => restore(),
        Some(Do::DeleteForGood) => delete_for_good(),
        None => {}
    }
}

fn folder_menu(owner: HWND, place: Place, at: (i32, i32)) {
    #[derive(Clone, Copy)]
    enum Do {
        Rename(FolderId),
        Move(FolderId, usize),
        Export,
        Delete(FolderId),
    }
    let mut entries: Vec<(&str, Do)> = Vec::new();
    // REQ-1124: the fixed ones can only be exported. So can all, while the record of the folders cannot be written.
    if let Place::Folder(id) = place {
        let found = on(|n| {
            let folders = n.desk.library().folders();
            folders.iter().position(|f| f.id == id).map(|at| (at, folders.len(), n.folders_known))
        });
        let Some((index, count, change)) = found.flatten() else { return };
        if change {
            entries.push((tr!("改名", "Rename"), Do::Rename(id)));
            entries.extend(index.checked_sub(1).map(|to| (tr!("上移", "Move Up"), Do::Move(id, to))));
            entries.extend((index + 1 < count).then_some((tr!("下移", "Move Down"), Do::Move(id, index + 1))));
        }
        entries.push((tr!("导出…", "Export…"), Do::Export));
        entries.extend(change.then_some((tr!("删除", "Delete"), Do::Delete(id))));
    } else {
        entries.push((if place == Place::All { tr!("导出全部…", "Export All…") } else { tr!("导出…", "Export…") }, Do::Export));
    }
    match choose(owner, at, entries.into_iter().map(|(label, act)| (label.to_string(), act)).collect()) {
        Some(Do::Rename(id)) => name_folder(Some(id)),
        Some(Do::Move(id, to)) => folder_moved(id, to),
        Some(Do::Export) => {
            let what = if place == Place::All { Export::All } else { Export::Folder(place) };
            say_if(begin_export(owner, what, true));
        }
        Some(Do::Delete(id)) => delete_folder(id),
        None => {}
    }
}

// ---- Exporting (REQ-1137) ----

fn say_if(why_not: Option<&str>) {
    if let Some(text) = why_not {
        say(text);
    }
}

impl State {
    /// The notes to export, as they are now, and the new folder they go into.
    fn exports(&self, what: Export) -> (Option<&'static str>, Vec<Exports>) {
        let desk = &self.desk;
        let part = |folder: Option<String>, notes| Exports { folder, notes };
        match what {
            Export::Chosen => (None, vec![part(None, desk.sheets(&desk.chosen()))]),
            Export::Folder(place) => {
                let library = desk.library();
                let name = library.folders().iter().find(|f| Place::Folder(f.id) == place).map_or(library::UNFILED_EXPORTED, |f| &f.name);
                let ids: Vec<NoteId> = library.list(place).iter().map(|h| h.id).collect();
                (None, vec![part(Some(name.to_owned()), desk.sheets(&ids))])
            }
            Export::All => (Some(words::EXPORT_FOLDER), desk.all_sheets().into_iter().map(|(name, notes)| part(Some(name), notes)).collect()),
        }
    }
}

/// Asks where to, and has another thread write the notes there. `here`: it was asked for in the notes' window. The text says why
/// nothing began, unless the person did not want it.
fn begin_export(owner: HWND, what: Export, here: bool) -> Option<&'static str> {
    let why_not = on(|n| {
        let desk = &n.desk;
        let some = match what {
            Export::Chosen => !desk.sheets(&desk.chosen()).is_empty(),
            Export::Folder(place) => desk.has_sheets(place),
            Export::All => desk.has_sheets(Place::All),
        };
        match (desk.is_loaded(), n.exporting.is_some()) {
            // What is there already may be only a new note.
            (false, _) => Some(words::STILL_READING.s()),
            (true, true) => Some(words::STILL_EXPORTING.s()),
            (true, false) => (!some).then_some(words::NOTHING_TO_EXPORT.s()),
        }
    })?;
    if why_not.is_some() {
        return why_not;
    }
    let to = PathBuf::from(crate::dialogs::pick_folder(owner, tr!("选择导出到哪个文件夹", "Choose a folder to export to"))?);
    export_to(to, what, here).err()
}

fn export_to(to: PathBuf, what: Export, here: bool) -> Result<(), &'static str> {
    let begun = on(|n| {
        if n.exporting.is_some() {
            return Err(words::STILL_EXPORTING.s());
        }
        n.foot.exported = None;
        let (dir, mailbox, hwnd) = (n.dir.clone(), n.mailbox.clone(), handles().hwnd.0 as isize);
        let (within, parts) = n.exports(what);
        let write = move || deliver(&mailbox, hwnd, News::Exported(export(&dir, &to, within, &parts)));
        let thread = std::thread::Builder::new().name("notes: export".into()).spawn(write).map_err(|_| words::NOT_EXPORTED.s())?;
        n.exporting = Some(Exporting { thread, here });
        Ok(())
    });
    dirty();
    begun.unwrap_or(Err(words::NOT_EXPORTED.s()))
}

/// REQ-1138, 导出全部 on the 数据 page: why nothing began, unless the person did not want it.
pub(super) fn export_all(owner: HWND) -> Option<&'static str> {
    begin_export(owner, Export::All, false)
}

/// What the 数据 page says of the notes (REQ-1138).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Facts {
    pub(super) counts: NoteCounts,
    /// `None` until it was counted for the first time.
    pub(super) size: Option<u64>,
    pub(super) exporting: bool,
}

/// `None` while the notes are being read. The size is the last one that is known.
pub(super) fn facts() -> Option<Facts> {
    on(|n| {
        let library = n.desk.library();
        let count = |place| library.list(place).len();
        let counts = NoteCounts { kept: count(Place::All), trashed: count(Place::Trash) };
        n.desk.is_loaded().then_some(Facts { counts, size: n.size, exporting: n.exporting.is_some() })
    })
    .flatten()
}

/// Has the size counted. [`facts`] knows it when the 数据 page is told that the notes changed.
pub(super) fn count_size() {
    on(|n| n.keeper.as_ref().map(Keeper::size));
}

/// REQ-1120: for the picture that is selected in the note.
fn picture_menu(owner: HWND, at: (i32, i32)) {
    #[derive(Clone, Copy)]
    enum Do {
        Copy,
        SaveAs,
        Delete,
    }
    let Some((picture, editable)) = on(|n| {
        let picture = n.desk.read(Editor::selected_picture).flatten()?;
        Some((picture, n.desk.editable()))
    })
    .flatten() else {
        return;
    };
    let mut entries = vec![(tr!("复制", "Copy").to_string(), Do::Copy), (tr!("另存为…", "Save As…").to_string(), Do::SaveAs)];
    if editable {
        entries.push((tr!("删除", "Delete").to_string(), Do::Delete));
    }
    let (Some(act), Some(window)) = (choose(owner, at, entries), window()) else { return };
    match act {
        Do::Copy => window.with_editor(|editor, cx| editor.copy(cx)),
        Do::SaveAs => save_as(owner, picture),
        Do::Delete => window.with_editor(|editor, cx| {
            editor.change(
                |note| {
                    note.delete_selection();
                    Ok(())
                },
                cx,
            );
        }),
    }
}

fn save_as(owner: HWND, picture: Picture) {
    let extension = picture.format.extension();
    let Some(to) = crate::dialogs::save_file(owner, tr!("图片另存为", "Save Image As"), &format!("图片.{extension}"), tr!("图片", "Images"), extension) else { return };
    on(|n| {
        let (dir, mailbox, hwnd) = (n.dir.clone(), n.mailbox.clone(), handles().hwnd.0 as isize);
        let number = n.next_number();
        // The place chosen may be slow.
        let save = move || {
            let saved = files::save_picture_as(&dir, &picture, std::path::Path::new(&to));
            if let Err(e) = &saved {
                log(&format!("notes: a picture was not saved as a file ({:?})", e.kind()));
            }
            deliver(&mailbox, hwnd, News::SavedAs(number, saved.is_ok()));
            saved.is_ok()
        };
        match std::thread::Builder::new().name("notes: save as".into()).spawn(save) {
            Ok(file) => n.saving_as.push((number, file)),
            Err(_) => n.foot.said = Some(words::NOT_SAVED_AS.into()),
        }
    });
    dirty();
}

/// REQ-1116: files are chosen for the note shown.
fn add_pictures(owner: HWND) {
    let shows = (tr!("图片", "Images"), "*.png;*.jpg;*.jpeg;*.webp;*.gif;*.bmp");
    let picked = crate::dialogs::pick_files(owner, tr!("放入图片", "Add Images"), Some(shows));
    if picked.unreadable > 0 {
        let text = words::left_out(picked.unreadable);
        say(&text);
        on(|n| n.left_out = picked.paths.first().map(|first| (first.into(), text)));
    }
    let files: Vec<Source> = picked.paths.into_iter().map(|path| Source::File(path.into())).collect();
    if let Some(window) = window().filter(|_| !files.is_empty()) {
        window.add_pictures(files);
    }
}
