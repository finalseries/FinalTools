//! How the notes' window looks: the row at the top, the folders, the list, the note with its tool bar, and the lines at
//! the foot.

use ft_common::{tr, trf};
use std::rc::Rc;

use ft_notes_core::desk::Choice;
use ft_notes_core::library::Place;
use ft_notes_core::note::{FolderId, NoteId, Style};
use gpui::{
    div, prelude::*, px, uniform_list, AnyElement, App, ClickEvent, Context, Div, DragMoveEvent,
    Entity, FontWeight, Hsla, Modifiers, MouseButton, Render, ScrollStrategy, SharedString,
    Stateful, Window,
};

use super::{menu_at, Event, FolderRow, Naming, NoteRow, NotesView, Part, Said, Scene};
use crate::bar;
use crate::glass::{self, Glassy};
use crate::listing;
use crate::note_editor::NoteEditor;
use crate::picture_view::PictureView;
use crate::text_field::TextField;
use crate::theme::{Theme, GLYPH_FONT, UI_FONT};

pub(super) const FONT: f32 = 13.0;
const SMALL: f32 = 12.0;
const LINE: f32 = 20.0;
const FOLDERS: f32 = 168.0;
const FOLDER_ROW: f32 = 32.0;
const LIST: f32 = 232.0;
pub(super) const NOTE_ROW: f32 = 56.0;
/// The rows over the list and over the note.
const HEAD: f32 = 40.0;
const PILL: f32 = 26.0;
/// The space left of the note and right of it.
const NOTE_PAD: f32 = 22.0;

const ADD: &str = "\u{E710}";
const PIN: &str = "\u{E718}";
const UNPIN: &str = "\u{E77A}";
const BIN: &str = "\u{E74D}";
const CROSS: &str = "\u{E711}";

/// A note under the pointer, or all chosen ones.
#[derive(Clone)]
struct DragNote {
    note: NoteId,
    says: SharedString,
}

/// A folder under the pointer, and its place among the folders.
#[derive(Clone)]
struct DragFolder {
    id: FolderId,
    at: usize,
    name: SharedString,
}

/// What follows the pointer.
struct Ghost(SharedString);

impl Render for Ghost {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = Theme::of(cx);
        div()
            .h(px(FOLDER_ROW))
            .max_w(px(LIST))
            .px(px(10.0))
            .flex()
            .items_center()
            .rounded(px(glass::ROW_RADIUS))
            .border_1()
            .border_color(t.selected_background)
            .bg(t.background)
            .font_family(UI_FONT)
            .text_size(px(FONT))
            .line_height(px(LINE))
            .text_color(t.text)
            .child(one_line(self.0.clone()))
    }
}

fn shared(text: &str) -> SharedString {
    SharedString::from(text.to_owned())
}

/// A text that ends with dots where there is no more room.
fn one_line(text: impl Into<SharedString>) -> Div {
    div()
        .min_w_0()
        .whitespace_nowrap()
        .overflow_hidden()
        .text_ellipsis()
        .child(text.into())
}

fn glyph(glyph: &'static str, size: f32) -> Div {
    div()
        .flex_none()
        .font_family(GLYPH_FONT)
        .text_size(px(size))
        .child(glyph)
}

/// A line between two columns; it takes one unit of room.
fn upright(t: &Theme) -> Div {
    div().flex_none().w(px(1.0)).h_full().bg(t.line)
}

/// A button the Tab key stops at. A press on it leaves the keyboard where it is, so what an input method composes stays.
fn button(
    id: &'static str,
    t: &Theme,
    act: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let accent = t.selected_background;
    div()
        .id(id)
        .debug_selector(move || id.into())
        .tab_index(0)
        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
        .flex_none()
        .h(px(PILL))
        .flex()
        .items_center()
        .justify_center()
        .gap(px(5.0))
        .rounded_full()
        .border_1()
        .border_color(gpui::transparent_black())
        .whitespace_nowrap()
        .cursor_pointer()
        .focus_visible(move |s| s.border_color(accent))
        .on_click(act)
}

