//! The notes' window (`specs/11-notes.md`): the folders, the list of notes, and the note shown in its editor.
//!
//! It draws what its host says and decides nothing. The host is asked for the [`Scene`] of each frame and for the rows
//! that are in sight, and is told what the person does as an [`Event`]. What is typed in the note goes to it through
//! [`NoteHost`]. The window is made hidden once and kept for the life of the program.

use ft_common::lang::Text;
use std::rc::Rc;

use ft_notes_core::desk::Choice;
use ft_notes_core::library::Place;
use ft_notes_core::note::{FolderId, NoteId, Picture, Source, Style};
use ft_notes_core::search::Found;
use gpui::{
    prelude::*, px, App, AsyncApp, Bounds, Context, Entity, FocusHandle, Focusable, KeyDownEvent,
    Pixels, Point, ScrollHandle, SharedString, Subscription, TitlebarOptions,
    UniformListScrollHandle, Window, WindowBounds, WindowHandle, WindowKind, WindowOptions,
};

use crate::glass::Backdrop;
use crate::note_editor::{NoteEditor, NoteEditorEvent, NoteHost, NoteTexts, PicturePlace};
use crate::picture_view::{PictureView, PictureViewEvent};
use crate::text_field::{TextField, TextFieldEvent};

mod draw;

#[cfg(test)]
mod tests;

/// The window's own size, and its smallest, in logical units.
pub const DEFAULT_SIZE: (f32, f32) = (960.0, 640.0);
pub const MIN_SIZE: (f32, f32) = (700.0, 420.0);

const PLACEHOLDER: Text = Text::new("写点什么", "Start writing");
const FOLDER: Text = Text::new("文件夹的名称", "Folder name");
const MISSING: Text = Text::new("图片不见了，或者已经损坏", "This image is missing or damaged");
const SEARCH: Text = Text::new("搜索笔记", "Search notes");
/// The most UTF-16 units of a folder's name.
const NAME_LIMIT: usize = 60;
const BODY_SIZE: f32 = 14.0;

/// An entry of the column of folders.
#[derive(Clone, PartialEq)]
pub struct FolderRow {
    pub place: Place,
    pub name: String,
    pub count: usize,
}

/// A note in the list (REQ-1107).
#[derive(Clone, PartialEq)]
pub struct NoteRow {
    pub name: String,
    pub preview: String,
    /// When it was changed, or how many days are left (REQ-1133).
    pub time: String,
    pub pinned: bool,
    pub chosen: bool,
}

/// The name of a folder is being typed: of this one, or of a new one.
#[derive(Clone, PartialEq)]
pub struct Naming {
    pub folder: Option<FolderId>,
    /// What is in the box at first.
    pub name: String,
    /// Another number for each time it is asked for.
    pub number: u32,
    /// Why the last name was not taken.
    pub refused: String,
}

/// A line at the foot of the window.
#[derive(Clone, PartialEq)]
pub struct Said {
    pub id: u32,
    pub text: String,
    pub warning: bool,
    pub button: Option<&'static str>,
    /// The person can take it away.
    pub closes: bool,
}

/// Everything one frame draws, but for the rows and the note itself. It holds the person's words, so it has no `Debug`
/// (SAFE-1105).
#[derive(Clone)]
pub struct Scene {
    pub folders: Vec<FolderRow>,
    pub place: Place,
    /// The folders can be changed (SAFE-1102).
    pub folders_change: bool,
    pub naming: Option<Naming>,
    pub notes: Rc<[NoteId]>,
    pub shown: Option<NoteId>,
    /// What the list says when it has no note.
    pub empty: String,
    /// What is searched for, and another number each time the host has put it in the box.
    pub searched: (String, u32),
    pub everywhere: bool,
    /// The note shown, if there is one: it can be edited, it is pinned.
    pub editable: bool,
    pub pinned: bool,
    /// Several notes are chosen.
    pub several: usize,
    pub said: Vec<Said>,
}

impl Default for Scene {
    fn default() -> Scene {
        Scene {
            folders: Vec::new(),
            place: Place::All,
            folders_change: false,
            naming: None,
            notes: Rc::new([]),
            shown: None,
            empty: String::new(),
            searched: Default::default(),
            everywhere: false,
            editable: false,
            pinned: false,
            several: 0,
            said: Vec::new(),
        }
    }
}

