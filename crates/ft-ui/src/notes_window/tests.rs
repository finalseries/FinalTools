use std::cell::{Cell, RefCell};
use std::sync::Arc;

use ft_notes_core::desk::Desk;
use ft_notes_core::edit::Editor;
use ft_notes_core::note::{title, Title};
use ft_notes_core::notes::Now;
use gpui::{point, Modifiers, MouseButton, TestAppContext, VisualTestContext};

use super::*;
use crate::album::PictureLoader;

/// It does what the program's host does with the window's state, and keeps what it was told.
struct Held {
    desk: RefCell<Desk>,
    naming: RefCell<Option<Naming>>,
    said: RefCell<Vec<Said>>,
    told: RefCell<Vec<Event>>,
}

const NOW: Now = Now { date: 1, tick: 1 };

struct Note(Rc<Held>);

impl NoteHost for Note {
    fn read(&self, look: &mut dyn FnMut(&Editor)) {
        self.0.desk.borrow_mut().read(look);
    }

    fn edit(&self, change: &mut dyn FnMut(&mut Editor)) {
        self.0.desk.borrow_mut().edit(NOW, change);
    }

    fn editable(&self) -> bool {
        self.0.desk.borrow().editable()
    }

    fn pictures(&self) -> PictureLoader {
        Arc::new(|p| Some(image::RgbaImage::new(p.width, p.height)))
    }

    fn take_in(&self, _: PicturePlace, _: Vec<Source>) {}
    fn copied(&self, _: &[Picture]) {}
    fn can_paste(&self, _: &Picture) -> bool {
        false
    }
    fn copy_picture(&self, _: &Picture) {}
    fn picture_is_copied(&self) -> bool {
        false
    }
}

struct Host(Rc<Held>);

impl NotesHost for Host {
    fn scene(&self) -> Rc<Scene> {
        let desk = self.0.desk.borrow();
        let folder = |place, name: &str| FolderRow {
            place,
            name: name.into(),
            count: desk.library().list(place).len(),
        };
        let mut folders = vec![
            folder(Place::All, "全部笔记"),
            folder(Place::Unfiled, "未分类"),
        ];
        for f in desk.library().folders() {
            folders.push(folder(Place::Folder(f.id), &f.name));
        }
        folders.push(folder(Place::Trash, "最近删除"));
        Rc::new(Scene {
            folders,
            place: desk.place(),
            folders_change: true,
            naming: self.0.naming.borrow().clone(),
            notes: desk.list().into(),
            shown: desk.shown(),
            empty: "没有笔记".into(),
            searched: (desk.searched().into(), 0),
            everywhere: desk.searches_everywhere(),
            editable: desk.editable(),
            several: desk.chosen().len(),
            said: self.0.said.borrow().clone(),
            ..Scene::default()
        })
    }

    fn row(&self, note: NoteId) -> Option<NoteRow> {
        let desk = self.0.desk.borrow();
        let name = match title(desk.lines(note)?) {
            Title::Words(name) => name.to_owned(),
            _ => String::new(),
        };
        Some(NoteRow {
            name,
            preview: "下一行".into(),
            time: "今天".into(),
            pinned: true,
            chosen: desk.is_chosen(note),
        })
    }

    fn note(&self) -> Rc<dyn NoteHost> {
        Rc::new(Note(self.0.clone()))
    }

    fn event(&self, event: Event) {
        {
            let mut desk = self.0.desk.borrow_mut();
            match &event {
                Event::Go(place) => desk.go_to(*place),
                Event::Choose(id, how) => desk.choose(*id, *how),
                Event::Step { by, extend } => desk.step(*by, *extend),
                Event::ChooseAll => desk.choose_all(),
                Event::Search(text) => desk.search(text),
                Event::Everywhere(all) => desk.search_everywhere(*all),
                _ => {}
            }
        }
        self.0.told.borrow_mut().push(event);
    }
}

struct Test {
    held: Rc<Held>,
    view: Entity<NotesView>,
    folders: Vec<FolderId>,
    cx: VisualTestContext,
}