/// A button with words, on the window's ground.
fn pill(
    id: &'static str,
    label: &'static str,
    t: &Theme,
    act: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let (t, hover) = (*t, t.raised_hover);
    let accent = t.selected_background;
    button(id, &t, act)
        .px(px(11.0))
        .raised(&t)
        .focus_visible(move |s| s.border_color(accent))
        .text_size(px(SMALL))
        .hover(move |s| glass::lit(s, &t, hover))
        .child(label)
}

/// A button that is on or off, or one of several.
fn choice(
    id: &'static str,
    label: &'static str,
    on: bool,
    t: &Theme,
    act: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let t = *t;
    button(id, &t, act)
        .px(px(9.0))
        .text_size(px(SMALL))
        .when(on, |d| d.accented(&t).text_color(t.selected_text))
        .when(!on, |d| d.hover(move |s| glass::lit(s, &t, t.hover)))
        .child(label)
}

/// A round button with a sign.
fn sign(
    id: &'static str,
    which: &'static str,
    size: f32,
    t: &Theme,
    act: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let t = *t;
    button(id, &t, act)
        .w(px(PILL))
        .hover(move |s| glass::lit(s, &t, t.hover))
        .child(glyph(which, size))
}

fn place_key(place: Place) -> SharedString {
    match place {
        Place::All => "ft-folder-all".into(),
        Place::Unfiled => "ft-folder-unfiled".into(),
        Place::Trash => "ft-folder-trash".into(),
        Place::Folder(id) => format!("ft-folder-{id}").into(),
    }
}

fn place_glyph(place: Place) -> &'static str {
    match place {
        // Library, Page, Folder, Delete.
        Place::All => "\u{E8F1}",
        Place::Unfiled => "\u{E7C3}",
        Place::Folder(_) => "\u{E8B7}",
        Place::Trash => BIN,
    }
}