/// What the person did. It can hold what was typed, so it has no `Debug` (SAFE-1105).
#[derive(Clone, PartialEq)]
pub enum Event {
    Go(Place),
    Choose(NoteId, Choice),
    /// The note this many places further down is to be shown.
    Step {
        by: isize,
        extend: bool,
    },
    ChooseAll,
    /// The committed text of the search box, after the person changed it.
    Search(String),
    Everywhere(bool),
    Create,
    /// These are about the chosen notes.
    Pin,
    Delete,
    Restore,
    DeleteForGood,
    /// 最近删除 is to be emptied.
    Empty,
    /// The note that is dragged, or all chosen ones when it is one of them.
    Drop {
        note: NoteId,
        to: Place,
    },
    NewFolder,
    Named(String),
    /// The name is not wanted any more.
    NotNamed,
    MoveFolder {
        id: FolderId,
        to: usize,
    },
    /// A menu is asked for. `at` is where it comes up, in physical pixels of the window.
    NoteMenu {
        note: NoteId,
        at: (i32, i32),
    },
    /// Not for 最近删除.
    FolderMenu {
        place: Place,
        at: (i32, i32),
    },
    PictureMenu {
        at: (i32, i32),
    },
    /// Files are to be chosen (REQ-1116).
    AddPictures,
    /// The button of a line at the foot, or its cross.
    Answer(u32),
    Dismiss(u32),
    /// From the editor.
    Changed,
    TooLong,
    PicturesGone,
    Minimise,
    Maximise,
    Close,
}

/// The other side of the window.
pub trait NotesHost {
    fn scene(&self) -> Rc<Scene>;
    /// A row of the list, asked for when it is drawn.
    fn row(&self, note: NoteId) -> Option<NoteRow>;
    /// The note shown.
    fn note(&self) -> Rc<dyn NoteHost>;
    /// Called from inside GPUI's handling of an input message: the host must not show, hide, move, size or activate a
    /// window, or open a dialog, before it returns.
    fn event(&self, event: Event);
}

fn note_texts() -> NoteTexts {
    NoteTexts { placeholder: PLACEHOLDER.s().into(), missing: MISSING.s().into() }
}

/// What has the keyboard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Note,
    List,
    Search,
}

pub struct NotesView {
    host: Rc<dyn NotesHost>,
    editor: Entity<NoteEditor>,
    /// REQ-1120.
    picture: Option<(Entity<PictureView>, Subscription)>,
    search: Entity<TextField>,
    /// The number of the last [`Scene::searched`] put in the box.
    searched: u32,
    /// The box for a folder's name, and the number of the [`Naming`] it is for.
    name: Entity<TextField>,
    naming: Option<u32>,
    /// The box as it was brought into sight last: its number, and whether a reason stands under it.
    name_in_sight: Option<(u32, bool)>,
    list_focus: FocusHandle,
    list_scroll: UniformListScrollHandle,
    /// The note that was brought into sight last.
    listed: Option<NoteId>,
    folders_scroll: ScrollHandle,
    /// The system rounds the native window's corners.
    rounded: bool,
    backdrop: Backdrop,
    _heard: Vec<Subscription>,
}