impl Test {
    /// Notes 甲, 乙 牛奶 and 丙 in none, 丁 in the first of two folders. 甲 is the first in the list.
    fn new(cx: &mut TestAppContext, notes: usize) -> Test {
        cx.update(|cx| {
            crate::theme::install(cx);
            crate::text_field::bind_keys(cx);
        });
        let next = Rc::new(Cell::new(1u128));
        let new_id = move || {
            next.set(next.get() + 1);
            next.get().to_le_bytes()
        };
        let mut desk = Desk::new(new_id, None);
        desk.load(Some(vec![]), vec![], NOW);
        desk.open();
        let folders = ["工作", "家"].map(|name| desk.create_folder(name, NOW).unwrap());
        let at = |date| Now { date, tick: 1 };
        for n in (0..notes).rev() {
            desk.go_to(Place::All);
            let id = desk.create(true, at(1000 - n as u64));
            let text = match n {
                0 => "甲".to_owned(),
                1 => "乙\n牛奶".into(),
                2 => "丙".into(),
                3 => "丁".into(),
                n => format!("第 {n} 条"),
            };
            let write = |e: &mut Editor| {
                text.split('\n').enumerate().for_each(|(i, line)| {
                    if i > 0 {
                        e.enter().unwrap();
                    }
                    e.type_text(line).unwrap();
                });
            };
            desk.edit(at(1000 - n as u64), write);
            if n == 3 {
                desk.move_to(&[id], Some(folders[0]), NOW);
            }
        }
        let held = Rc::new(Held {
            desk: RefCell::new(desk),
            naming: RefCell::default(),
            said: RefCell::default(),
            told: RefCell::default(),
        });
        let host: Rc<dyn NotesHost> = Rc::new(Host(held.clone()));
        let window = cx.add_window(|window, cx| NotesView::new(host, window, cx));
        let view = window.root(cx).unwrap();
        let mut cx = VisualTestContext::from_window(window.into(), cx);
        cx.update(|window, _| window.activate_window());
        cx.simulate_resize(gpui::size(px(MIN_SIZE.0), px(MIN_SIZE.1)));
        cx.run_until_parked();
        Test {
            held,
            view,
            folders: folders.to_vec(),
            cx,
        }
    }

    fn told(&self) -> Vec<Event> {
        std::mem::take(&mut *self.held.told.borrow_mut())
    }

    fn redraw(&mut self) {
        self.view.update(&mut self.cx, |_, cx| cx.notify());
        self.cx.run_until_parked();
    }

    fn middle(&mut self, what: &'static str) -> Point<Pixels> {
        let bounds = self.cx.debug_bounds(what);
        bounds.unwrap_or_else(|| panic!("no {what}")).center()
    }

    fn click(&mut self, what: &'static str) {
        self.click_with(what, Modifiers::default());
    }

    fn click_with(&mut self, what: &'static str, modifiers: Modifiers) {
        let at = self.middle(what);
        self.cx.simulate_click(at, modifiers);
        self.redraw();
    }

    fn focus(&mut self, part: Part) {
        let view = self.view.clone();
        self.cx
            .update(|window, cx| view.update(cx, |v, cx| v.focus(part, window, cx)));
        self.redraw();
    }

    fn has_focus(&mut self, part: Part) -> bool {
        let view = self.view.clone();
        self.cx.update(|window, cx| {
            let v = view.read(cx);
            let focus = match part {
                Part::Note => v.editor.focus_handle(cx),
                Part::List => v.list_focus.clone(),
                Part::Search => v.search.focus_handle(cx),
            };
            focus.is_focused(window)
        })
    }

    fn drag(&mut self, from: &'static str, to: &'static str) {
        let (from, to) = (self.middle(from), self.middle(to));
        let none = Modifiers::default();
        self.cx.simulate_mouse_down(from, MouseButton::Left, none);
        for at in [from + point(px(6.0), px(6.0)), to, to] {
            self.cx.simulate_mouse_move(at, MouseButton::Left, none);
        }
        self.cx.simulate_mouse_up(to, MouseButton::Left, none);
        self.redraw();
    }

    fn list(&self) -> Vec<NoteId> {
        self.held.desk.borrow().list()
    }

    fn text(&self) -> String {
        let read = self.held.desk.borrow_mut().read(|e| {
            let words = e.lines().iter().filter_map(|l| l.words());
            words.map(|w| w.text.clone()).collect::<Vec<_>>().join("/")
        });
        read.unwrap_or_default()
    }
}

fn is(told: &[Event], wanted: &[Event]) -> bool {
    told == wanted
}