impl NotesView {
    fn tell(&self, event: Event) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        let host = self.host.clone();
        move |_, _, _| host.event(event.clone())
    }

    fn top(&mut self, t: &Theme, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (view, full) = (cx.entity(), window.is_maximized());
        let caption = |id, which, event| {
            sign(id, which, 11.0, t, self.tell(event))
                .occlude()
                .w(px(30.0))
                .h(px(30.0))
        };
        let (narrow, wide) = ("\u{E923}", "\u{E922}");
        bar::row(0.0)
            .child(glass::hairline(t, 0.0).bottom_0())
            .child(bar::chip(t, tr!("笔记", "Notes"), false, None::<fn()>))
            .child(
                bar::field(t, &self.search, 1, None, cx)
                    .debug_selector(|| "ft-notes-search".into())
                    .on_key_down(move |event, window, cx| {
                        view.update(cx, |v, cx| v.search_key(event, window, cx))
                    }),
            )
            .child(
                pill("ft-notes-new", tr!("新建笔记", "New Note"), t, self.tell(Event::Create))
                    .occlude()
                    .mx(px(bar::GAP)),
            )
            .child(caption("ft-notes-min", "\u{E921}", Event::Minimise))
            .child(caption(
                "ft-notes-max",
                if full { narrow } else { wide },
                Event::Maximise,
            ))
            .child(caption("ft-close", "\u{E8BB}", Event::Close))
    }

    // ---- Folders ----

    fn folders(
        &mut self,
        scene: &Rc<Scene>,
        t: &Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let naming = scene.naming.as_ref();
        let mut rows: Vec<AnyElement> = Vec::with_capacity(scene.folders.len() + 1);
        let (mut at, mut box_at) = (0, None);
        for row in &scene.folders {
            let Place::Folder(id) = row.place else {
                if row.place == Place::Trash {
                    // A new folder comes after the others.
                    if let Some(naming) = naming.filter(|n| n.folder.is_none()) {
                        box_at = Some(rows.len());
                        rows.push(self.name_box(naming, t, cx));
                    }
                }
                rows.push(self.folder(row, None, scene, t, window).into_any_element());
                continue;
            };
            rows.push(match naming.filter(|n| n.folder == Some(id)) {
                Some(naming) => {
                    box_at = Some(rows.len());
                    self.name_box(naming, t, cx)
                }
                None => self
                    .folder(row, Some((id, at)), scene, t, window)
                    .into_any_element(),
            });
            at += 1;
        }
        // The box and the reason under it come into sight. The person may scroll away from them then.
        let sight = naming.map(|n| (n.number, !n.refused.is_empty()));
        if std::mem::replace(&mut self.name_in_sight, sight) != sight {
            if let Some(at) = box_at {
                self.folders_scroll.scroll_to_item(at);
            }
        }
        let column = div()
            .id("ft-notes-folders")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.folders_scroll)
            .flex()
            .flex_col()
            .py(px(6.0))
            .children(rows);
        div()
            .flex_none()
            .w(px(FOLDERS))
            .h_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .child(column)
                    .child(listing::bar_of_scroll(self.folders_scroll.clone(), t)),
            )
            .children(scene.folders_change.then(|| {
                let t = *t;
                let new = button("ft-notes-new-folder", &t, self.tell(Event::NewFolder))
                    .px(px(10.0))
                    .text_size(px(SMALL))
                    .text_color(t.secondary)
                    .hover(move |s| glass::lit(s, &t, t.hover))
                    .child(glyph(ADD, 10.0))
                    .child(tr!("新建文件夹", "New Folder"));
                div().flex_none().p(px(8.0)).flex().child(new)
            }))
    }

    fn folder(
        &self,
        row: &FolderRow,
        own: Option<(FolderId, usize)>,
        scene: &Scene,
        t: &Theme,
        window: &Window,
    ) -> Stateful<Div> {
        let (t, place) = (*t, row.place);
        let chosen = scene.place == place;
        let (first, second): (Hsla, Hsla) = match chosen {
            true => (t.selected_text.into(), t.selected_text.into()),
            false => (t.text.into(), t.secondary.into()),
        };
        let accent = t.selected_background;
        let (go, drop, menu, put) = (
            self.host.clone(),
            self.host.clone(),
            self.host.clone(),
            self.host.clone(),
        );
        let scale = window.scale_factor();
        let key = place_key(place);
        let selector = key.to_string();
        let shape = div()
            .id(key)
            .debug_selector(move || selector)
            .tab_index(0)
            .relative()
            .flex_none()
            .w_full()
            .h(px(FOLDER_ROW))
            .px(px(14.0))
            .flex()
            .items_center()
            .gap(px(8.0))
            .cursor_pointer();
        let shape = match chosen {
            true => shape.child(glass::row_mark(&t)),
            false => shape.group("ft-folder").child(
                glass::row_box().group_hover("ft-folder", move |s| glass::lit(s, &t, t.hover)),
            ),
        };
        let shape = shape
            .focus_visible(move |s| s.border_1().border_color(accent))
            .on_click(move |_, _, _| go.event(Event::Go(place)))
            // A note on its way here (REQ-1126). 全部笔记 is no folder.
            .when(place != Place::All, |d| {
                d.drag_over::<DragNote>(move |s, _, _, _| glass::lit(s, &t, t.raised_hover))
                    .on_drop::<DragNote>(move |d, _, _| {
                        let note = d.note;
                        drop.event(Event::Drop { note, to: place });
                    })
            })
            .child(glyph(place_glyph(place), 13.0).text_color(second))
            .child(one_line(shared(&row.name)).flex_1().text_color(first))
            .children((row.count > 0).then(|| {
                div()
                    .flex_none()
                    .text_size(px(SMALL))
                    .text_color(second)
                    .child(shared(&row.count.to_string()))
            }));
        let shape = shape.when(place != Place::Trash, |d| {
            d.on_aux_click(move |event, _, _| {
                if event.is_right_click() {
                    let at = menu_at(event.position(), scale);
                    menu.event(Event::FolderMenu { place, at });
                }
            })
        });
        let Some((id, at)) = own.filter(|_| scene.folders_change) else {
            return shape;
        };
        // REQ-1125: another order, and the rest by its menu.
        let name = shared(&row.name);
        shape
            .on_drag(DragFolder { id, at, name }, |d, _, _, cx| {
                cx.new(|_| Ghost(d.name.clone()))
            })
            .drag_over::<DragFolder>(move |s, d, _, _| match d.at.cmp(&at) {
                std::cmp::Ordering::Less => s.border_b_2().border_color(accent),
                std::cmp::Ordering::Equal => s,
                std::cmp::Ordering::Greater => s.border_t_2().border_color(accent),
            })
            .on_drop::<DragFolder>(move |d, _, _| {
                put.event(match d.at == at {
                    // See `note_row`: that was a press, and the pointer slipped.
                    true => Event::Go(place),
                    false => Event::MoveFolder { id: d.id, to: at },
                });
            })
    }

    /// The box a folder's name is typed in, in the folder's place.
    fn name_box(&self, naming: &Naming, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let view = cx.entity();
        div()
            .debug_selector(|| "ft-notes-name".into())
            .flex_none()
            .w_full()
            .px(px(8.0))
            .py(px(2.0))
            .flex()
            .flex_col()
            .gap(px(3.0))
            .on_key_down(move |event, _, cx| view.update(cx, |v, cx| v.name_key(event, cx)))
            .child(
                div()
                    .h(px(28.0))
                    .px(px(8.0))
                    .flex()
                    .items_center()
                    .rounded(px(glass::ROW_RADIUS))
                    .raised(t)
                    .border_color(t.selected_background)
                    .child(TextField::element(&self.name, t.field(), cx)),
            )
            .children((!naming.refused.is_empty()).then(|| {
                div()
                    .px(px(8.0))
                    .text_size(px(SMALL))
                    .line_height(px(17.0))
                    .text_color(t.warning)
                    .child(shared(&naming.refused))
            }))
            .into_any_element()
    }

    // ---- The list ----

    fn list(
        &mut self,
        scene: &Rc<Scene>,
        t: &Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let count = scene.notes.len();
        if self.listed != scene.shown {
            self.listed = scene.shown;
            // One that is shown now comes into sight; otherwise the list stays where the person scrolled it.
            let at = scene.notes.iter().position(|id| Some(*id) == scene.shown);
            if let Some(at) = at {
                self.list_scroll.scroll_to_item(at, ScrollStrategy::Nearest);
            }
        }
        let name = scene.folders.iter().find(|f| f.place == scene.place);
        let name = name.map_or("", |f| f.name.as_str());
        let says = match scene.several {
            0 | 1 => shared(name),
            n => trf!("已选 {n} 条", "{n} selected").into(),
        };
        let searches = !scene.searched.0.trim().is_empty();
        let both = searches && !matches!(scene.place, Place::All | Place::Trash);
        let head = div()
            .flex_none()
            .h(px(HEAD))
            .w_full()
            .px(px(14.0))
            .flex()
            .items_center()
            .gap(px(4.0))
            .child(
                one_line(says)
                    .flex_1()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(14.0)),
            )
            .when(both, |d| {
                let (here, all) = (Event::Everywhere(false), Event::Everywhere(true));
                let on = scene.everywhere;
                d.child(choice("ft-search-here", tr!("这里", "Here"), !on, t, self.tell(here)))
                    .child(choice("ft-search-all", tr!("全部", "All"), on, t, self.tell(all)))
            })
            .when(scene.place == Place::Trash && count > 0, |d| {
                d.child(pill("ft-notes-empty", tr!("清空", "Empty"), t, self.tell(Event::Empty)))
            });
        let (host, notes, look) = (self.host.clone(), scene.notes.clone(), *t);
        let (view, scale, several) = (cx.entity(), window.scale_factor(), scene.several);
        let rows = uniform_list("ft-notes-rows", count, move |range, _, _| {
            range
                .filter_map(|at| {
                    let id = *notes.get(at)?;
                    let row = host.row(id)?;
                    Some(note_row(at, id, &row, several, &view, scale, &look))
                })
                .collect()
        })
        .track_scroll(&self.list_scroll)
        .size_full();
        let (keys, scrolled) = (cx.entity(), self.list_scroll.0.borrow().base_handle.clone());
        let body = div()
            .id("ft-notes-list")
            .debug_selector(|| "ft-notes-list".into())
            .track_focus(&self.list_focus)
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .on_key_down(move |event, window, cx| {
                keys.update(cx, |v, cx| v.list_key(event, window, cx))
            })
            .map(|d| match count {
                0 => d.child(
                    div()
                        .px(px(14.0))
                        .py(px(10.0))
                        .text_color(t.secondary)
                        .child(shared(&scene.empty)),
                ),
                _ => d.child(rows).child(listing::bar_of_scroll(scrolled, t)),
            });
        div()
            .flex_none()
            .w(px(LIST))
            .h_full()
            .flex()
            .flex_col()
            .child(head)
            .child(body)
    }

    // ---- The note ----

    fn note(
        &mut self,
        scene: &Scene,
        t: &Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let pane = div().flex_1().min_w_0().h_full().flex().flex_col();
        if scene.shown.is_none() {
            // REQ-1101.
            let nothing = div().text_color(t.secondary).child(tr!("还没有打开笔记", "No Note Selected"));
            let new = pill("ft-notes-first", tr!("新建笔记", "New Note"), t, self.tell(Event::Create));
            return pane
                .items_center()
                .justify_center()
                .gap(px(12.0))
                .when(scene.place != Place::Trash, |d| d.child(nothing).child(new));
        }
        let tools = match scene.editable {
            true => self.tools(scene, t, window, cx).into_any_element(),
            false => self.trash_tools(scene, t).into_any_element(),
        };
        let menu = self.host.clone();
        let (editor, scale) = (self.editor.clone(), window.scale_factor());
        pane.child(tools).child(
            div()
                .debug_selector(|| "ft-notes-note".into())
                .relative()
                .flex_1()
                .min_h_0()
                .w_full()
                .pl(px(NOTE_PAD))
                .pr(px(NOTE_PAD - 12.0))
                .pt(px(4.0))
                .pb(px(8.0))
                .on_mouse_down(MouseButton::Right, move |event, _, cx| {
                    // REQ-1120: a picture's menu, for the one that is selected.
                    if editor.read(cx).selected_picture().is_some() {
                        let at = menu_at(event.position, scale);
                        menu.event(Event::PictureMenu { at });
                    }
                })
                .child(NoteEditor::element(&self.editor, cx))
                .child(NoteEditor::bar(&self.editor, cx)),
        )
    }

    fn tools(
        &mut self,
        scene: &Scene,
        t: &Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let now = self.style_shown();
        let styles = [
            ("ft-style-body", tr!("正文", "Body"), Style::Body),
            ("ft-style-heading", tr!("标题", "Heading"), Style::Heading),
            ("ft-style-item", tr!("项目", "List"), Style::Item),
            ("ft-style-todo", tr!("待办", "To-do"), Style::Todo),
        ];
        let styles = styles.map(|(id, label, style)| {
            let view = cx.entity();
            choice(id, label, now == Some(style), t, move |_, window, cx| {
                view.update(cx, |v, cx| {
                    v.switch_style(style, cx);
                    // The keyboard stays with the note, or comes back to it.
                    v.focus(Part::Note, window, cx);
                });
            })
        });
        let (pin, bin) = (
            sign(
                "ft-note-pin",
                if scene.pinned { UNPIN } else { PIN },
                14.0,
                t,
                self.tell(Event::Pin),
            ),
            sign("ft-note-delete", BIN, 14.0, t, self.tell(Event::Delete)),
        );
        let roomy = f32::from(window.viewport_size().width) > 760.0;
        div()
            .flex_none()
            .h(px(HEAD))
            .w_full()
            .px(px(NOTE_PAD - 9.0))
            .flex()
            .items_center()
            .gap(px(if roomy { 4.0 } else { 1.0 }))
            .children(styles)
            .child(
                div()
                    .flex_none()
                    .w(px(1.0))
                    .h(px(16.0))
                    .mx(px(4.0))
                    .bg(t.line),
            )
            .child(choice(
                "ft-note-picture",
                tr!("图片", "Image"),
                false,
                t,
                self.tell(Event::AddPictures),
            ))
            .child(div().flex_1())
            .child(pin)
            .child(bin)
    }

    /// REQ-1133: what can be done with a note in 最近删除.
    fn trash_tools(&self, scene: &Scene, t: &Theme) -> impl IntoElement {
        let left = scene.shown.and_then(|id| self.host.row(id));
        let left = left.map_or(String::new(), |row| {
            trf!("{}，到期永久删除；不能编辑", "{}, then permanently deleted. You can’t edit it here", row.time)
        });
        div()
            .flex_none()
            .h(px(HEAD))
            .w_full()
            .px(px(NOTE_PAD))
            .flex()
            .items_center()
            .gap(px(6.0))
            .child(one_line(left).flex_1().text_color(t.secondary))
            .child(pill(
                "ft-note-restore",
                tr!("恢复", "Restore"),
                t,
                self.tell(Event::Restore),
            ))
            .child(pill(
                "ft-note-gone",
                tr!("永久删除", "Delete Permanently"),
                t,
                self.tell(Event::DeleteForGood),
            ))
    }

    fn switch_style(&mut self, style: Style, cx: &mut Context<Self>) {
        self.editor.update(cx, |e, cx| {
            e.change(
                |note| {
                    note.switch_style(style);
                    Ok(())
                },
                cx,
            );
        });
    }

    // ---- The foot ----

    fn said(&self, said: &Said, t: &Theme) -> impl IntoElement {
        let (answer, dismiss, id) = (self.host.clone(), self.host.clone(), said.id);
        let look = *t;
        // Several can be there: each has names of its own.
        let own = move |d: Stateful<Div>, what: &'static str| {
            div()
                .debug_selector(move || format!("{what}-{id}"))
                .flex_none()
                .child(d)
        };
        div()
            .relative()
            .flex_none()
            .w_full()
            .min_h(px(36.0))
            .py(px(5.0))
            .pl(px(16.0))
            .pr(px(8.0))
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(glass::hairline(t, 0.0).top_0())
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_color(if said.warning { t.warning } else { t.text })
                    .child(shared(&said.text)),
            )
            .children(said.button.map(|label| {
                let act = move |_: &ClickEvent, _: &mut Window, _: &mut App| {
                    answer.event(Event::Answer(id));
                };
                own(pill("ft-said-button", label, &look, act), "ft-said-answer")
            }))
            .children(said.closes.then(|| {
                let act = move |_: &ClickEvent, _: &mut Window, _: &mut App| {
                    dismiss.event(Event::Dismiss(id));
                };
                own(
                    sign("ft-said-close", CROSS, 10.0, &look, act),
                    "ft-said-dismiss",
                )
            }))
            .id(("ft-said", id as usize))
    }
}