impl NotesView {
    pub fn new(host: Rc<dyn NotesHost>, window: &mut Window, cx: &mut Context<Self>) -> NotesView {
        let editor = cx.new(|cx| NoteEditor::new(host.note(), note_texts(), px(BODY_SIZE), cx));
        let search = cx.new(|cx| TextField::new(SEARCH.s(), px(crate::bar::FIELD_FONT), cx).tab_stop());
        let name = cx.new(|cx| {
            TextField::new(FOLDER.s(), px(draw::FONT), cx)
                .tab_stop()
                .limit(NAME_LIMIT)
        });
        let name_focus = name.focus_handle(cx);
        let heard = vec![
            cx.observe(&editor, |_, _, cx| cx.notify()),
            cx.subscribe_in(&editor, window, |this, _, event, window, cx| match event {
                NoteEditorEvent::Changed => this.host.event(Event::Changed),
                NoteEditorEvent::TooLong => this.host.event(Event::TooLong),
                NoteEditorEvent::PicturesGone => this.host.event(Event::PicturesGone),
                NoteEditorEvent::OpenPicture(picture) => this.look_at(*picture, window, cx),
            }),
            cx.subscribe(&search, |this, field, event, cx| {
                if matches!(event, TextFieldEvent::Changed) {
                    this.host.event(Event::Search(field.read(cx).committed()));
                }
            }),
            cx.on_blur(&name_focus, window, |this, window, cx| {
                // Only this window's own: another program in front takes the keyboard for a while.
                if window.is_window_active() {
                    this.name_done(cx);
                }
            }),
            cx.observe_window_activation(window, |_, window, cx| {
                // A release of a drag would not reach the window any more.
                if !window.is_window_active() {
                    cx.stop_active_drag(window);
                }
            }),
        ];
        NotesView {
            host,
            editor,
            picture: None,
            search,
            searched: 0,
            name,
            naming: None,
            name_in_sight: None,
            list_focus: cx.focus_handle().tab_index(0).tab_stop(true),
            list_scroll: UniformListScrollHandle::new(),
            listed: None,
            folders_scroll: ScrollHandle::new(),
            rounded: false,
            backdrop: Backdrop::default(),
            _heard: heard,
        }
    }

    /// The language of the interface changed (04's REQ-442).
    fn language_changed(&mut self, cx: &mut Context<Self>) {
        self.editor.update(cx, |e, cx| e.set_texts(note_texts(), cx));
        for (field, says) in [(&self.search, SEARCH), (&self.name, FOLDER)] {
            field.update(cx, |f, cx| f.set_placeholder(says.s(), cx));
        }
        if let Some((view, _)) = &self.picture {
            view.update(cx, |v, cx| v.set_missing(MISSING.s(), cx));
        }
        cx.notify();
    }

    fn focus(&mut self, part: Part, window: &mut Window, cx: &mut Context<Self>) {
        self.picture = None;
        let focus = match part {
            // Without a note there is no editor to have the keyboard.
            Part::Note if self.host.scene().shown.is_none() => self.list_focus.clone(),
            Part::Note => self.editor.focus_handle(cx),
            Part::List => self.list_focus.clone(),
            Part::Search => self.search.focus_handle(cx),
        };
        window.focus(&focus, cx);
        cx.notify();
    }

    fn look_at(&mut self, picture: Picture, window: &mut Window, cx: &mut Context<Self>) {
        let loader = self.host.note().pictures();
        let view = cx.new(|cx| PictureView::new(picture, loader, MISSING.s(), cx));
        window.focus(&view.focus_handle(cx), cx);
        let closed = cx.subscribe_in(&view, window, |this, _, event, window, cx| match event {
            PictureViewEvent::Close => this.focus(Part::Note, window, cx),
        });
        self.picture = Some((view, closed));
        cx.notify();
    }

    /// The name in the box is wanted, unless nothing was typed.
    fn name_done(&mut self, cx: &mut Context<Self>) {
        if self.naming.is_none() {
            return;
        }
        let name = self.name.read(cx).committed();
        self.host.event(if name.trim().is_empty() {
            Event::NotNamed
        } else {
            Event::Named(name)
        });
    }

    /// The box for a folder's name follows the scene.
    fn follow_naming(&mut self, scene: &Scene, window: &mut Window, cx: &mut Context<Self>) {
        let number = scene.naming.as_ref().map(|n| n.number);
        if number == self.naming {
            return;
        }
        let was_on = self.name.focus_handle(cx).is_focused(window);
        self.naming = number;
        if let Some(naming) = &scene.naming {
            self.name.update(cx, |f, cx| {
                f.set_text(&naming.name, cx);
                f.offer(cx);
            });
            window.focus(&self.name.focus_handle(cx), cx);
        } else if was_on {
            window.focus(&self.list_focus, cx);
        }
    }

    fn composing(&self, cx: &App) -> bool {
        self.editor.read(cx).composing()
            || [&self.search, &self.name]
                .iter()
                .any(|f| f.read(cx).composing())
    }