#[gpui::test]
fn notes_are_chosen_and_folders_looked_at(cx: &mut TestAppContext) {
    let mut t = Test::new(cx, 4);
    let list = t.list();
    t.click("ft-notes-row-1");
    assert!(is(&t.told(), &[Event::Choose(list[1], Choice::Only)]));
    assert!(t.has_focus(Part::List));
    assert_eq!(t.text(), "乙/牛奶");
    t.click_with("ft-notes-row-2", Modifiers::shift());
    t.click_with("ft-notes-row-0", Modifiers::control());
    let wanted = [
        Event::Choose(list[2], Choice::Through),
        Event::Choose(list[0], Choice::Toggle),
    ];
    assert!(is(&t.told(), &wanted));
    t.click("ft-folder-unfiled");
    assert!(is(&t.told(), &[Event::Go(Place::Unfiled)]));
    assert_eq!(t.list().len(), 3);
}

#[gpui::test]
fn the_list_has_keys(cx: &mut TestAppContext) {
    let mut t = Test::new(cx, 40);
    t.focus(Part::List);
    t.cx.simulate_keystrokes("home down shift-down ctrl-a delete");
    let step = |by, extend| Event::Step { by, extend };
    let wanted = [
        step(isize::MIN / 2, false),
        step(1, false),
        step(1, true),
        Event::ChooseAll,
        Event::Delete,
    ];
    assert!(is(&t.told(), &wanted));
    // What is shown comes into sight.
    t.cx.simulate_keystrokes("end");
    t.redraw();
    assert_eq!(t.held.desk.borrow().shown(), t.list().last().copied());
    assert!(t.cx.debug_bounds("ft-notes-row-39").is_some());
    t.cx.simulate_keystrokes("enter");
    assert!(t.has_focus(Part::Note));
}

/// REQ-1102 and the keys of the whole window.
#[gpui::test]
fn the_window_has_keys_wherever_the_keyboard_is(cx: &mut TestAppContext) {
    let mut t = Test::new(cx, 4);
    for part in [Part::Note, Part::List, Part::Search] {
        t.focus(part);
        t.told();
        t.cx.simulate_keystrokes("ctrl-n");
        assert!(is(&t.told(), &[Event::Create]), "{part:?}");
        t.cx.simulate_keystrokes("ctrl-f");
        assert!(t.has_focus(Part::Search));
    }
    // An input method has the keys while it composes.
    t.focus(Part::Note);
    let editor = t.view.read_with(&t.cx, |v, _| v.editor.clone());
    t.cx.update(|window, cx| {
        editor.update(cx, |e, cx| {
            use gpui::EntityInputHandler;
            e.replace_and_mark_text_in_range(None, "ni", Some(2..2), window, cx);
        });
    });
    t.told();
    t.cx.simulate_keystrokes("ctrl-n ctrl-f");
    assert!(t.told().is_empty() && t.has_focus(Part::Note));
}

/// REQ-1130.
#[gpui::test]
fn the_box_searches(cx: &mut TestAppContext) {
    let mut t = Test::new(cx, 4);
    t.focus(Part::Search);
    t.cx.simulate_input("牛奶");
    t.redraw();
    assert_eq!(t.list().len(), 1);
    assert!(t.cx.debug_bounds("ft-search-all").is_none(), "it is all");
    t.click("ft-folder-unfiled");
    t.click("ft-search-all");
    assert!(t.held.desk.borrow().searches_everywhere());
    t.click("ft-search-here");
    assert!(!t.held.desk.borrow().searches_everywhere());
    t.focus(Part::Search);
    t.cx.simulate_keystrokes("escape");
    assert_eq!(t.held.desk.borrow().searched(), "");
    assert!(t.has_focus(Part::Search), "first the text goes");
    t.cx.simulate_keystrokes("escape");
    assert!(t.has_focus(Part::Note));
}

/// REQ-1109: the tool bar, with the keyboard in the note before and after.
#[gpui::test]
fn the_tool_bar_switches_the_line(cx: &mut TestAppContext) {
    let mut t = Test::new(cx, 1);
    t.focus(Part::Note);
    let style = |t: &mut Test| t.view.read_with(&t.cx, |v, _| v.style_shown());
    t.click("ft-style-todo");
    assert_eq!(style(&mut t), Some(Style::Todo));
    assert!(t.has_focus(Part::Note));
    assert!(is(&t.told(), &[Event::Changed]));
    t.click("ft-style-heading");
    assert_eq!(style(&mut t), Some(Style::Heading));
    t.cx.simulate_input("乙");
    assert_eq!(t.text(), "甲乙");
    // The other buttons do not take the keyboard away either.
    t.told();
    for (button, event) in [
        ("ft-note-picture", Event::AddPictures),
        ("ft-note-pin", Event::Pin),
        ("ft-note-delete", Event::Delete),
        ("ft-notes-new", Event::Create),
        ("ft-notes-min", Event::Minimise),
        ("ft-notes-max", Event::Maximise),
        ("ft-close", Event::Close),
    ] {
        t.click(button);
        assert!(is(&t.told(), &[event]), "{button}");
        assert!(t.has_focus(Part::Note), "{button}");
    }
}