/// The pointer that moves with its button up was let go over another window: that ends the drag, and not the next click.
fn still_held<T>(event: &DragMoveEvent<T>, window: &mut Window, cx: &mut App) {
    if event.event.pressed_button != Some(MouseButton::Left) {
        cx.stop_active_drag(window);
    }
}

fn note_row(
    at: usize,
    id: NoteId,
    row: &NoteRow,
    several: usize,
    view: &Entity<NotesView>,
    scale: f32,
    t: &Theme,
) -> AnyElement {
    let t = *t;
    let (first, second): (Hsla, Hsla) = match row.chosen {
        true => (t.selected_text.into(), t.selected_text.into()),
        false => (t.text.into(), t.secondary.into()),
    };
    let (press, menu) = (view.clone(), view.clone());
    let says = match row.chosen && several > 1 {
        true => trf!("{several} 条笔记", "{several} notes").into(),
        false => shared(&row.name),
    };
    let shape = div()
        .id(("ft-notes-row", at))
        .debug_selector(move || format!("ft-notes-row-{at}"))
        .relative()
        .w_full()
        .h(px(NOTE_ROW))
        .px(px(16.0))
        .flex()
        .flex_col()
        .justify_center()
        .gap(px(1.0))
        .cursor_pointer();
    let shape = match row.chosen {
        true => shape.child(glass::row_mark(&t)),
        false => shape.group("ft-note-row").child(
            glass::row_box().group_hover("ft-note-row", move |s| glass::lit(s, &t, t.hover)),
        ),
    };
    let small = |text: SharedString| one_line(text).text_size(px(SMALL)).text_color(second);
    let slipped = view.clone();
    let how = |m: Modifiers| match (m.control, m.shift) {
        (_, true) => Choice::Through,
        (true, false) => Choice::Toggle,
        _ => Choice::Only,
    };
    shape
        // GPUI takes a press for a drag after 2 pixels. Let go on its own row, it was a press.
        .on_drop::<DragNote>(move |d, window, cx| {
            if d.note == id {
                let how = how(window.modifiers());
                slipped.read(cx).host.event(Event::Choose(id, how));
            }
        })
        .on_click(move |event, window, cx| {
            press.update(cx, |v, cx| {
                v.host.event(Event::Choose(id, how(event.modifiers())));
                if event.click_count() > 1 {
                    v.focus(Part::Note, window, cx);
                }
            });
        })
        .on_aux_click(move |event, _, cx| {
            if event.is_right_click() {
                let at = menu_at(event.position(), scale);
                menu.read(cx).host.event(Event::NoteMenu { note: id, at });
            }
        })
        .on_drag(DragNote { note: id, says }, |d, _, _, cx| {
            cx.new(|_| Ghost(d.says.clone()))
        })
        .child(
            div()
                .w_full()
                .flex()
                .items_center()
                .gap(px(6.0))
                .child(
                    one_line(shared(&row.name))
                        .flex_1()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(first),
                )
                .children(row.pinned.then(|| glyph(PIN, 11.0).text_color(second))),
        )
        .child(
            div()
                .w_full()
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(small(shared(&row.time)).flex_none())
                .child(small(shared(&row.preview)).flex_1()),
        )
        .into_any_element()
}