    /// The keys of the whole window, which nothing in it took.
    fn on_key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let m = event.keystroke.modifiers;
        if self.composing(cx) || m.alt || m.platform {
            return;
        }
        match (event.keystroke.key.as_str(), m.control, m.shift) {
            ("n", true, false) => {
                if !event.is_held {
                    self.host.event(Event::Create);
                }
            }
            ("escape", false, false) if cx.has_active_drag() => {
                cx.stop_active_drag(window);
            }
            ("f", true, false) => self.focus(Part::Search, window, cx),
            ("tab", false, false) => window.focus_next(cx),
            ("tab", false, true) => window.focus_prev(cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    fn list_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let m = event.keystroke.modifiers;
        if m.alt || m.platform {
            return;
        }
        let page = self.rows_in_sight().max(2) - 1;
        let step = |by| Event::Step {
            by,
            extend: m.shift,
        };
        let told = match (event.keystroke.key.as_str(), m.control) {
            ("down", false) => step(1),
            ("up", false) => step(-1),
            ("pagedown", false) => step(page),
            ("pageup", false) => step(-page),
            ("home", false) => step(isize::MIN / 2),
            ("end", false) => step(isize::MAX / 2),
            ("a", true) => Event::ChooseAll,
            ("delete", false) if !m.shift => Event::Delete,
            ("enter", false) => {
                self.focus(Part::Note, window, cx);
                cx.stop_propagation();
                return;
            }
            _ => return,
        };
        self.host.event(told);
        cx.stop_propagation();
    }

    fn rows_in_sight(&self) -> isize {
        let state = self.list_scroll.0.borrow();
        let high = f32::from(state.base_handle.bounds().size.height);
        (high / draw::NOTE_ROW) as isize
    }

    fn search_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.search.read(cx).composing() || event.keystroke.modifiers.modified() {
            return;
        }
        match event.keystroke.key.as_str() {
            "enter" | "down" => self.focus(Part::List, window, cx),
            "escape" => {
                if self.search.read(cx).text().is_empty() {
                    self.focus(Part::Note, window, cx);
                } else {
                    self.search.update(cx, |f, cx| f.set_text("", cx));
                    self.host.event(Event::Search(String::new()));
                }
            }
            _ => return,
        }
        cx.stop_propagation();
    }

    fn name_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        if self.name.read(cx).composing() || event.keystroke.modifiers.modified() {
            return;
        }
        match event.keystroke.key.as_str() {
            "enter" => self.name_done(cx),
            "escape" => self.host.event(Event::NotNamed),
            _ => return,
        }
        cx.stop_propagation();
    }

    /// The style of the line the caret is in, for the tool bar.
    fn style_shown(&self) -> Option<Style> {
        let mut style = None;
        self.host.note().read(&mut |editor| {
            let line = editor.lines().get(editor.selection().caret.line);
            style = line.and_then(|l| l.words()).map(|w| w.mark.style);
        });
        style
    }
}

/// Where a menu asked for at `at` comes up, in physical pixels of the window.
fn menu_at(at: Point<Pixels>, scale: f32) -> (i32, i32) {
    let physical = |v: Pixels| (f32::from(v) * scale).round() as i32;
    (physical(at.x), physical(at.y))
}

/// The host's hold on the window. Main thread only.
#[derive(Clone)]
pub struct NotesHandle {
    window: WindowHandle<NotesView>,
    cx: AsyncApp,
    hwnd: isize,
}

impl NotesHandle {
    /// The native window, for the host's placing, showing and hiding.
    pub fn hwnd(&self) -> isize {
        self.hwnd
    }

    /// Does `what` to the window now, or right after the message in hand when GPUI is in the middle of one.
    fn act(
        &self,
        what: impl FnOnce(&mut NotesView, &mut Window, &mut Context<NotesView>) + 'static,
    ) {
        let window = self.window;
        let mut what = Some(what);
        let mut act = move |cx: &mut AsyncApp| {
            let done = window.update(cx, |view, window, cx| {
                if let Some(what) = what.take() {
                    what(view, window, cx);
                }
            });
            done.is_ok()
        };
        let mut cx = self.cx.clone();
        if !act(&mut cx) {
            self.cx
                .spawn(async move |cx| {
                    act(cx);
                })
                .detach();
        }
    }

    /// Draws the window again: the host's scene changed.
    pub fn refresh(&self) {
        self.act(|_, _, cx| cx.notify());
    }