/// REQ-1126 and REQ-1125.
#[gpui::test]
fn notes_and_folders_are_dragged(cx: &mut TestAppContext) {
    let mut t = Test::new(cx, 4);
    let (note, folders) = (t.list()[1], t.folders.clone());
    let folder: Vec<&'static str> = folders
        .iter()
        .map(|id| &*format!("ft-folder-{id}").leak())
        .collect();
    t.drag("ft-notes-row-1", folder[1]);
    let to = Place::Folder(folders[1]);
    assert!(is(&t.told(), &[Event::Drop { note, to }]));
    t.drag("ft-notes-row-1", "ft-folder-trash");
    let to = Place::Trash;
    assert!(is(&t.told(), &[Event::Drop { note, to }]));
    t.drag("ft-notes-row-1", "ft-folder-all");
    t.drag("ft-notes-row-1", "ft-notes-note");
    assert!(t.told().is_empty());

    t.drag(folder[1], folder[0]);
    let id = folders[1];
    assert!(is(&t.told(), &[Event::MoveFolder { id, to: 0 }]));
    t.drag(folder[0], "ft-folder-unfiled");
    let told = t.told();
    assert!(!told.iter().any(|e| matches!(e, Event::MoveFolder { .. })));
}

/// The pointer of a press seldom stands quite still, and GPUI has a drag after 2 pixels.
#[gpui::test]
fn a_press_that_slips_on_its_row_is_a_press(cx: &mut TestAppContext) {
    let mut t = Test::new(cx, 3);
    let (note, folder) = (t.list()[1], t.folders[0]);
    t.drag("ft-notes-row-1", "ft-notes-row-1");
    assert!(is(&t.told(), &[Event::Choose(note, Choice::Only)]));
    let row: &'static str = format!("ft-folder-{folder}").leak();
    t.drag(row, row);
    assert!(is(&t.told(), &[Event::Go(Place::Folder(folder))]));
}

/// REQ-1125: a name is typed in the folder's place.
#[gpui::test]
fn a_folder_is_named(cx: &mut TestAppContext) {
    let mut t = Test::new(cx, 1);
    t.click("ft-notes-new-folder");
    assert!(is(&t.told(), &[Event::NewFolder]));
    let naming = |folder, name: &str, number| Naming {
        folder,
        name: name.into(),
        number,
        refused: String::new(),
    };
    t.held.naming.replace(Some(naming(None, "", 1)));
    t.redraw();
    t.cx.simulate_input("旅行");
    t.cx.simulate_keystrokes("enter");
    assert!(is(&t.told(), &[Event::Named("旅行".into())]));
    // It was refused: the box stays, with what was typed.
    let mut refused = naming(None, "", 1);
    refused.refused = "已经有这个名称".into();
    t.held.naming.replace(Some(refused));
    t.redraw();
    t.cx.simulate_input("二");
    t.cx.simulate_keystrokes("enter");
    assert!(is(&t.told(), &[Event::Named("旅行二".into())]));
    t.cx.simulate_keystrokes("escape");
    assert!(is(&t.told(), &[Event::NotNamed]));
    t.held.naming.replace(None);
    t.redraw();
    assert!(t.cx.debug_bounds("ft-notes-name").is_none());

    // Another name begins with the old one selected; a press elsewhere takes it.
    let id = t.folders[0];
    t.held.naming.replace(Some(naming(Some(id), "工作", 2)));
    t.redraw();
    t.cx.simulate_input("上班");
    t.click("ft-notes-row-0");
    let told = t.told();
    let names = told.iter().filter_map(|e| match e {
        Event::Named(name) => Some(name.as_str()),
        _ => None,
    });
    assert_eq!(names.collect::<Vec<_>>(), ["上班"]);
}