impl Render for NotesView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = Theme::of(cx);
        self.backdrop.follow(&t, window);
        let scene = self.host.scene();
        if self.searched != scene.searched.1 {
            self.searched = scene.searched.1;
            let text = scene.searched.0.clone();
            self.search.update(cx, |f, cx| f.set_text(&text, cx));
        }
        self.follow_naming(&scene, window, cx);
        let folders = self.folders(&scene, &t, window, cx).into_any_element();
        let list = self.list(&scene, &t, window, cx).into_any_element();
        let note = self.note(&scene, &t, window, cx).into_any_element();
        let said: Vec<AnyElement> = scene
            .said
            .iter()
            .map(|said| self.said(said, &t).into_any_element())
            .collect();
        let picture = self.picture.as_ref().map(|(view, _)| {
            // Opaque: a picture is seen as it is.
            div()
                .absolute()
                .inset_0()
                .occlude()
                .bg(t.background)
                .child(PictureView::element(view, cx))
        });
        div()
            .id("ft-notes")
            .key_context("FtNotes")
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .font_family(UI_FONT)
            .text_size(px(FONT))
            .line_height(px(LINE))
            .text_color(t.text)
            .on_key_down(cx.listener(Self::on_key_down))
            .on_drag_move::<DragNote>(still_held)
            .on_drag_move::<DragFolder>(still_held)
            .child(glass::ground(&t))
            .child(self.top(&t, window, cx))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .flex()
                    .flex_row()
                    .child(folders)
                    .child(upright(&t))
                    .child(list)
                    .child(upright(&t))
                    .child(note)
                    // What is said at the foot stays in sight.
                    .children(picture),
            )
            .children(said)
            // A maximised window has no edge.
            .child(glass::rim(
                &t,
                glass::window_radius(self.rounded && !window.is_maximized()),
            ))
    }
}