    /// The language of the interface changed: the window's own texts are in the new one.
    pub fn language_changed(&self) {
        self.act(|view, _, cx| view.language_changed(cx));
    }

    /// Whether the system rounds the native window's corners: the edge drawn follows them.
    pub fn set_rounded(&self, rounded: bool) {
        self.act(move |view, _, cx| {
            view.rounded = rounded;
            cx.notify();
        });
    }

    /// The host shows another note now, or the same one as it was read again.
    pub fn show_another(&self) {
        self.act(|view, _, cx| {
            view.picture = None;
            view.editor.update(cx, |e, cx| e.show_another(cx));
            cx.notify();
        });
    }

    /// REQ-1130.
    pub fn mark(&self, found: Vec<Found>) {
        self.act(|view, _, cx| view.editor.update(cx, |e, cx| e.mark(found, cx)));
    }

    pub fn focus(&self, part: Part) {
        self.act(move |view, window, cx| view.focus(part, window, cx));
    }

    /// [`NoteEditor::add_pictures`]: files that were chosen for the note shown.
    pub fn add_pictures(&self, sources: Vec<Source>) {
        self.act(|view, _, cx| view.editor.update(cx, |e, cx| e.add_pictures(sources, cx)));
    }

    /// [`NoteEditor::insert_pictures`].
    pub fn insert_pictures(&self, place: PicturePlace, pictures: Vec<Picture>) {
        self.act(move |view, window, cx| {
            view.editor
                .update(cx, |e, cx| e.insert_pictures(place, pictures, window, cx));
        });
    }

    /// Changes the note as a button does, or copies what is selected in it.
    pub fn with_editor(
        &self,
        act: impl FnOnce(&mut NoteEditor, &mut Context<NoteEditor>) + 'static,
    ) {
        self.act(|view, _, cx| view.editor.update(cx, act));
    }

    /// The window is hidden: what it draws takes no memory until it is shown again (PERF-1104).
    pub fn put_away(&self) {
        self.act(|view, window, cx| {
            cx.stop_active_drag(window);
            view.picture = None;
            view.listed = None;
            view.editor.update(cx, |e, _| e.put_away());
        });
    }

    /// Ends a drag with nothing dropped: no release of it will reach the window.
    pub fn cancel_drag(&self) {
        let window = self.window;
        // Never during the message in hand: the capture the window gives up as it handles a release must not take that
        // release's drop with it.
        self.cx
            .spawn(async move |cx| {
                let _ = window.update(cx, |_, window, cx| {
                    cx.stop_active_drag(window);
                });
            })
            .detach();
    }
}

/// Makes the window, hidden: an ordinary one of the taskbar (REQ-1105), with a row for the search box where a title bar
/// would be. It exists a moment later: `ready` gets the handle then. A close asked of it is the host's to take.
pub fn open(
    cx: &mut App,
    host: Rc<dyn NotesHost>,
    title: &str,
    ready: impl FnOnce(gpui::Result<NotesHandle>) + 'static,
) {
    let size = |(width, height)| gpui::size(px(width), px(height));
    let bounds = Bounds::new(Point::default(), size(DEFAULT_SIZE));
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: Some(TitlebarOptions {
            title: Some(SharedString::from(title.to_owned())),
            appears_transparent: true,
            traffic_light_position: None,
        }),
        focus: false,
        show: false,
        kind: WindowKind::Normal,
        is_movable: true,
        is_resizable: true,
        is_minimizable: true,
        window_min_size: Some(size(MIN_SIZE)),
        ..crate::pace::options()
    };
    let opening = cx.open_window(options, move |window, cx| {
        window.on_window_should_close(cx, |_, _| false);
        cx.new(|cx| NotesView::new(host, window, cx))
    });
    cx.spawn(async move |cx| {
        let opened = opening.await.and_then(|window| {
            let hwnd = window.update(cx, |_, window, _| crate::native::hwnd(window))?;
            let none = || gpui::private::anyhow::anyhow!("the notes' window has no native handle");
            Ok(NotesHandle {
                window,
                cx: cx.clone(),
                hwnd: hwnd.ok_or_else(none)?,
            })
        });
        ready(opened);
    })
    .detach();
}