/// REQ-1133: nothing in 最近删除 can be edited.
#[gpui::test]
fn a_deleted_note_has_other_tools(cx: &mut TestAppContext) {
    let mut t = Test::new(cx, 2);
    let first = t.list()[0];
    t.held.desk.borrow_mut().trash(&[first], NOW);
    t.click("ft-folder-trash");
    assert!(t.cx.debug_bounds("ft-style-body").is_none());
    t.told();
    for (button, event) in [
        ("ft-note-restore", Event::Restore),
        ("ft-note-gone", Event::DeleteForGood),
        ("ft-notes-empty", Event::Empty),
    ] {
        t.click(button);
        assert!(is(&t.told(), &[event]), "{button}");
    }
}

#[gpui::test]
fn without_a_note_there_is_a_way_to_make_one(cx: &mut TestAppContext) {
    let mut t = Test::new(cx, 0);
    t.click("ft-notes-first");
    assert!(is(&t.told(), &[Event::Create]));
}

#[gpui::test]
fn the_lines_at_the_foot_are_answered(cx: &mut TestAppContext) {
    let mut t = Test::new(cx, 1);
    let said = |id, button, closes| Said {
        id,
        text: "说明".into(),
        warning: id == 1,
        button,
        closes,
    };
    let both = vec![said(1, None, false), said(2, Some("撤销"), true)];
    t.held.said.replace(both);
    t.redraw();
    assert!(t.cx.debug_bounds("ft-said-dismiss-1").is_none());
    t.click("ft-said-answer-2");
    t.click("ft-said-dismiss-2");
    assert!(is(&t.told(), &[Event::Answer(2), Event::Dismiss(2)]));
}

/// REQ-1120.
#[gpui::test]
fn a_picture_is_looked_at_and_escape_goes_back(cx: &mut TestAppContext) {
    let mut t = Test::new(cx, 1);
    let picture = Picture {
        sha256: ft_notes_core::note::Digest([1; 32]),
        format: ft_notes_core::note::Format::Png,
        width: 40,
        height: 30,
    };
    let view = t.view.clone();
    // What is said at the foot is not covered (REQ-1136).
    t.held.said.replace(vec![Said {
        id: 1,
        text: "没有保存成功".into(),
        warning: true,
        button: None,
        closes: true,
    }]);
    t.cx.update(|window, cx| view.update(cx, |v, cx| v.look_at(picture, window, cx)));
    t.redraw();
    t.click("ft-said-dismiss-1");
    assert!(is(&t.told(), &[Event::Dismiss(1)]));
    t.redraw();
    assert!(!t.has_focus(Part::Note));
    // What is behind it takes no press.
    t.click("ft-notes-row-0");
    assert!(t.told().is_empty());
    t.cx.simulate_keystrokes("escape");
    assert!(t.has_focus(Part::Note));
    assert!(t.view.read_with(&t.cx, |v, _| v.picture.is_none()));
}

/// REQ-1125: the box, and the reason under it, are in sight however many folders there are.
#[gpui::test]
fn the_box_for_a_name_comes_into_sight(cx: &mut TestAppContext) {
    let mut t = Test::new(cx, 1);
    for n in 0..40 {
        let made = t
            .held
            .desk
            .borrow_mut()
            .create_folder(&format!("夹 {n}"), NOW);
        made.unwrap();
    }
    let mut naming = Naming {
        folder: None,
        name: String::new(),
        number: 1,
        refused: String::new(),
    };
    t.held.naming.replace(Some(naming.clone()));
    let bottom = |t: &mut Test| {
        t.redraw();
        let button = t.cx.debug_bounds("ft-notes-new-folder").unwrap();
        let bounds = t.cx.debug_bounds("ft-notes-name").unwrap();
        assert!(bounds.top() > px(crate::bar::HEIGHT) && bounds.bottom() <= button.top());
        bounds.size.height
    };
    let without = bottom(&mut t);
    naming.refused = "已经有这个名称".into();
    t.held.naming.replace(Some(naming));
    assert!(bottom(&mut t) > without);
}

/// Without a note there is no editor, so the list keeps the keyboard.
#[gpui::test]
fn enter_in_an_empty_list_leaves_the_keyboard_there(cx: &mut TestAppContext) {
    let mut t = Test::new(cx, 1);
    t.focus(Part::Search);
    t.cx.simulate_input("没有");
    t.cx.simulate_keystrokes("down enter");
    assert!(t.has_focus(Part::List));
    t.focus(Part::Search);
    t.cx.simulate_keystrokes("escape");
    t.click("ft-folder-trash");
    t.focus(Part::Search);
    t.cx.simulate_keystrokes("escape");
    assert!(t.has_focus(Part::List));
}
