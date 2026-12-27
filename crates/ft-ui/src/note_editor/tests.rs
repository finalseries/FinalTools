use std::cell::RefCell;
use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use ft_notes_core::note::{Body, Digest, Format, Line, LineId, Mark, Picture, TEXT_LIMIT};
use gpui::{
    div, Context, Entity, Modifiers, Render, ScrollDelta, TestAppContext, VisualTestContext,
    WindowHandle,
};

use super::*;

/// One note, as the window's host has it.
struct Held {
    editor: RefCell<Option<Editor>>,
    editable: Cell<bool>,
    /// The pictures without a copy, by the first byte of their digest.
    missing: Arc<Mutex<HashSet<u8>>>,
    /// How often each was read.
    reads: Arc<Mutex<Vec<u8>>>,
    asked: RefCell<Vec<(PicturePlace, Vec<Source>)>>,
    copied: RefCell<Vec<Picture>>,
    /// The picture that was put on the clipboard alone, while it is there.
    alone: Cell<Option<Picture>>,
}

impl NoteHost for Held {
    fn read(&self, look: &mut dyn FnMut(&Editor)) {
        self.editor.borrow().iter().for_each(look);
    }

    fn edit(&self, change: &mut dyn FnMut(&mut Editor)) {
        self.editor.borrow_mut().iter_mut().for_each(change);
    }

    fn editable(&self) -> bool {
        self.editable.get()
    }

    fn pictures(&self) -> PictureLoader {
        let (missing, reads) = (self.missing.clone(), self.reads.clone());
        Arc::new(move |picture| {
            let n = picture.sha256.0[0];
            reads.lock().unwrap().push(n);
            let there = !missing.lock().unwrap().contains(&n);
            there.then(|| image::RgbaImage::new(picture.width, picture.height))
        })
    }

    fn take_in(&self, place: PicturePlace, sources: Vec<Source>) {
        self.asked.borrow_mut().push((place, sources));
    }

    fn copied(&self, pictures: &[Picture]) {
        self.copied.replace(pictures.to_vec());
    }

    fn can_paste(&self, picture: &Picture) -> bool {
        self.copied.borrow().contains(picture)
    }

    fn copy_picture(&self, picture: &Picture) {
        self.alone.set(Some(*picture));
    }

    fn picture_is_copied(&self) -> bool {
        self.alone.get().is_some()
    }
}

struct Page {
    editor: Entity<NoteEditor>,
    size: gpui::Size<Pixels>,
}

impl Render for Page {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let note = div()
            .w(self.size.width)
            .h(self.size.height)
            .child(NoteEditor::element(&self.editor, cx));
        div().size_full().child(note)
    }
}

fn ids() -> Box<dyn FnMut() -> [u8; 16]> {
    let mut next = 1u128;
    Box::new(move || {
        next += 1;
        next.to_le_bytes()
    })
}

/// Its digest is made of its width.
fn picture(width: u32, height: u32) -> Picture {
    Picture {
        sha256: Digest([width as u8; 32]),
        format: Format::Png,
        width,
        height,
    }
}

/// A note written as its lines: `# `, `- `, `[] ` and `[x] ` are the styles, `!4x3` a picture.
fn note(text: &str) -> Editor {
    let mut new_id = ids();
    let line = |text: &str| {
        let id = LineId(new_id());
        if let Some((width, height)) = text.strip_prefix('!').and_then(|t| t.split_once('x')) {
            let picture = picture(width.parse().unwrap(), height.parse().unwrap());
            return Line {
                id,
                body: Body::Picture(picture),
                rival: None,
            };
        }
        let done = Mark {
            style: Style::Todo,
            done: true,
        };
        let marks = [
            ("# ", Mark::new(Style::Heading)),
            ("- ", Mark::new(Style::Item)),
            ("[] ", Mark::new(Style::Todo)),
            ("[x] ", done),
        ];
        let found = marks
            .iter()
            .find_map(|(sign, mark)| Some((*mark, text.strip_prefix(sign)?)));
        let (mark, words) = found.unwrap_or((Mark::BODY, text));
        Line::new(id, mark, words)
    };
    let lines = text.split('\n').map(line).collect();
    let mut other = ids();
    // Not the numbers the lines have.
    Editor::open(
        lines,
        Box::new(move || {
            let mut id = other();
            id[15] = 1;
            id
        }),
    )
}

/// The other way round.
fn written(lines: &[Line]) -> String {
    let line = |line: &Line| match &line.body {
        Body::Picture(p) => format!("!{}x{}", p.width, p.height),
        Body::Words(w) => {
            let sign = match (w.mark.style, w.mark.done) {
                (Style::Body, _) => "",
                (Style::Heading, _) => "# ",
                (Style::Item, _) => "- ",
                (Style::Todo, false) => "[] ",
                (Style::Todo, true) => "[x] ",
            };
            format!("{sign}{}", w.text)
        }
    };
    lines.iter().map(line).collect::<Vec<_>>().join("\n")
}

/// Every place for the caret.
fn places(note: &Editor) -> Vec<(usize, usize)> {
    let all = note.lines().iter().enumerate();
    all.flat_map(|(line, l)| (0..=l.end()).map(move |at| (line, at)))
        .collect()
}

struct Test {
    host: Rc<Held>,
    editor: Entity<NoteEditor>,
    window: WindowHandle<Page>,
    /// The width of a Latin letter; a Chinese one has two.
    em: f32,
    cx: VisualTestContext,
}

const SIZE: f32 = 10.0;
const ROW: f32 = 17.0;

impl Test {
    /// A window with the keyboard in it, `columns` letters wide and `rows` rows of body text high.
    fn new(cx: &mut TestAppContext, text: &str, columns: usize, rows: f32) -> Test {
        cx.update(crate::theme::install);
        let host = Rc::new(Held {
            editor: RefCell::new(Some(note(text))),
            editable: Cell::new(true),
            missing: Arc::default(),
            reads: Arc::default(),
            asked: RefCell::default(),
            copied: RefCell::default(),
            alone: Cell::default(),
        });
        let mut em = 0.0;
        let texts = NoteTexts {
            placeholder: "写点什么".into(),
            missing: "图片不见了".into(),
        };
        let window = cx.add_window(|window, cx| {
            let run = gpui::TextRun {
                len: 1,
                font: window.text_style().font(),
                color: gpui::black(),
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            em = f32::from(
                window
                    .text_system()
                    .shape_line("m".into(), px(SIZE), &[run], None)
                    .width(),
            );
            let editor = cx.new(|cx| NoteEditor::new(host.clone(), texts.clone(), px(SIZE), cx));
            window.focus(&editor.focus_handle(cx), cx);
            let size = gpui::size(px(em * (columns as f32 + 0.5) + 12.0), px(ROW * rows));
            Page { editor, size }
        });
        cx.run_until_parked();
        let editor = window
            .root(cx)
            .unwrap()
            .read_with(cx, |page, _| page.editor.clone());
        let cx = VisualTestContext::from_window(window.into(), cx);
        Test {
            host,
            editor,
            window,
            em,
            cx,
        }
    }

    fn text(&self) -> String {
        read(&*self.host, |e| written(e.lines())).unwrap()
    }

    fn selection(&self) -> Selection {
        read(&*self.host, Editor::selection).unwrap()
    }

    fn caret(&self) -> (usize, usize) {
        let selection = self.selection();
        assert!(selection.is_empty(), "{selection:?}");
        (selection.caret.line, selection.caret.at)
    }

    /// What is selected, the anchor first.
    fn selected(&self) -> [(usize, usize); 2] {
        let Selection { anchor, caret } = self.selection();
        [(anchor.line, anchor.at), (caret.line, caret.at)]
    }

    fn select(&mut self, anchor: (usize, usize), caret: (usize, usize)) {
        let place = |(line, at)| Pos::new(line, at);
        let selection = Selection::new(place(anchor), place(caret));
        self.cx
            .update(|_, cx| self.editor.update(cx, |e, cx| e.select(selection, cx)));
        self.cx.run_until_parked();
    }

    fn put(&mut self, at: (usize, usize)) {
        self.select(at, at);
    }

    fn keys(&mut self, keys: &str) {
        self.cx.simulate_keystrokes(keys);
    }

    fn typed(&mut self, text: &str) {
        self.cx.simulate_input(text);
    }

    fn input<R>(
        &mut self,
        f: impl FnOnce(&mut NoteEditor, &mut Window, &mut Context<NoteEditor>) -> R,
    ) -> R {
        let editor = self.editor.clone();
        let out = self
            .cx
            .update(|window, cx| editor.update(cx, |e, cx| f(e, window, cx)));
        self.cx.run_until_parked();
        out
    }

    /// An input method composes `text`, as the Windows platform tells it.
    fn compose(&mut self, text: &str) {
        let caret = text.encode_utf16().count();
        self.input(|e, window, cx| {
            e.replace_and_mark_text_in_range(None, text, Some(caret..caret), window, cx);
        });
    }

    fn commit(&mut self, text: &str) {
        self.input(|e, window, cx| e.replace_text_in_range(None, text, window, cx));
    }

    /// What the editor tells from now on.
    fn told(&mut self) -> Rc<RefCell<Vec<NoteEditorEvent>>> {
        let told = Rc::new(RefCell::new(vec![]));
        let (editor, heard) = (self.editor.clone(), told.clone());
        self.cx.update(|_, cx| {
            cx.subscribe(&editor, move |_, event, _| heard.borrow_mut().push(*event))
                .detach()
        });
        told
    }

    /// The answer to what the host was asked for last.
    fn answer(&mut self, pictures: &[Picture]) {
        let (place, _) = self.host.asked.borrow_mut().pop().unwrap();
        let pictures = pictures.to_vec();
        self.input(|e, window, cx| e.insert_pictures(place, pictures, window, cx));
    }

    /// The digests of the pictures that were read since this was asked last.
    fn reads(&self) -> Vec<u8> {
        std::mem::take(&mut self.host.reads.lock().unwrap())
    }

    /// How many pieces and pictures look selected.
    fn quads(&mut self) -> usize {
        self.input(|e, window, cx| {
            let bounds = e.bounds.unwrap();
            e.lay_out(window);
            let spec = e.layout.spec().unwrap().clone();
            let theme = Theme::of(cx);
            let frame = e.paint_list(&spec, bounds, window, &theme);
            let ground = gpui::Background::from(theme.field().selection);
            let picked = |q: &&gpui::PaintQuad| {
                q.background == ground || q.border_color == theme.selected_background.into()
            };
            frame.quads.iter().chain(&frame.over).filter(picked).count()
        })
    }

    /// The text of every row as it is drawn, `|` for a picture.
    fn rows(&mut self) -> Vec<String> {
        self.input(|e, _, _| {
            let mut rows = vec![];
            let mut next = Some(At { line: 0, row: 0 });
            while let Some(at) = next {
                let line = e.layout.line(at.line).unwrap();
                if at.row < line.row_count() {
                    rows.push(match line.what(at.row) {
                        Row::Words { text, .. } => text.to_owned(),
                        Row::Picture(..) => "|".into(),
                    });
                }
                next = e.layout.down(at);
            }
            rows
        })
    }

    fn down(&mut self) -> f64 {
        self.input(|e, _, _| e.down)
    }

    /// Where the input method's window goes: the caret's left, top and height.
    fn caret_place(&mut self) -> (f32, f32, f32) {
        self.input(|e, window, cx| {
            let bounds = e.bounds.unwrap();
            let selected = e.selected_text_range(false, window, cx).unwrap().range;
            let place = e.bounds_for_range(selected, bounds, window, cx).unwrap();
            let at = place.origin - bounds.origin;
            (
                f32::from(at.x),
                f32::from(at.y),
                f32::from(place.size.height),
            )
        })
    }

    /// The middle of row `row` of body text, `column` letters from the left.
    fn point(&self, column: f32, row: f32) -> Point<Pixels> {
        point(px(column * self.em), px((row + 0.5) * ROW))
    }

    fn press(&mut self, at: Point<Pixels>, clicks: usize, modifiers: Modifiers) {
        self.cx.simulate_event(MouseDownEvent {
            position: at,
            modifiers,
            button: MouseButton::Left,
            click_count: clicks,
            first_mouse: false,
        });
    }

    fn release(&mut self, at: Point<Pixels>) {
        self.cx
            .simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    }

    fn click(&mut self, at: Point<Pixels>, clicks: usize) {
        for click in 1..=clicks {
            self.press(at, click, Modifiers::none());
            self.release(at);
        }
    }

    fn drag(&mut self, to: Point<Pixels>) {
        self.cx
            .simulate_mouse_move(to, MouseButton::Left, Modifiers::none());
    }

    fn resize(&mut self, columns: usize, rows: f32) {
        let size = gpui::size(px(self.em * (columns as f32 + 0.5) + 12.0), px(ROW * rows));
        let window = self.window;
        window
            .update(&mut self.cx, |page, _, cx| {
                page.size = size;
                cx.notify();
            })
            .unwrap();
        self.cx.run_until_parked();
    }
}

/// REQ-1109, REQ-1110.
#[gpui::test]
fn typing_makes_lines_and_lists(cx: &mut TestAppContext) {
    let mut t = Test::new(cx, "", 40, 10.0);
    t.typed("# Plan");
    t.keys("enter");
    t.typed("- one");
    t.keys("enter");
    t.typed("two");
    t.keys("enter enter");
    t.typed("[] buy");
    t.keys("enter");
    assert_eq!(t.text(), "# Plan\n- one\n- two\n[] buy\n[] ");
    let mut t = Test::new(cx, "", 40, 10.0);
    t.typed("- ");
    assert_eq!(t.text(), "- ");
    t.keys("ctrl-z");
    assert_eq!((t.text(), t.caret()), ("- ".into(), (0, 2)));
    assert_eq!(
        read(&*t.host, |e| e.lines()[0].words().unwrap().mark),
        Some(Mark::BODY)
    );
    t.keys("ctrl-y ctrl-z ctrl-shift-z");
    assert_eq!(
        read(&*t.host, |e| e.lines()[0].words().unwrap().mark.style),
        Some(Style::Item)
    );
}

/// REQ-1109, REQ-1111, REQ-1112.
#[gpui::test]
fn the_keys_for_styles_ticks_and_moving_lines(cx: &mut TestAppContext) {
    let mut t = Test::new(cx, "a\nb\nc", 40, 10.0);
    t.keys("ctrl-1");
    assert_eq!(t.text(), "# a\nb\nc");
    t.select((0, 0), (1, 1));
    t.keys("ctrl-3");
    assert_eq!(t.text(), "[] a\n[] b\nc");
    t.keys("ctrl-enter");
    assert_eq!(t.text(), "[x] a\n[x] b\nc");
    t.keys("alt-down");
    assert_eq!(
        (t.text(), t.selected()),
        ("c\n[x] a\n[x] b".into(), [(1, 0), (2, 1)])
    );
    t.keys("alt-up ctrl-2");
    assert_eq!(t.text(), "- a\n- b\nc");
    t.keys("ctrl-0");
    assert_eq!(t.text(), "a\nb\nc");
}

/// REQ-1114: what is composed is drawn and is not in the note, makes nothing a list, and Enter and the arrow keys are the
/// input method's.
#[gpui::test]
fn a_composition_is_not_in_the_note(cx: &mut TestAppContext) {
    let mut t = Test::new(cx, "ab", 40, 10.0);
    t.put((0, 1));
    t.compose("ni'h");
    assert_eq!((t.text(), t.rows()), ("ab".into(), vec!["ani'hb".into()]));
    let before = t.caret_place();
    assert_eq!(before.0, t.em * 5.0, "after what is composed");
    // Not `keys`: it types what a key was not used for, and Windows sends nothing of what the input method takes.
    for key in [
        "enter",
        "left",
        "up",
        "backspace",
        "delete",
        "ctrl-z",
        "ctrl-3",
        "alt-down",
    ] {
        let event = KeyDownEvent {
            keystroke: gpui::Keystroke::parse(key).unwrap(),
            is_held: false,
            prefer_character_input: false,
        };
        t.input(|e, window, cx| e.on_key_down(&event, window, cx));
    }
    assert_eq!((t.text(), t.caret_place()), ("ab".into(), before));
    t.commit("你好");
    assert_eq!(
        (t.text(), t.rows(), t.caret()),
        ("a你好b".into(), vec!["a你好b".into()], (0, 7))
    );
    // Two compositions and the letters after them are three steps.
    t.compose("shi");
    t.commit("世");
    t.typed("xy");
    for text in ["a你好世b", "a你好b", "ab"] {
        t.keys("ctrl-z");
        assert_eq!(t.text(), text);
    }

    let mut t = Test::new(cx, "", 40, 10.0);
    t.host.editor.replace(Some(Editor::blank(ids())));
    t.compose("- ");
    t.compose("- [] ");
    assert_eq!((t.text(), t.rows()), (String::new(), vec!["- [] ".into()]));
    t.compose("");
    assert_eq!((t.text(), t.rows()), (String::new(), vec![String::new()]));
    assert!(
        !read(&*t.host, Editor::written).unwrap(),
        "nothing was ever in it"
    );
}

/// The selection goes when the text is committed, and stays when the input method gives up.
#[gpui::test]
fn a_composition_is_drawn_in_the_place_of_the_selection(cx: &mut TestAppContext) {
    let text = "# head\n[x] middle\n- tail\nend";
    let mut t = Test::new(cx, text, 40, 10.0);
    t.select((0, 2), (2, 1));
    t.compose("ni");
    assert_eq!(
        (t.text(), t.rows()),
        (text.into(), vec!["heniail".into(), "end".into()])
    );
    t.commit("");
    assert_eq!((t.selected(), t.rows().len()), ([(0, 2), (2, 1)], 4));
    t.compose("ni");
    t.commit("你");
    assert_eq!(
        (t.text(), t.rows()),
        (
            "# he你ail\nend".into(),
            vec!["he你ail".into(), "end".into()]
        )
    );
    t.keys("ctrl-z");
    assert_eq!(
        (t.text(), t.selected()),
        (text.into(), [(0, 2), (2, 1)]),
        "one step"
    );

    // Whatever is selected, the row it is drawn on is the one it will be on.
    let mut t = Test::new(cx, "", 40, 20.0);
    for text in ["# ab\n!40x20\n- cd\n[] \n!30x20\ne", "!40x20\n# cd\n# ef"] {
        let places = places(&note(text));
        for (i, &from) in places.iter().enumerate() {
            for &to in &places[i..] {
                t.host.editor.replace(Some(note(text)));
                // Backwards for some of them, which must not matter.
                if to.1 == 1 {
                    t.select(to, from)
                } else {
                    t.select(from, to)
                }
                t.compose("x");
                let (rows, place) = (t.rows(), t.caret_place());
                t.commit("x");
                assert_eq!(
                    (t.rows(), t.caret_place()),
                    (rows, place),
                    "{from:?} to {to:?}"
                );
            }
        }
    }
}

/// What an input method or another service asks is about the text as it is drawn.
#[gpui::test]
fn an_input_method_is_told_of_its_own_text(cx: &mut TestAppContext) {
    let mut t = Test::new(cx, "ab", 40, 10.0);
    t.keys("ctrl-a");
    t.compose("你");
    let index =
        |t: &mut Test, at| t.input(|e, window, cx| e.character_index_for_point(at, window, cx));
    let (below, first) = (t.point(0.0, 5.0), t.point(0.1, 0.0));
    assert_eq!(
        (index(&mut t, below), index(&mut t, first)),
        (Some(1), Some(0))
    );
    t.commit("");
    // Drawn, it is shorter than the note, or longer, or not in the line that is asked about.
    for (text, composed, end) in [
        ("abcd", "你", 1),
        ("a", "你好abc", 5),
        ("one\ntwo", "好", 1),
        ("one\n!40x20", "好", 1),
    ] {
        t.host.editor.replace(Some(note(text)));
        t.keys("ctrl-a");
        t.compose(composed);
        assert_eq!(index(&mut t, below), Some(end), "{text}");
        t.commit("");
    }
    t.host.editor.replace(Some(note("ab")));
    t.keys("ctrl-a");
    t.input(|e, window, cx| {
        e.replace_and_mark_text_in_range(None, "好abc", Some(1..3), window, cx);
        let selected = e.selected_text_range(false, window, cx).unwrap();
        assert_eq!(
            (selected.range, e.marked_text_range(window, cx)),
            (1..3, Some(0..4))
        );
    });
    t.commit("");
    // A part of the line that is named is replaced, or deleted by an empty text.
    let mut t = Test::new(cx, "a好bc", 40, 10.0);
    t.input(|e, window, cx| e.replace_text_in_range(Some(1..2), "", window, cx));
    assert_eq!(t.text(), "abc");
    t.input(|e, window, cx| e.replace_text_in_range(Some(1..3), "x", window, cx));
    assert_eq!(t.text(), "ax");
    t.keys("ctrl-z ctrl-z");
    assert_eq!(t.text(), "a好bc");
}

/// A part that is named while something is composed is one of the line as it is drawn. The rest of it stays.
#[gpui::test]
fn a_part_named_while_composing(cx: &mut TestAppContext) {
    // Drawn as "axybc", also over a selection in two lines. What is still composed after a part got a composition is last.
    for (text, from, to) in [("abc", (0, 1), (0, 1)), ("a12\n34bc", (0, 1), (1, 2))] {
        for (range, new, after, composed) in [
            (2..3, "z", "axzbc", "z"),
            (1..3, "z", "azbc", "z"),
            (1..1, "z", "azxybc", "z"),
            (3..3, "z", "axyzbc", "z"),
            (2..3, "", "axbc", "x"),
            (0..2, "z", "zybc", "z"),
            (4..5, "z", "axybz", "z"),
            (0..5, "好", "好", "好"),
        ] {
            let mut t = Test::new(cx, text, 40, 10.0);
            let name = format!("{range:?} of {text} to {new}");
            t.select(from, to);
            t.compose("xy");
            t.input(|e, window, cx| e.replace_text_in_range(Some(range.clone()), new, window, cx));
            assert_eq!(
                (t.text(), t.input(|e, _, _| e.composing())),
                (after.into(), false),
                "{name}"
            );
            t.keys("ctrl-z ctrl-z");
            assert_eq!(t.text(), text, "{name}: at most two steps");

            t.select(from, to);
            t.compose("xy");
            t.input(|e, window, cx| {
                e.replace_and_mark_text_in_range(Some(range), new, None, window, cx);
            });
            assert_eq!(t.rows(), [after], "{name}");
            t.commit(&composed.to_uppercase());
            assert_eq!(
                t.text(),
                after.replace(composed, &composed.to_uppercase()),
                "{name}"
            );
        }
    }
    // All that is composed becomes nothing: it was given up, and what is selected stays.
    let mut t = Test::new(cx, "abc", 40, 10.0);
    t.select((0, 1), (0, 2));
    t.compose("xy");
    t.input(|e, window, cx| e.replace_text_in_range(Some(1..3), "", window, cx));
    assert_eq!((t.text(), t.selected()), ("abc".into(), [(0, 1), (0, 2)]));
    // A part of the note that was named is not selected any more when no text comes.
    t.put((0, 3));
    t.input(|e, window, cx| e.replace_and_mark_text_in_range(Some(0..1), "x", None, window, cx));
    t.compose("xy");
    assert_eq!(t.rows(), ["xybc"]);
    t.compose("");
    assert_eq!((t.text(), t.caret()), ("abc".into(), (0, 3)));
    t.input(|e, window, cx| e.replace_and_mark_text_in_range(Some(0..1), "", None, window, cx));
    assert_eq!((t.text(), t.caret()), ("abc".into(), (0, 3)));
    // The input method gives up what it had for nothing elsewhere: none of it is left.
    let mut t = Test::new(cx, "AB", 40, 10.0);
    t.put((0, 1));
    t.compose("xy");
    t.input(|e, window, cx| e.replace_and_mark_text_in_range(Some(0..3), "", None, window, cx));
    assert_eq!(
        (t.text(), t.caret(), t.rows()),
        ("AB".into(), (0, 1), vec!["AB".into()])
    );
    // The line is another one once what was selected with it is gone.
    let mut t = Test::new(cx, "!40x20\nabc\ndef", 40, 10.0);
    t.select((0, 0), (1, 1));
    t.compose("X");
    t.input(|e, window, cx| e.replace_and_mark_text_in_range(Some(1..2), "z", None, window, cx));
    assert_eq!(t.rows(), ["Xzc", "def"]);
    t.commit("Z");
    assert_eq!(t.text(), "XZc\ndef");
    // All of it is composed again with what is beside it: the note has none of it until it is committed.
    for (text, from, to) in [("abc", (0, 1), (0, 1)), ("a12\n34bc", (0, 1), (1, 2))] {
        for (range, commits) in [(0..3, "Zbc"), (1..4, "aZc"), (0..5, "Z")] {
            let mut t = Test::new(cx, text, 40, 10.0);
            t.select(from, to);
            for commit in [false, true] {
                t.compose("xy");
                t.input(|e, window, cx| {
                    let range = Some(range.clone());
                    e.replace_and_mark_text_in_range(range, "z", None, window, cx);
                });
                assert_eq!(t.text(), text, "{range:?}");
                assert_eq!(t.rows(), [commits.to_lowercase()], "{range:?}");
                t.commit(if commit { "Z" } else { "" });
                if !commit {
                    assert_eq!((t.text(), t.selected()), (text.into(), [from, to]));
                }
            }
            assert_eq!(t.text(), commits);
            t.keys("ctrl-z");
            assert_eq!(t.text(), text, "one step");
        }
    }
    // So it is when a part of it is composed again, or only what is beside it, once and then again.
    for (first, second, rows, after) in [
        (0..2, 0..1, "zybc", "Zybc"),
        (2..4, 2..3, "axzc", "axZc"),
        (4..5, 0..1, "zxyb1", "Zxyb1"),
        (0..1, 2..4, "1xzc", "1xZc"),
    ] {
        let mut t = Test::new(cx, "abc", 40, 10.0);
        t.put((0, 1));
        for commit in [false, true] {
            t.compose("xy");
            for (range, new) in [(first.clone(), "1"), (second.clone(), "z")] {
                t.input(|e, window, cx| {
                    e.replace_and_mark_text_in_range(Some(range), new, None, window, cx);
                });
                assert_eq!(t.text(), "abc");
            }
            assert_eq!(t.rows(), [rows]);
            t.commit(if commit { "Z" } else { "" });
            if !commit {
                assert_eq!((t.text(), t.caret()), ("abc".into(), (0, 1)));
            }
        }
        assert_eq!(t.text(), after);
        t.keys("ctrl-z");
        assert_eq!(t.text(), "abc", "one step");
    }
    // Line ends of an input method are blanks until it commits them, and the part beside them is found.
    for (part, text) in [
        (4..5, "Ax\nyZ"),
        (0..1, "Zx\nyB"),
        (0..3, "ZyB"),
        (0..2, "Z\nyB"),
        (2..5, "AxZ"),
    ] {
        let mut t = Test::new(cx, "AB", 40, 10.0);
        t.put((0, 1));
        t.input(|e, window, cx| {
            e.replace_and_mark_text_in_range(None, "x\r\ny", Some(4..4), window, cx);
            assert_eq!(
                e.selected_text_range(false, window, cx).unwrap().range,
                4..4
            );
        });
        assert_eq!((t.text(), t.rows()), ("AB".into(), vec!["Ax yB".into()]));
        t.input(|e, window, cx| {
            e.replace_and_mark_text_in_range(Some(part.clone()), "Z", None, window, cx);
        });
        assert_eq!(t.text(), "AB", "{part:?}");
        t.input(|e, window, cx| e.unmark_text(window, cx));
        assert_eq!(t.text(), text, "{part:?}");
        // The same when it is put in at once.
        let mut t = Test::new(cx, "AB", 40, 10.0);
        t.put((0, 1));
        t.compose("x\r\ny");
        t.input(|e, window, cx| e.replace_text_in_range(Some(part.clone()), "Z", window, cx));
        assert_eq!(t.text(), text, "{part:?}");
    }
    // The caret is after what came last, also when some of the text is after that.
    for (part, caret) in [
        (0..1, (0, 1)),
        (4..5, (1, 2)),
        (0..2, (0, 1)),
        (2..5, (0, 3)),
    ] {
        for composes in [false, true] {
            let mut t = Test::new(cx, "AB", 40, 10.0);
            t.put((0, 1));
            t.compose("x\r\ny");
            t.input(|e, window, cx| {
                let part = Some(part.clone());
                if composes {
                    e.replace_and_mark_text_in_range(part, "Z", None, window, cx);
                    e.replace_text_in_range(None, "Z", window, cx);
                } else {
                    e.replace_text_in_range(part, "Z", window, cx);
                }
            });
            assert_eq!(t.caret(), caret, "{part:?}, composes: {composes}");
        }
    }
    // So it is within the text, what of it was not named stays.
    for composes in [false, true] {
        let mut t = Test::new(cx, "", 40, 10.0);
        t.compose("abc");
        t.input(|e, window, cx| {
            if composes {
                e.replace_and_mark_text_in_range(Some(1..2), "好x", Some(0..1), window, cx);
                assert_eq!(e.marked_text_range(window, cx), Some(1..3));
                assert_eq!(
                    e.selected_text_range(false, window, cx).unwrap().range,
                    1..2
                );
                e.replace_and_mark_text_in_range(None, "yy", None, window, cx);
                assert_eq!(e.marked_text_range(window, cx), Some(1..3));
                e.replace_text_in_range(None, "X", window, cx);
            } else {
                e.replace_text_in_range(Some(1..2), "X", window, cx);
            }
        });
        t.typed("Y");
        assert_eq!(t.text(), "aXYc", "composes: {composes}");
    }
    // It ends the same way whoever commits it.
    let mut t = Test::new(cx, "", 40, 10.0);
    t.compose("x\r\ny");
    t.input(|e, window, cx| e.unmark_text(window, cx));
    assert_eq!(t.text(), "x\ny");
    // What is not named is kept as it is, also what could not be typed.
    let mut t = Test::new(cx, "a\u{1}bc", 40, 10.0);
    t.put((0, 3));
    t.compose("xy");
    t.input(|e, window, cx| e.replace_text_in_range(Some(0..1), "z", window, cx));
    assert_eq!(t.text(), "z\u{1}bxyc");
}

/// Only the input method can end what it composes. Put in for it, it would come a second time.
#[gpui::test]
fn nothing_else_changes_the_note_while_composing(cx: &mut TestAppContext) {
    let mut t = Test::new(cx, "abc", 40, 10.0);
    t.select((0, 1), (0, 2));
    t.input(|e, window, cx| {
        e.replace_and_mark_text_in_range(None, "ni", Some(0..1), window, cx);
        EntityInputHandler::paste(e, ClipboardItem::new_string("乙".into()), window, cx);
        let heading = |editor: &mut Editor| {
            editor.switch_style(Style::Heading);
            Ok(())
        };
        e.change(heading, cx);
        e.cut(cx);
        assert!(e.composing());
    });
    assert!(t.cx.read_from_clipboard().is_none());
    assert_eq!((t.text(), t.rows()), ("abc".into(), vec!["anic".into()]));
    t.commit("你");
    assert_eq!(t.text(), "a你c");
}

/// That there is no composition is all the Windows platform says with an empty text and no part, also when there was none.
#[gpui::test]
fn no_text_and_no_part_deletes_nothing(cx: &mut TestAppContext) {
    let mut t = Test::new(cx, "abc", 40, 10.0);
    t.select((0, 0), (0, 2));
    t.commit("");
    assert_eq!((t.text(), t.selected()), ("abc".into(), [(0, 0), (0, 2)]));
    // Nothing else changes either: where the caret is seen, and what is in sight.
    let mut wrapped = Test::new(cx, "aaaa bbbb cccc", 5, 2.0);
    wrapped.put((0, 0));
    wrapped.keys("end");
    let place = wrapped.caret_place();
    wrapped.commit("");
    assert_eq!(wrapped.caret_place(), place);
    wrapped.input(|e, _, _| (e.down, e.follow) = (f64::from(ROW), false));
    wrapped.commit("");
    assert_eq!(wrapped.down(), f64::from(ROW));
    // So it is when a composition is given up, wherever it was.
    wrapped.input(|e, _, _| e.follow = true);
    for part in [None, Some(1..2)] {
        for again in [None, Some(0..3)] {
            for (part, text) in [(part.clone(), "xy"), (again, "z"), (None, "")] {
                wrapped.input(|e, window, cx| {
                    e.replace_and_mark_text_in_range(part, text, None, window, cx);
                });
            }
            assert_eq!(wrapped.caret_place(), place);
        }
    }
    wrapped.keys("shift-home");
    assert_eq!(wrapped.selected(), [(0, 5), (0, 0)]);
    // An input method that gives up says it twice: its text is empty, and there is none.
    t.compose("xy");
    t.compose("");
    t.commit("");
    assert_eq!((t.text(), t.selected()), ("abc".into(), [(0, 0), (0, 2)]));
    // What is named is deleted.
    t.input(|e, window, cx| e.replace_text_in_range(Some(0..2), "", window, cx));
    assert_eq!(t.text(), "c");
}

/// What is selected in what is composed looks so, and is what is copied. What it stands in the place of is neither.
#[gpui::test]
fn what_is_selected_in_the_composition(cx: &mut TestAppContext) {
    for (text, from, to) in [("abc", 1, 2), ("!40x20", 0, 0), ("!40x20", 0, 1)] {
        let mut t = Test::new(cx, text, 40, 10.0);
        t.cx.write_to_clipboard(ClipboardItem::new_string("before".into()));
        t.select((0, from), (0, to));
        for (selected, quads, copied) in [(2..2, 0, "before"), (0..1, 1, "甲")] {
            t.input(|e, window, cx| {
                e.replace_and_mark_text_in_range(None, "甲乙", Some(selected), window, cx);
                e.copy(cx);
            });
            assert_eq!(t.quads(), quads, "{text}");
            let clipboard = t.cx.read_from_clipboard().unwrap().text();
            assert_eq!(clipboard.as_deref(), Some(copied), "{text}");
        }
    }
}

/// The two sides of a picture have the same place in the text an input method is told of, which is empty.
#[gpui::test]
fn a_part_named_beside_a_picture(cx: &mut TestAppContext) {
    for (side, after) in [(0, "字\n!40x20"), (1, "!40x20\n字")] {
        for named in [None, Some(0..0)] {
            for composes in [false, true] {
                let mut t = Test::new(cx, "!40x20", 40, 10.0);
                t.put((0, side));
                t.input(|e, window, cx| {
                    if composes {
                        e.replace_and_mark_text_in_range(named.clone(), "zi", None, window, cx);
                        e.replace_text_in_range(None, "字", window, cx);
                    } else {
                        e.replace_text_in_range(named.clone(), "字", window, cx);
                    }
                });
                assert_eq!(t.text(), after, "{named:?}, composes: {composes}");
            }
        }
    }
}

/// Only the words are the text an input method asks about, not the picture they are composed beside.
#[gpui::test]
fn a_point_on_a_picture_is_none_in_the_text(cx: &mut TestAppContext) {
    for side in [0, 1] {
        let mut t = Test::new(cx, "!40x20", 40, 10.0);
        t.put((0, side));
        t.compose("abc");
        let high = t.input(|_, window, _| 20.0 / window.scale_factor());
        // The words are above the picture, or below it.
        let (words, picture) = match side {
            0 => (ROW * 0.5, ROW + high * 0.5),
            _ => (high + ROW * 0.5, high * 0.5),
        };
        let index = |t: &mut Test, x: f32, y: f32| {
            t.input(|e, window, cx| e.character_index_for_point(point(px(x), px(y)), window, cx))
        };
        assert_eq!(index(&mut t, 0.0, words), Some(0));
        assert_eq!(index(&mut t, 200.0, words), Some(3));
        for x in [0.0, 200.0] {
            assert_eq!(index(&mut t, x, picture), None);
        }
        assert_eq!(
            index(&mut t, 0.0, ROW * 9.0),
            (side == 1).then_some(3),
            "below the note"
        );
    }
}

/// REQ-1115: what is refused leaves the selection as it was too.
#[gpui::test]
fn a_refused_part_is_not_left_selected(cx: &mut TestAppContext) {
    let mut t = Test::new(cx, &"a".repeat(TEXT_LIMIT), 4000, 10.0);
    t.keys("ctrl-end");
    let end = (0, TEXT_LIMIT);
    t.input(|e, window, cx| e.replace_text_in_range(Some(0..1), "bb", window, cx));
    assert_eq!(t.caret(), end);
    t.input(|e, window, cx| e.replace_and_mark_text_in_range(Some(0..1), "bb", None, window, cx));
    t.commit("bb");
    assert_eq!(t.caret(), end);
    t.input(|e, window, cx| e.replace_text_in_range(Some(0..1), "b", window, cx));
    assert_eq!((t.caret(), t.text().starts_with("ba")), ((0, 1), true));
}

/// REQ-1115: only what the note would be in the end counts, and nothing in between is left in it.
#[gpui::test]
fn a_part_beside_the_composition_is_replaced_in_one_edit(cx: &mut TestAppContext) {
    for (length, new, fits) in [(TEXT_LIMIT, "Z", true), (TEXT_LIMIT - 2, "ZZZZZ", false)] {
        let text = "a".repeat(length);
        let mut t = Test::new(cx, &text, 4000, 10.0);
        t.put((0, 1));
        t.compose("xy");
        // Drawn as "axyaaa…": the first letter and the composition.
        t.input(|e, window, cx| e.replace_text_in_range(Some(0..3), new, window, cx));
        if fits {
            assert_eq!((t.text().len(), &t.text()[..2]), (length, "Za"));
            t.keys("ctrl-z");
            assert_eq!(t.selected(), [(0, 0), (0, 1)], "what was replaced");
        } else {
            assert_eq!(t.caret(), (0, 1));
        }
        assert!(t.text() == text);
    }
}

/// The same while it is composed: nothing in between counts.
#[gpui::test]
fn a_part_composed_again_in_a_full_note(cx: &mut TestAppContext) {
    let mut t = Test::new(cx, &"a".repeat(TEXT_LIMIT), 4000, 10.0);
    t.keys("ctrl-end");
    t.compose("bc");
    t.input(|e, window, cx| {
        let range = TEXT_LIMIT - 2..TEXT_LIMIT + 1;
        e.replace_and_mark_text_in_range(Some(range), "x", None, window, cx);
        e.unmark_text(window, cx);
    });
    assert_eq!(t.text().len(), TEXT_LIMIT);
    assert!(t.text().ends_with("aaxc"));
}

/// Neither the caret at the end of a wrapped row nor what is in sight moves for it, nor for what has nothing to do.
#[gpui::test]
fn what_is_refused_moves_nothing(cx: &mut TestAppContext) {
    let mut t = Test::new(cx, "aaaa bbbb cccc", 5, 2.0);
    t.put((0, 0));
    t.keys("end");
    let place = t.caret_place();
    let long = ClipboardItem::new_string("a".repeat(TEXT_LIMIT));
    t.input(|e, window, cx| EntityInputHandler::paste(e, long.clone(), window, cx));
    assert_eq!(
        (t.text(), t.caret_place()),
        ("aaaa bbbb cccc".into(), place)
    );
    t.keys("ctrl-x ctrl-z ctrl-y");
    assert_eq!(t.caret_place(), place);
    t.input(|e, window, cx| {
        (e.down, e.follow) = (f64::from(ROW), false);
        EntityInputHandler::paste(e, long, window, cx);
    });
    assert_eq!(t.down(), f64::from(ROW));
}

/// It is where it was before the input method named another part.
#[gpui::test]
fn a_refused_composition_leaves_the_caret_at_the_end_of_its_row(cx: &mut TestAppContext) {
    for (part, within) in [(None, None), (Some(1..2), None), (Some(1..2), Some(0..3))] {
        let mut t = Test::new(cx, "aaaa bbbb cccc", 5, 10.0);
        t.put((0, 0));
        t.keys("end");
        let place = t.caret_place();
        let long = "y".repeat(TEXT_LIMIT);
        t.input(|e, window, cx| {
            e.replace_and_mark_text_in_range(part, "xy", None, window, cx);
            e.replace_text_in_range(within, &long, window, cx);
        });
        assert_eq!(
            (t.text(), t.caret_place()),
            ("aaaa bbbb cccc".into(), place)
        );
    }
}

/// What was composed was in sight, below the caret. When it is refused, the caret is.
#[gpui::test]
fn a_refused_composition_scrolls_back(cx: &mut TestAppContext) {
    let text = format!("a\n{}", "b\n".repeat(TEXT_LIMIT / 2 - 1));
    for part in [None, Some(0..61)] {
        let mut t = Test::new(cx, &text, 10, 3.0);
        t.put((0, 1));
        t.compose(&"x".repeat(60));
        assert!(t.down() > 0.0);
        let long = "y".repeat(TEXT_LIMIT);
        t.input(|e, window, cx| e.replace_text_in_range(part, &long, window, cx));
        assert_eq!((t.text() == text, t.caret(), t.down()), (true, (0, 1), 0.0));
    }
}

/// Both questions about places are of the note as it is about to be scrolled.
#[gpui::test]
fn a_place_before_the_frame_that_follows_the_caret(cx: &mut TestAppContext) {
    let mut t = Test::new(cx, "one\ntwo", 40, 1.0);
    t.input(|e, window, cx| {
        let event = KeyDownEvent {
            keystroke: gpui::Keystroke::parse("ctrl-end").unwrap(),
            is_held: false,
            prefer_character_input: false,
        };
        e.on_key_down(&event, window, cx);
        let bounds = e.bounds.unwrap();
        let caret = e.bounds_for_range(3..3, bounds, window, cx).unwrap();
        assert_eq!(
            e.character_index_for_point(caret.center(), window, cx),
            Some(3)
        );
    });
}

/// Composing over most of a long note makes it short at once, before the next frame scrolls back.
#[gpui::test]
fn a_window_that_changes_while_the_note_is_short(cx: &mut TestAppContext) {
    let text = (0..60)
        .map(|i| i.to_string())
        .collect::<Vec<_>>()
        .join("\n");
    let mut t = Test::new(cx, &text, 20, 5.0);
    t.keys("ctrl-end shift-ctrl-home ctrl-end ctrl-a");
    assert!(t.down() > 0.0);
    let (editor, size) = (t.editor.clone(), gpui::size(px(150.0), px(ROW * 5.0)));
    t.window
        .update(&mut t.cx, |page, window, cx| {
            editor.update(cx, |e, cx| {
                e.replace_and_mark_text_in_range(None, "ni", None, window, cx);
                let bounds = e.bounds.unwrap();
                assert!(e.bounds_for_range(2..2, bounds, window, cx).is_some());
            });
            page.size = size;
            cx.notify();
        })
        .unwrap();
    t.cx.run_until_parked();
    assert_eq!((t.rows(), t.down()), (vec!["ni".into()], 0.0));
}

/// A selected line break shows, also beside a picture.
#[gpui::test]
fn what_is_selected_is_seen(cx: &mut TestAppContext) {
    let mut t = Test::new(cx, "one\n!40x20\n\ntwo", 40, 20.0);
    for (from, to, quads) in [
        ((0, 0), (0, 0), 0),
        ((0, 0), (0, 2), 1),
        ((0, 3), (1, 0), 1),
        ((1, 1), (2, 0), 1),
        ((2, 0), (3, 0), 1),
        ((1, 1), (3, 1), 3),
    ] {
        t.select(from, to);
        assert_eq!(t.quads(), quads, "{from:?} to {to:?}");
    }
}

/// The note that takes its place in the window may be one in 最近删除, or none.
#[gpui::test]
fn a_composition_ends_where_nothing_can_be_typed(cx: &mut TestAppContext) {
    let mut t = Test::new(cx, "ab", 40, 10.0);
    t.compose("ni");
    t.host.editor.replace(Some(note("other")));
    t.input(|e, _, cx| e.show_another(cx));
    assert_eq!(
        t.rows(),
        ["niother"],
        "it goes on in a note that can be edited"
    );
    // Nor has the part that was named become what is selected in the note it is taken from.
    let mut t = Test::new(cx, "abc", 40, 10.0);
    t.put((0, 3));
    t.input(|e, window, cx| e.replace_and_mark_text_in_range(Some(0..2), "ni", None, window, cx));
    assert_eq!(t.rows(), ["nic"]);
    let first = t.host.editor.replace(Some(note("other")));
    assert_eq!(first.unwrap().selection(), Selection::at(Pos::new(0, 3)));
    t.input(|e, _, cx| e.show_another(cx));
    assert_eq!(t.rows(), ["niother"]);
    // What is selected there is not what it was to replace.
    let mut selected = note("one two");
    selected.select(Selection::new(Pos::new(0, 0), Pos::new(0, 3)));
    t.host.editor.replace(Some(selected));
    t.input(|e, _, cx| e.show_another(cx));
    assert_eq!(t.rows(), ["oneni two"]);
    t.compose("");
    assert_eq!(t.selected(), [(0, 0), (0, 3)], "given up, it still is");
    t.host.editor.replace(Some(note("one two")));
    t.compose("ni");
    let mut selected = note("one two");
    selected.select(Selection::new(Pos::new(0, 0), Pos::new(0, 3)));
    t.host.editor.replace(Some(selected));
    t.input(|e, _, cx| e.show_another(cx));
    t.compose("nih");
    t.input(|e, window, cx| e.unmark_text(window, cx));
    assert_eq!(t.text(), "onenih two");
    t.host.editor.replace(Some(note("other")));
    t.compose("ni");
    t.host.editable.set(false);
    t.input(|e, _, cx| e.show_another(cx));
    assert!(!t.input(|e, _, _| e.composing()));
    t.keys("ctrl-a ctrl-c");
    assert_eq!(
        (t.rows(), t.selected()),
        (vec!["other".into()], [(0, 0), (0, 5)])
    );
    assert_eq!(
        t.cx.read_from_clipboard().unwrap().text().as_deref(),
        Some("other")
    );
}

/// The box that is drawn is the one that is ticked, also where a composition is drawn over several lines.
#[gpui::test]
fn a_press_on_a_box_while_composing(cx: &mut TestAppContext) {
    let text = "[] one\n[] two\n[] three";
    let press = point(px(5.0), px(5.0));
    for (to, after) in [
        ((1, 0), "[] one\n[x] two\n[] three"),
        ((1, 3), "[x] one\n[] two\n[] three"),
    ] {
        let mut t = Test::new(cx, text, 40, 10.0);
        t.select((0, 0), to);
        t.compose("ni");
        t.click(press, 1);
        assert_eq!(t.text(), after);
        t.commit("你");
        assert!(t.text().starts_with("[x] 你"), "{}", t.text());
    }
}

/// K-1112: where the input method opens its window, also before the frame that shows the caret there.
#[gpui::test]
fn an_input_method_hears_where_the_caret_will_be(cx: &mut TestAppContext) {
    let mut t = Test::new(cx, "one\n- two\nthree four five six", 12, 3.0);
    let em = t.em;
    t.put((1, 3));
    assert_eq!(t.caret_place(), (18.0 + em * 3.0, ROW, ROW));
    // "three four " and "five six": the fourth row, in a window of three.
    t.put((2, 16));
    assert_eq!(t.caret_place(), (em * 5.0, ROW * 2.0, ROW));
    t.put((0, 0));
    let bounds = t.input(|e, _, _| e.bounds.unwrap());
    let place = t.cx.update(|window, cx| {
        t.editor.update(cx, |e, cx| {
            e.select(Selection::at(Pos::new(2, 19)), cx);
            e.replace_and_mark_text_in_range(None, "ni", Some(2..2), window, cx);
            let range = e.selected_text_range(false, window, cx).unwrap().range;
            assert_eq!(
                (range.clone(), e.marked_text_range(window, cx)),
                (21..21, Some(19..21))
            );
            e.bounds_for_range(range, bounds, window, cx).unwrap()
        })
    });
    assert_eq!(
        (place.origin.x, place.origin.y),
        (px(em * 10.0), px(ROW * 2.0))
    );
    // The screen may have another scale: the place is told in the same units.
    let before = t.caret_place();
    t.cx.simulate_scale_factor_change(1.5);
    t.cx.run_until_parked();
    let after = t.caret_place();
    // The window's height is rounded to its pixels.
    assert!(
        after.0 == before.0 && (after.1 - before.1).abs() < 1.0,
        "{after:?} {before:?}"
    );
}

#[gpui::test]
fn the_caret_goes_by_characters_words_and_lines(cx: &mut TestAppContext) {
    let mut t = Test::new(cx, "a👨‍👩‍👧 bc\n!40x20\n明天 go", 40, 20.0);
    let family = 1 + "👨‍👩‍👧".len();
    let mut seen = vec![];
    for _ in 0..9 {
        t.keys("right");
        seen.push(t.caret());
    }
    let one = [1, family, family + 1, family + 2, family + 3].map(|at| (0, at));
    assert_eq!(seen, [&one[..], &[(1, 0), (1, 1), (2, 0), (2, 3)]].concat());
    t.keys("ctrl-left");
    assert_eq!(t.caret(), (2, 0));
    t.keys("left left left");
    assert_eq!(t.caret(), (0, family + 3));
    t.keys("ctrl-end");
    assert_eq!(t.caret(), (2, 9));
    t.keys("right ctrl-left shift-ctrl-left");
    assert_eq!(t.selected(), [(2, 7), (2, 0)]);
    t.keys("right");
    assert_eq!(t.caret(), (2, 7));
    t.keys("ctrl-shift-home left");
    assert_eq!(t.caret(), (0, 0));
    t.keys("left up");
    assert_eq!(t.caret(), (0, 0));
}

#[gpui::test]
fn backspace_and_delete_take_what_is_seen_as_one(cx: &mut TestAppContext) {
    let mut t = Test::new(cx, "a👨‍👩‍👧b two words\n- c\n!40x20", 60, 20.0);
    t.put((0, 1 + "👨‍👩‍👧".len()));
    t.keys("backspace");
    assert_eq!(t.text(), "ab two words\n- c\n!40x20");
    t.keys("delete ctrl-delete ctrl-delete");
    assert_eq!(t.text(), "awords\n- c\n!40x20");
    t.keys("end ctrl-backspace");
    assert_eq!(t.text(), "\n- c\n!40x20");
    t.put((1, 0));
    t.keys("backspace");
    assert_eq!(t.text(), "\nc\n!40x20");
    t.keys("backspace");
    assert_eq!(t.text(), "c\n!40x20");
    t.keys("end delete");
    assert_eq!(
        (t.text(), t.selected()),
        ("c\n!40x20".into(), [(1, 0), (1, 1)]),
        "first it is selected"
    );
    t.keys("delete");
    assert_eq!(t.text(), "c");
}

#[gpui::test]
fn the_keys_go_by_rows(cx: &mut TestAppContext) {
    // Rows: "one two ", "three", "", "- item", a picture, "last".
    let mut t = Test::new(cx, "one two three\n\n- item\n!20x40\nlast", 9, 5.0);
    assert_eq!(t.rows(), ["one two ", "three", "", "item", "|", "last"]);
    t.keys("end");
    assert_eq!(t.caret(), (0, 8));
    assert_eq!(
        t.caret_place().1,
        0.0,
        "the end of the row, not the beginning of the next"
    );
    t.keys("home end left end shift-home");
    assert_eq!(t.selected(), [(0, 8), (0, 0)]);
    t.keys("home right right right right down");
    assert_eq!(t.caret(), (0, 12));
    t.keys("down");
    assert_eq!(t.caret(), (1, 0));
    t.keys("down");
    let (line, at) = t.caret();
    assert!(
        line == 2 && (1..4).contains(&at),
        "about where it was across, but the words are further in: {at}"
    );
    t.keys("down down");
    assert_eq!(t.caret(), (4, 4), "over the picture");
    t.keys("down");
    assert_eq!(t.caret(), (4, 4));
    t.keys("up up up up up");
    assert_eq!(t.caret(), (0, 4), "and back in the same column");
    t.keys("pagedown");
    assert!(t.caret().0 >= 3);
    t.keys("pagedown pagedown pageup shift-pageup pageup");
    assert_eq!(t.caret(), (0, 0));
}

/// A page is one of the window, also from a picture that is higher.
#[gpui::test]
fn a_page_beside_a_high_picture(cx: &mut TestAppContext) {
    let rows = "a\n".repeat(60);
    let mut t = Test::new(cx, &format!("{rows}!40x2000\nb"), 40, 10.0);
    t.put((60, 0));
    t.keys("pageup");
    assert_eq!(t.caret().0, 51);
    t.keys("pageup");
    assert_eq!(t.caret().0, 42);
    t.keys("pagedown pagedown");
    assert_eq!(t.caret().0, 60);
    t.keys("pagedown");
    assert_eq!(t.caret().0, 61);
}

/// REQ-1113: over lines of every kind.
#[gpui::test]
fn the_pointer_selects(cx: &mut TestAppContext) {
    let mut t = Test::new(cx, "one two\n明天，go\n\nlast", 40, 10.0);
    let at = |t: &Test, column: f32, row: f32| t.point(column, row);
    let place = at(&t, 4.1, 0.0);
    t.click(place, 1);
    assert_eq!(t.caret(), (0, 4));
    let place = at(&t, 2.0, 3.0);
    t.press(place, 1, Modifiers::shift());
    t.release(place);
    assert_eq!(t.selected(), [(0, 4), (3, 2)]);
    let place = at(&t, 5.0, 0.0);
    t.click(place, 2);
    assert_eq!(t.selected(), [(0, 4), (0, 7)]);
    t.click(place, 3);
    assert_eq!(t.selected(), [(0, 0), (0, 7)]);
    // A drag goes on by what the press took.
    t.press(place, 1, Modifiers::none());
    let to = at(&t, 0.9, 3.0);
    t.drag(to);
    assert_eq!(t.selected(), [(0, 5), (3, 1)]);
    t.release(to);
    t.drag(at(&t, 9.0, 1.0));
    assert_eq!(t.selected(), [(0, 5), (3, 1)], "the button is up");
    t.press(place, 2, Modifiers::none());
    t.drag(at(&t, 1.0, 1.0));
    assert_eq!(t.selected(), [(0, 4), (1, 6)]);
    t.drag(at(&t, 1.0, 0.0));
    assert_eq!(t.selected(), [(0, 7), (0, 0)]);
    t.release(place);
    let below = at(&t, 0.0, 8.0);
    t.click(below, 1);
    assert_eq!(t.caret(), (3, 4), "below the note is its end");
}

#[gpui::test]
fn a_press_puts_the_caret_on_the_nearer_side(cx: &mut TestAppContext) {
    for text in ["好", "a好", "a👨‍👩‍👧", "ab"] {
        let mut t = Test::new(cx, text, 40, 10.0);
        let last = words::before(text, text.len());
        let (left, right) = t.input(|e, window, _| {
            let x = |at| e.layout.x_of(At { line: 0, row: 0 }, at, window);
            (x(last), x(text.len()))
        });
        for (part, at) in [(0.3, last), (0.7, text.len())] {
            t.click(point(left + (right - left) * part, px(5.0)), 1);
            assert_eq!(t.caret(), (0, at), "{text}");
        }
    }
}

/// The word under the pointer, on whichever half of its last letter.
#[gpui::test]
fn a_double_click_takes_the_word_it_is_on(cx: &mut TestAppContext) {
    let mut t = Test::new(cx, "a b，one two three ", 16, 10.0);
    assert_eq!(t.rows(), ["a b，one two ", "three "]);
    for (column, row, word) in [
        (0.1, 0.0, (0, 1)),
        (0.9, 0.0, (0, 1)),
        (1.4, 0.0, (1, 2)),
        (2.9, 0.0, (2, 3)),
        (3.9, 0.0, (3, 6)),
        (4.1, 0.0, (6, 9)),
        (6.9, 0.0, (6, 9)),
        (10.9, 0.0, (10, 13)),
        (15.0, 0.0, (10, 13)),
        (4.9, 1.0, (14, 19)),
        (12.0, 1.0, (14, 19)),
    ] {
        let place = t.point(column, row);
        t.click(place, 2);
        assert_eq!(
            t.selected(),
            [(0, word.0), (0, word.1)],
            "column {column} of row {row}"
        );
    }
    let (from, to) = (t.point(0.9, 0.0), t.point(6.9, 0.0));
    t.press(from, 2, Modifiers::none());
    t.drag(to);
    assert_eq!(t.selected(), [(0, 0), (0, 9)]);
}

#[gpui::test]
fn a_drag_past_the_edge_scrolls(cx: &mut TestAppContext) {
    let text = (0..40)
        .map(|i| i.to_string())
        .collect::<Vec<_>>()
        .join("\n");
    let mut t = Test::new(cx, &text, 40, 5.0);
    let from = t.point(0.0, 1.0);
    t.press(from, 1, Modifiers::none());
    let below = t.point(0.0, 12.0);
    t.drag(below);
    assert_eq!(t.down(), 0.0);
    // The tests have no frames of their own.
    let pull = |t: &mut Test| t.input(|e, window, cx| e.pull_once(window, cx));
    assert!(pull(&mut t));
    let (once, caret) = (t.down(), t.selection().caret);
    assert!(
        once > 0.0 && once < f64::from(ROW) * 5.0 && caret.line < 10,
        "not at once: {once} {caret:?}"
    );
    let frames = (0..100).take_while(|_| pull(&mut t)).count();
    assert!((2..100).contains(&frames), "it stops at the end: {frames}");
    assert_eq!(
        (t.down(), t.selected()),
        (f64::from(ROW) * 35.0, [(1, 0), (39, 0)])
    );
    let above = point(px(0.0), px(-5.0));
    t.drag(above);
    let frames = (0..1000).take_while(|_| pull(&mut t)).count();
    assert!(
        (2..1000).contains(&frames),
        "and at the beginning: {frames}"
    );
    assert_eq!((t.down(), t.selected()), (0.0, [(1, 0), (0, 0)]));
    t.drag(from);
    assert!(!pull(&mut t), "back in the note");
    t.drag(below);
    t.release(below);
    assert!(!pull(&mut t));
}

/// REQ-1111: at once, and nothing else moves.
#[gpui::test]
fn a_press_on_a_box_ticks_it(cx: &mut TestAppContext) {
    let mut t = Test::new(cx, "one\n[] two\n- three\n[] four and more of it", 14, 3.0);
    t.put((0, 2));
    let place = point(px(5.0), px(ROW * 1.5));
    t.click(place, 1);
    assert_eq!(
        (t.text().lines().nth(1).unwrap(), t.caret()),
        ("[x] two", (0, 2))
    );
    t.click(place, 2);
    assert_eq!(
        t.text().lines().nth(1),
        Some("[x] two"),
        "a double click is two"
    );
    t.click(point(px(5.0), px(ROW * 2.5)), 1);
    assert_eq!(
        (t.text().lines().nth(2).unwrap(), t.caret()),
        ("- three", (2, 0))
    );
    // The caret is out of sight and stays there.
    t.put((0, 2));
    let wheel = ScrollEvent {
        position: place,
        delta: ScrollDelta::Pixels(point(px(0.0), px(-1000.0))),
        ..Default::default()
    };
    t.cx.simulate_event(wheel);
    let down = t.down();
    assert!(down > 0.0);
    let rows = t.rows().len() as f64;
    let second = (rows - 1.0) * f64::from(ROW) - down;
    t.click(point(px(5.0), px(second as f32 + 3.0)), 1);
    assert!(t.text().contains("[] four"), "the second row has no box");
    t.host.editable.set(false);
    t.put((0, 0));
    t.click(place, 1);
    assert!(t.text().contains("[x] two"));
}

/// The pointer is a hand over what is seen of a box, and not over what is beside the note.
#[gpui::test]
fn a_box_that_is_partly_in_sight(cx: &mut TestAppContext) {
    let mut t = Test::new(cx, "[] one\n[] two\n[] six", 40, 10.0);
    t.input(|e, _, _| (e.down, e.follow) = (f64::from(ROW) * 0.5, false));
    let space = gpui::size(px(100.0), px(ROW * 2.0));
    let editor = t.editor.clone();
    let origin = point(px(0.0), px(50.0));
    let (_, frame) =
        t.cx.draw(origin, space.map(gpui::AvailableSpace::Definite), |_, _| {
            super::draw::Rows { editor }
        });
    let seen: Vec<_> = frame
        .boxes
        .iter()
        .map(|b| b.bounds.intersect(&b.content_mask.bounds))
        .map(|b| (f32::from(b.top()), f32::from(b.bottom())))
        .collect();
    let place = |row: f32| 50.0 + ROW * row;
    assert_eq!(
        seen,
        [
            (place(0.0), place(0.5)),
            (place(0.5), place(1.5)),
            (place(1.5), place(2.0))
        ]
    );
}

/// REQ-1111: also when the keyboard was elsewhere.
#[gpui::test]
fn a_press_on_a_box_does_not_scroll_to_the_caret(cx: &mut TestAppContext) {
    let text = (0..20)
        .map(|i| format!("[] {i}"))
        .collect::<Vec<_>>()
        .join("\n");
    let mut t = Test::new(cx, &text, 14, 3.0);
    t.input(|_, window, cx| window.blur(cx));
    let place = point(px(5.0), px(5.0));
    let delta = ScrollDelta::Pixels(point(px(0.0), px(-10.0 * ROW)));
    t.cx.simulate_event(ScrollEvent {
        position: place,
        delta,
        ..Default::default()
    });
    let down = t.down();
    assert_eq!(down, f64::from(ROW) * 10.0);
    t.click(place, 1);
    t.input(|_, window, _| window.refresh());
    assert!(t.text().contains("[x] 10"));
    assert_eq!(t.down(), down);
}

/// REQ-1113: styles and pictures inside the program, plain text outside it.
#[gpui::test]
fn copying_keeps_the_styles_inside_the_program(cx: &mut TestAppContext) {
    let mut t = Test::new(cx, "# head\n[x] done\n!40x20\n- item\nend", 40, 20.0);
    t.keys("ctrl-a ctrl-c");
    let plain = "head\n- [x] done\n- item\nend";
    let item = t.cx.read_from_clipboard().unwrap();
    assert_eq!(item.text().as_deref(), Some(plain));
    t.keys("ctrl-end enter ctrl-v");
    let once = "# head\n[x] done\n!40x20\n- item\nend";
    assert_eq!(t.text(), format!("{once}\n{once}"));
    // The same text from another program is only text.
    t.cx.write_to_clipboard(ClipboardItem::new_string(plain.into()));
    t.keys("ctrl-a ctrl-0 shift-insert");
    assert_eq!(t.text(), plain);
    assert!(read(&*t.host, |e| e.lines().iter().all(|l| l
        .words()
        .unwrap()
        .mark
        == Mark::BODY))
    .unwrap());
    t.keys("ctrl-a ctrl-x");
    assert_eq!(
        (t.text(), t.cx.read_from_clipboard().unwrap().text()),
        (String::new(), Some(plain.into()))
    );
    // Nothing selected: the clipboard stays.
    t.keys("ctrl-c ctrl-x shift-delete");
    assert_eq!(
        t.cx.read_from_clipboard().unwrap().text().as_deref(),
        Some(plain)
    );
    t.cx.write_to_clipboard(ClipboardItem::new_string("a\r\nb\u{0}\u{2028}c\td".into()));
    t.keys("ctrl-v");
    assert_eq!(t.text(), "a\nb\nc\td");
}

/// REQ-1115.
#[gpui::test]
fn an_edit_past_the_limit_is_refused_and_told(cx: &mut TestAppContext) {
    let mut t = Test::new(cx, &"a".repeat(TEXT_LIMIT - 2), 4000, 10.0);
    let told = t.told();
    t.typed("bc");
    assert_eq!(told.take(), [NoteEditorEvent::Changed; 2]);
    t.typed("d");
    t.keys("enter");
    t.compose("ni");
    assert_eq!(told.take(), [NoteEditorEvent::TooLong; 2]);
    t.commit("你");
    t.cx.write_to_clipboard(ClipboardItem::new_string("xx".into()));
    t.keys("ctrl-v");
    assert_eq!(told.take(), [NoteEditorEvent::TooLong; 2]);
    assert_eq!(
        read(&*t.host, |e| (e.size(), e.lines().len())),
        Some((TEXT_LIMIT, 1))
    );
    t.keys("right up");
    assert_eq!(told.take(), [], "the caret is no change");
}

/// REQ-1133: a note in 最近删除 can be read, selected and copied.
#[gpui::test]
fn a_note_that_cannot_be_edited(cx: &mut TestAppContext) {
    let text = "[] one\ntwo";
    let mut t = Test::new(cx, text, 40, 10.0);
    t.host.editable.set(false);
    t.input(|_, window, _| window.refresh());
    t.typed("x");
    t.keys("enter backspace delete ctrl-1 ctrl-enter alt-down shift-right ctrl-x ctrl-v ctrl-z");
    t.click(point(px(5.0), px(5.0)), 1);
    assert_eq!(t.text(), text);
    assert!(t.cx.read_from_clipboard().is_none());
    t.keys("ctrl-a ctrl-c");
    assert_eq!(
        t.cx.read_from_clipboard().unwrap().text().as_deref(),
        Some("- [ ] one\ntwo")
    );
    // A key that would change it does not move the caret either, at the end of a wrapped row.
    let mut t = Test::new(cx, "aaaa bbbb cccc", 5, 10.0);
    t.host.editable.set(false);
    t.put((0, 0));
    t.keys("end");
    let place = t.caret_place();
    t.keys("backspace enter ctrl-1 ctrl-z");
    assert_eq!(t.caret_place(), place);
    t.keys("shift-home");
    assert_eq!(t.selection().ends().0, Pos::new(0, 0));
}

#[gpui::test]
fn what_is_in_sight(cx: &mut TestAppContext) {
    let text = (0..20)
        .map(|_| "one two three")
        .collect::<Vec<_>>()
        .join("\n");
    let mut t = Test::new(cx, &text, 14, 5.0);
    let row = f64::from(ROW);
    t.keys("ctrl-end");
    assert_eq!(t.down(), row * 15.0);
    t.keys("up up up up");
    assert_eq!(t.down(), row * 15.0);
    t.keys("up");
    assert_eq!(t.down(), row * 14.0);
    let wheel = |t: &mut Test, lines: f32| {
        let delta = ScrollDelta::Lines(point(0.0, lines));
        let event = ScrollEvent {
            position: point(px(5.0), px(5.0)),
            delta,
            ..Default::default()
        };
        t.cx.simulate_event(event);
    };
    wheel(&mut t, 4.0);
    assert_eq!(t.down(), row * 10.0, "the caret is not brought back");
    t.typed("x");
    assert_eq!(t.down(), row * 10.0, "it is in sight");
    wheel(&mut t, 100.0);
    assert_eq!(t.down(), 0.0);
    // Two rows for a line now: the line at the top stays there.
    wheel(&mut t, -6.0);
    t.resize(9, 5.0);
    assert_eq!((t.rows().len(), t.down()), (40, row * 12.0));
    t.typed("y");
    assert_eq!(t.caret_place().1, ROW * 4.0, "typing brings the caret back");
    t.resize(9, 2.0);
    assert_eq!(t.caret_place().1, ROW, "a caret that was seen stays so");
    // Another note begins at its caret.
    t.host.editor.replace(Some(note("new")));
    t.input(|e, _, cx| e.show_another(cx));
    assert_eq!((t.rows(), t.down()), (vec!["new".into()], 0.0));
    assert!(t.input(|e, _, _| e.takes_text()));
    t.host.editor.replace(None);
    t.input(|e, _, cx| e.show_another(cx));
    assert!(!t.input(|e, _, _| e.takes_text()), "no input method opens");
    t.keys("ctrl-a down enter ctrl-c ctrl-v left");
    t.typed("x");
    t.click(point(px(5.0), px(5.0)), 2);
}

/// The keys work in the note that was just put in the window, before it is drawn.
#[gpui::test]
fn a_key_before_the_first_frame_of_another_note(cx: &mut TestAppContext) {
    for (key, to) in [("down", (1, 0)), ("end", (0, 3)), ("pagedown", (2, 0))] {
        let mut t = Test::new(cx, "a", 40, 3.0);
        t.host.editor.replace(Some(note("one\ntwo\nsix")));
        let event = KeyDownEvent {
            keystroke: gpui::Keystroke::parse(key).unwrap(),
            is_held: false,
            prefer_character_input: false,
        };
        t.input(|e, window, cx| {
            e.show_another(cx);
            e.on_key_down(&event, window, cx);
        });
        assert_eq!(t.caret(), to, "{key}");
    }
}

/// REQ-1108, REQ-1119.
#[gpui::test]
fn a_heading_is_larger_and_a_picture_fits(cx: &mut TestAppContext) {
    let mut t = Test::new(cx, "body\n# head\n!20x10\n!4000x2000", 40, 30.0);
    let extents = t.input(|e, _, _| {
        (0..4)
            .map(|line| e.layout.extent(At { line, row: 0 }))
            .collect::<Vec<_>>()
    });
    assert!(extents[1].1 > extents[0].1 * 1.2, "{extents:?}");
    assert!(
        extents[1].0 > extents[0].0 + extents[0].1,
        "with space above it"
    );
    let scale = t.cx.update(|window, _| f64::from(window.scale_factor()));
    assert_eq!(
        extents[2].1,
        10.0 / scale,
        "one pixel of it is one of the screen"
    );
    let width = f64::from(t.em) * 40.5;
    assert!((extents[3].1 - width / 2.0).abs() < 0.01, "{extents:?}");
}

// ---- Pictures ----

fn image() -> ClipboardEntry {
    ClipboardEntry::Image(gpui::Image::from_bytes(gpui::ImageFormat::Png, vec![7]))
}

fn files(names: &[&str]) -> gpui::ExternalPaths {
    gpui::ExternalPaths(names.iter().map(PathBuf::from).collect())
}

/// REQ-1116: files, then text, then a picture, as the clipboard history has it.
#[gpui::test]
fn what_of_the_clipboard_is_pasted(cx: &mut TestAppContext) {
    let mut t = Test::new(cx, "one\ntwo", 40, 10.0);
    t.put((0, 1));
    let text = |text: &str| ClipboardEntry::String(gpui::ClipboardString::new(text.into()));
    let all = files(&["a.png", "b.txt"]);
    let sources = || vec!["a.png", "b.txt"];
    let paste = |t: &mut Test, entries: Vec<ClipboardEntry>| {
        t.cx.write_to_clipboard(ClipboardItem { entries });
        t.keys("ctrl-v");
        let asked = t.host.asked.take().into_iter();
        asked.map(|(_, sources)| sources).collect::<Vec<_>>()
    };
    let asked = paste(
        &mut t,
        vec![text("x"), image(), ClipboardEntry::ExternalPaths(all)],
    );
    let wanted: Vec<_> = sources()
        .into_iter()
        .map(|name| Source::File(name.into()))
        .collect();
    assert!(asked == [wanted]);
    for entries in [vec![image()], vec![image(), text(" \n")]] {
        let asked = paste(&mut t, entries);
        assert!(asked == [vec![Source::Pasted(vec![7])]]);
    }
    assert_eq!(t.text(), "one\ntwo", "nothing before the copies are there");
    let two = paste(&mut t, vec![image(), image()]);
    assert_eq!(two[0].len(), 2);
    assert!(paste(&mut t, vec![image(), text("x")]).is_empty());
    assert_eq!(t.text(), "oxne\ntwo");
    assert!(paste(&mut t, vec![text(" ")]).is_empty());
    assert_eq!(t.text(), "ox ne\ntwo");
    assert!(paste(&mut t, vec![text("甲"), image(), text("乙"), text(" ")]).is_empty());
    assert_eq!(t.text(), "ox 甲乙 ne\ntwo");
    t.host.editable.set(false);
    assert!(paste(&mut t, vec![image()]).is_empty());
    t.input(|e, _, cx| e.add_pictures(vec![Source::Pasted(vec![7])], cx));
    assert!(t.host.asked.take().is_empty());
}

/// REQ-1120: a picture that is copied alone is one for other programs, and the same one for the notes.
#[gpui::test]
fn a_picture_copied_alone(cx: &mut TestAppContext) {
    let mut t = Test::new(cx, "a\n!40x20\nb", 40, 10.0);
    let told = t.told();
    t.cx.write_to_clipboard(ClipboardItem::new_string("old".into()));
    t.select((1, 0), (1, 1));
    assert_eq!(
        t.input(|e, _, _| e.selected_picture()),
        Some(picture(40, 20))
    );
    t.keys("ctrl-c");
    assert_eq!(t.host.alone.get(), Some(picture(40, 20)));
    let there = t.cx.read_from_clipboard().unwrap();
    assert_eq!(there.text().as_deref(), Some("old"), "the host's to do");
    t.keys("ctrl-end ctrl-v");
    assert_eq!(t.text(), "a\n!40x20\nb\n!40x20");
    // It goes after the caret's line, and what is selected stays.
    t.select((0, 0), (0, 1));
    t.keys("ctrl-v");
    assert_eq!(
        (t.text(), t.caret()),
        ("a\n!40x20\n!40x20\nb\n!40x20".into(), (1, 1))
    );
    t.keys("ctrl-z ctrl-end");
    // It waits for one that was asked for before.
    t.input(|e, _, cx| e.add_pictures(vec![Source::Pasted(vec![])], cx));
    t.keys("ctrl-v");
    let mut asked = t.host.asked.take();
    assert!(asked[1].1 == [Source::Kept(picture(40, 20))]);
    for ((place, _), new) in asked.drain(..).zip([picture(30, 20), picture(40, 20)]) {
        edit(&*t.host, Editor::select_all).unwrap();
        t.input(|e, window, cx| e.insert_pictures(place, vec![new], window, cx));
    }
    assert_eq!(t.text(), "a\n!40x20\nb\n!40x20\n!30x20\n!40x20");
    t.keys("ctrl-z ctrl-z ctrl-end");
    // Something else was copied since, by whomever.
    t.host.alone.set(None);
    t.keys("ctrl-v");
    assert_eq!(t.text(), "a\n!40x20\nb\n!40x20\nold");
    // Text and pictures together are text for others.
    t.select((0, 0), (2, 1));
    assert_eq!(t.input(|e, _, _| e.selected_picture()), None);
    t.keys("ctrl-c");
    assert_eq!(
        (t.host.alone.get(), &*t.host.copied.borrow()),
        (None, &vec![picture(40, 20)])
    );
    // The last note that had it was deleted for good.
    t.host.copied.take();
    told.take();
    t.keys("ctrl-a ctrl-v");
    assert_eq!(t.text(), "a\nb");
    let expected = [NoteEditorEvent::PicturesGone, NoteEditorEvent::Changed];
    assert_eq!(told.take(), expected);
}

/// REQ-1116. A picture takes a moment to be read.
#[gpui::test]
fn pictures_arrive_while_the_note_is_used(cx: &mut TestAppContext) {
    let ask = |t: &mut Test| t.input(|e, _, cx| e.add_pictures(vec![Source::Pasted(vec![])], cx));
    let two = [picture(30, 34), picture(40, 34)];
    let text = "a1\na2\na3\na4\na5\na6\na7\na8";
    let with_two = "a1\n!30x34\n!40x34\na2\na3\na4\na5\na6\na7\na8";
    let mut t = Test::new(cx, text, 20, 2.0);
    let top = |t: &mut Test, line| t.input(|e, _, _| e.layout.extent(At { line, row: 0 }).0);
    t.put((0, 0));
    ask(&mut t);
    t.answer(&two);
    assert_eq!((t.text(), t.caret()), (with_two.into(), (2, 1)));
    assert!(t.down() > 0.0, "the caret is followed");
    t.keys("ctrl-z");
    assert_eq!((t.text(), t.caret()), (text.into(), (0, 0)), "one step");

    // The user went on further down: what is seen there stays where it is.
    ask(&mut t);
    t.put((6, 1));
    let (down, place) = (t.down(), t.caret_place());
    assert!(down > 0.0);
    t.answer(&two);
    assert_eq!((t.text(), t.caret()), (with_two.into(), (8, 1)));
    assert_eq!(t.caret_place(), place);
    let added = top(&mut t, 3) - f64::from(ROW);
    assert_eq!(t.down(), down + added);
    t.keys("ctrl-z");

    // The user has only scrolled: what is seen stays there too.
    let wheel = |t: &mut Test| {
        t.cx.simulate_event(ScrollEvent {
            position: point(px(5.0), px(5.0)),
            delta: ScrollDelta::Lines(point(0.0, -4.0)),
            ..Default::default()
        })
    };
    t.put((0, 0));
    ask(&mut t);
    wheel(&mut t);
    let down = t.down();
    assert!(down > f64::from(ROW));
    t.answer(&two);
    assert_eq!((t.text(), t.caret()), (with_two.into(), (0, 0)));
    let added = top(&mut t, 3) - f64::from(ROW);
    assert_eq!(t.down(), down + added);
    t.keys("ctrl-z");
    // It was scrolled before that, so nothing is taken away.
    t.put((0, 0));
    wheel(&mut t);
    ask(&mut t);
    t.answer(&two);
    assert_eq!(t.caret(), (2, 1));
    t.keys("ctrl-z");

    // An input method composes, further down or at the very place.
    for line in [6, 0] {
        t.put((0, 0));
        ask(&mut t);
        t.put((line, 1));
        t.compose("ni");
        let rows = t.rows();
        t.answer(&two);
        assert_eq!(t.rows().len(), rows.len() + 2);
        assert!(t.input(|e, _, _| e.composing()));
        t.commit("你");
        let at = if line == 0 { 0 } else { line + 2 };
        assert_eq!(t.caret(), (at, 4));
        let changed = t.text().split('\n').nth(at).unwrap().to_owned();
        assert_eq!(changed, format!("a你{}", line + 1));
        t.keys("ctrl-z ctrl-z");
        assert_eq!(t.text(), text);
    }
    // It composes over a part that it has named, which moves too.
    t.put((0, 0));
    ask(&mut t);
    t.put((6, 2));
    t.input(|e, window, cx| {
        e.replace_and_mark_text_in_range(Some(0..1), "x", None, window, cx);
    });
    t.answer(&two);
    t.commit("y");
    assert_eq!(t.text(), with_two.replace("a7", "y7"));

    // None was good, and a note that cannot be edited any more.
    let left = t.text();
    ask(&mut t);
    t.answer(&[]);
    ask(&mut t);
    t.host.editable.set(false);
    t.answer(&two);
    assert_eq!(t.text(), left);
}

/// REQ-1120.
#[gpui::test]
fn a_press_on_a_picture(cx: &mut TestAppContext) {
    // Each row of text is 17 high.
    let mut t = Test::new(cx, "one\n!100x68\ntwo", 40, 20.0);
    let scale = t.cx.update(|window, _| window.scale_factor());
    let (wide, high) = (100.0 / scale, 68.0 / scale);
    let told = t.told();
    for x in [2.0, wide - 2.0] {
        t.put((0, 0));
        t.click(point(px(x), px(ROW + high / 2.0)), 1);
        assert_eq!((t.selected(), t.quads()), ([(1, 0), (1, 1)], 1));
    }
    assert_eq!(told.take(), []);
    t.click(point(px(wide / 2.0), px(ROW + high / 2.0)), 2);
    assert_eq!(
        told.take(),
        [NoteEditorEvent::OpenPicture(picture(100, 68))]
    );
    assert_eq!(t.selected(), [(1, 0), (1, 1)]);
    // Beside it is the caret's place after it.
    let beside = point(px(wide + 20.0), px(ROW + high / 2.0));
    t.click(beside, 1);
    assert_eq!(t.caret(), (1, 1));
    t.click(beside, 2);
    assert_eq!(told.take(), []);
    // A drag from it takes the text with it.
    t.press(point(px(5.0), px(ROW + 5.0)), 1, Modifiers::none());
    let to = point(px(2.2 * t.em), px(5.0));
    t.drag(to);
    assert_eq!(t.selected(), [(1, 1), (0, 2)]);
    t.release(to);
    t.click(point(px(5.0), px(ROW + 5.0)), 1);
    t.keys("alt-up");
    assert_eq!(t.text(), "!100x68\none\ntwo");
    t.keys("delete");
    assert_eq!(t.text(), "one\ntwo");
    t.keys("ctrl-z");
    assert_eq!(t.text(), "!100x68\none\ntwo");

    // One that is only partly in sight does not move away from under the pointer.
    let mut t = Test::new(cx, "one\n!100x68\ntwo", 40, 2.0);
    let told = t.told();
    t.click(point(px(5.0), px(ROW + 5.0)), 2);
    assert_eq!((t.down(), t.selected()), (0.0, [(1, 0), (1, 1)]));
    assert_eq!(told.take().len(), 1);
}

#[gpui::test]
fn two_pictures_do_not_touch(cx: &mut TestAppContext) {
    let mut t = Test::new(cx, "!40x20\n!40x20\na", 40, 20.0);
    let extents = t.input(|e, _, _| [0, 1, 2].map(|line| e.layout.extent(At { line, row: 0 })));
    assert_eq!(extents[0].0, 0.0);
    assert_eq!(extents[1].0, extents[0].1 + f64::from(SIZE) / 2.0);
    // A press between them is one on neither.
    let told = t.told();
    t.click(point(px(5.0), px(extents[0].1 as f32 + 2.0)), 2);
    assert_eq!(told.take(), []);
}

/// The view begins in the middle of a picture, which gets lower as the note gets narrower.
#[gpui::test]
fn the_same_part_of_a_picture_is_seen_in_another_width(cx: &mut TestAppContext) {
    let mut t = Test::new(cx, "one\n!2000x20000\ntwo", 40, 5.0);
    t.cx.simulate_event(ScrollEvent {
        position: point(px(5.0), px(5.0)),
        delta: ScrollDelta::Pixels(point(px(0.0), px(-1000.0))),
        ..Default::default()
    });
    let part = |t: &mut Test| {
        let down = t.down();
        let (top, height) = t.input(|e, _, _| e.layout.extent(At { line: 1, row: 0 }));
        ((down - top) / height, height)
    };
    let (before, high) = part(&mut t);
    assert!((0.2..0.8).contains(&before), "{before}");
    t.resize(20, 5.0);
    let (after, low) = part(&mut t);
    assert!(low < high * 0.6);
    assert!((after - before).abs() < 0.001, "{before} {after}");
}

/// REQ-1119: read once, and made again only for another size or when a note is shown.
#[gpui::test]
fn a_picture_is_read_when_it_is_in_sight(cx: &mut TestAppContext) {
    let text = "!50x17\none\ntwo\nthree\nfour\nfive\nsix\nseven\n!200x100";
    let mut t = Test::new(cx, text, 10, 4.0);
    assert_eq!(t.reads(), [50]);
    t.put((1, 0));
    t.typed("x");
    t.keys("down up");
    assert_eq!(t.reads(), [0u8; 0]);
    t.keys("ctrl-end");
    assert_eq!(t.reads(), [200]);
    t.keys("ctrl-home ctrl-end");
    assert_eq!(t.reads(), [0u8; 0]);
    t.resize(9, 4.0);
    assert_eq!(t.reads(), [200], "it is as wide as the note");
    t.keys("ctrl-home");
    assert_eq!(t.reads(), [0u8; 0], "this one is as large as before");
    // A file that was changed may say two sizes of one copy: 306 has the digest of 50. Each is made once, and
    // the first was there already, but its copy may have gone since.
    t.host.editor.replace(Some(note("!50x17\n!306x17")));
    t.input(|e, _, cx| e.show_another(cx));
    assert_eq!(t.reads(), [50, 50]);
    t.typed("x");
    assert_eq!(t.reads(), [0u8; 0]);
}

/// REQ-1122.
#[gpui::test]
fn a_picture_whose_copy_is_missing(cx: &mut TestAppContext) {
    let mut t = Test::new(cx, "one", 40, 20.0);
    t.host.missing.lock().unwrap().insert(4);
    t.host.editor.replace(Some(note("one\n!4x3\ntwo")));
    t.input(|e, _, cx| e.show_another(cx));
    assert_eq!(t.reads(), [4]);
    // There is room to say so, and the note is as usable as before.
    let (_, height) = t.input(|e, _, _| e.layout.extent(At { line: 1, row: 0 }));
    assert_eq!(height, f64::from(ROW) * 2.0);
    let told = t.told();
    t.click(point(px(SIZE * 7.0), px(ROW * 2.0)), 2);
    assert_eq!((t.selected(), told.take()), ([(1, 0), (1, 1)], vec![]));
    t.put((2, 3));
    t.typed("x");
    assert_eq!(t.reads(), [0u8; 0], "it is not looked for all the time");
    // The same picture is put in once more, and its copy is there again.
    t.host.missing.lock().unwrap().clear();
    t.input(|e, _, cx| e.add_pictures(vec![Source::Pasted(vec![])], cx));
    t.answer(&[picture(4, 3)]);
    assert_eq!(t.reads(), [4]);
    let (_, height) = t.input(|e, _, _| e.layout.extent(At { line: 1, row: 0 }));
    assert!(height < f64::from(ROW));
    // Its copy goes while another note is shown.
    t.host.missing.lock().unwrap().insert(4);
    t.input(|e, _, cx| e.show_another(cx));
    assert_eq!(t.reads(), [4]);
    let (_, height) = t.input(|e, _, _| e.layout.extent(At { line: 1, row: 0 }));
    assert_eq!(height, f64::from(ROW) * 2.0);
    t.typed("x");
    assert_eq!(t.reads(), [0u8; 0]);
}

/// Its frame is much higher than the window. What is said stands in the middle of the part that is in sight.
#[gpui::test]
fn a_long_picture_whose_copy_is_missing(cx: &mut TestAppContext) {
    let mut t = Test::new(cx, "one", 40, 8.0);
    t.host.missing.lock().unwrap().insert(20);
    t.host.editor.replace(Some(note("one\n!20x9000\ntwo")));
    t.input(|e, _, cx| e.show_another(cx));
    t.put((0, 0));
    let mut said = |down: f32| {
        t.cx.simulate_event(ScrollEvent {
            position: point(px(5.0), px(5.0)),
            delta: ScrollDelta::Pixels(point(px(0.0), px(-down))),
            ..Default::default()
        });
        t.input(|e, window, cx| {
            let bounds = e.bounds.unwrap();
            let spec = e.layout.spec().unwrap().clone();
            let theme = Theme::of(cx);
            let mut frame = e.paint_list(&spec, bounds, window, &theme);
            let words = frame.lines.len();
            e.put_pictures(&mut frame, &spec, bounds, window, &theme);
            let [(at, high, _)] = &frame.lines[words..] else {
                panic!("{}", frame.lines.len() - words);
            };
            let (_, space) = frame.pictures[0];
            let sight = space.intersect(&bounds);
            assert!(at.y >= space.top() && at.y + *high <= space.bottom());
            f32::from(at.y + *high / 2.0 - sight.center().y).abs() < 1.0
        })
    };
    assert!(said(0.0), "its top");
    assert!(said(4000.0), "its middle");
}

/// The frame of a missing picture further up stays as high as it is.
#[gpui::test]
fn a_missing_picture_above_while_others_arrive(cx: &mut TestAppContext) {
    let text = "!4x3\none\ntwo\nthree\nfour\nfive\nsix\nseven";
    let mut t = Test::new(cx, "", 40, 3.0);
    t.host.missing.lock().unwrap().insert(4);
    t.host.editor.replace(Some(note(text)));
    t.input(|e, _, cx| e.show_another(cx));
    t.put((7, 0));
    t.input(|e, _, cx| e.add_pictures(vec![Source::Pasted(vec![])], cx));
    t.put((6, 1));
    let place = t.caret_place();
    t.answer(&[picture(30, 34)]);
    assert_eq!(t.caret_place(), place);
    t.keys("ctrl-z");
    // It comes itself: now it is as high as it is.
    t.input(|e, _, cx| e.add_pictures(vec![Source::Pasted(vec![])], cx));
    t.put((5, 1));
    let place = t.caret_place();
    t.host.missing.lock().unwrap().clear();
    t.answer(&[picture(4, 3)]);
    assert_eq!(t.caret_place(), place);

    // The window begins within the frame of the missing picture, which becomes lower. What is left of it stays in sight.
    let mut t = Test::new(cx, "", 40, 3.0);
    t.host.missing.lock().unwrap().insert(4);
    t.host.editor.replace(Some(note(text)));
    t.input(|e, _, cx| e.show_another(cx));
    t.put((7, 0));
    t.input(|e, _, cx| e.add_pictures(vec![Source::Pasted(vec![])], cx));
    t.cx.simulate_event(ScrollEvent {
        position: point(px(5.0), px(5.0)),
        delta: ScrollDelta::Pixels(point(px(0.0), px(1000.0))),
        ..Default::default()
    });
    t.cx.simulate_event(ScrollEvent {
        position: point(px(5.0), px(5.0)),
        delta: ScrollDelta::Pixels(point(px(0.0), px(-20.0))),
        ..Default::default()
    });
    let part = |t: &mut Test| {
        t.input(|e, _, _| {
            let (top, height) = e.layout.extent(At { line: 0, row: 0 });
            ((e.down - top) / height, height)
        })
    };
    let (before, high) = part(&mut t);
    assert!(before > 0.0 && before < 1.0);
    t.host.missing.lock().unwrap().clear();
    t.answer(&[picture(4, 3)]);
    let (after, low) = part(&mut t);
    assert!(
        low < high && (after - before).abs() < 1e-6,
        "{before} {after}"
    );
}

/// REQ-1116: the caret goes to where files are dropped, and they go after its line.
#[gpui::test]
fn files_are_dropped(cx: &mut TestAppContext) {
    use gpui::FileDropEvent;
    let mut t = Test::new(cx, "one\ntwo\nthree", 40, 10.0);
    let dropping = |t: &mut Test| t.input(|e, _, _| e.dropping);
    let over = |t: &mut Test, at| {
        t.cx.simulate_event(FileDropEvent::Pending { position: at });
        t.cx.run_until_parked();
    };
    let second = t.point(1.0, 1.0);
    let enter = || FileDropEvent::Entered {
        position: second,
        paths: files(&["a.png", "b.png"]),
    };
    t.cx.simulate_event(enter());
    over(&mut t, second);
    assert_eq!(dropping(&mut t), Some(1));
    let below = t.point(1.0, 8.0);
    over(&mut t, below);
    assert_eq!(dropping(&mut t), Some(2));
    let outside = t.point(1.0, 12.0);
    over(&mut t, outside);
    assert_eq!(dropping(&mut t), None);
    over(&mut t, second);
    t.cx.simulate_event(FileDropEvent::Exited);
    t.cx.run_until_parked();
    assert_eq!(dropping(&mut t), None);

    t.put((0, 0));
    let drop_there = |t: &mut Test| {
        t.cx.simulate_event(enter());
        t.cx.simulate_event(FileDropEvent::Submit { position: second });
        t.cx.run_until_parked();
    };
    drop_there(&mut t);
    assert_eq!(dropping(&mut t), None);
    let sources = t.host.asked.borrow()[0].1.len();
    assert_eq!((sources, t.caret()), (2, (1, 1)));
    t.answer(&[picture(30, 20), picture(40, 20)]);
    assert_eq!(t.text(), "one\ntwo\n!30x20\n!40x20\nthree");
    assert_eq!(t.caret(), (3, 1));
    t.host.editable.set(false);
    drop_there(&mut t);
    assert!(t.host.asked.borrow().is_empty());

    // While an input method composes, the caret stays, and so does what is composed.
    let mut t = Test::new(cx, "one\ntwo\nthree", 40, 10.0);
    t.put((0, 3));
    t.compose("ni");
    t.cx.simulate_event(enter());
    over(&mut t, second);
    assert_eq!(dropping(&mut t), Some(0));
    drop_there(&mut t);
    t.answer(&[picture(30, 20)]);
    assert!(t.input(|e, _, _| e.composing()));
    t.commit("你");
    assert_eq!(t.text(), "one你\n!30x20\ntwo\nthree");
    assert_eq!(t.caret(), (0, 6));

    // A window that is hardly there.
    let mut t = Test::new(cx, "one\ntwo", 40, 10.0);
    t.cx.simulate_event(enter());
    over(&mut t, second);
    assert!(dropping(&mut t).is_some());
    for rows in [0.05, 0.0] {
        t.resize(40, rows);
        // What is drawn while files are held over it, also when the pointer is outside by now.
        t.input(|e, window, cx| {
            e.dropping = Some(0);
            let spec = e.layout.spec().unwrap().clone();
            let theme = Theme::of(cx);
            let frame = e.paint_list(&spec, e.bounds.unwrap(), window, &theme);
            assert!(frame.over.iter().all(|q| q.bounds.size.height < px(2.0)));
        });
    }

    // Others arrive further up while they are held over the note. The line shown is the one they will go after.
    let mut t = Test::new(cx, "one\ntwo\nthree\nfour\nfive\nsix\nseven", 40, 3.0);
    t.put((0, 0));
    t.input(|e, _, cx| e.add_pictures(vec![Source::Pasted(vec![])], cx));
    t.cx.simulate_event(ScrollEvent {
        position: second,
        delta: ScrollDelta::Pixels(point(px(0.0), px(-2.0 * ROW))),
        ..Default::default()
    });
    t.cx.simulate_event(enter());
    over(&mut t, second);
    assert_eq!(dropping(&mut t), Some(3));
    t.answer(&[picture(30, 20)]);
    assert_eq!(dropping(&mut t), Some(4));
    t.cx.simulate_event(FileDropEvent::Submit { position: second });
    t.cx.run_until_parked();
    t.answer(&[picture(40, 20)]);
    assert!(t.text().contains("four\n!40x20\nfive"), "{}", t.text());
}

/// Only what changed is laid out again, and that must come to the same as all of it.
#[gpui::test]
fn a_layout_that_follows_the_edits_is_as_a_new_one(cx: &mut TestAppContext) {
    let mut t = Test::new(
        cx,
        "one two three four\n- five six seven\n!40x20\n# eight\n[] nine",
        9,
        6.0,
    );
    let mut seed = 7u64;
    let mut random = move |below: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % below as u64) as usize
    };
    for step in 0..600 {
        let keys = [
            "enter",
            "backspace",
            "delete",
            "ctrl-z",
            "ctrl-z",
            "ctrl-y",
            "alt-up",
            "alt-down",
            "ctrl-1",
            "ctrl-2",
            "ctrl-3",
            "ctrl-enter",
            "ctrl-c",
            "ctrl-v",
            "ctrl-backspace",
            "shift-down",
            "shift-up",
            "shift-left",
            "down",
            "up",
            "ctrl-right",
            "end",
            "pageup",
            "ctrl-end",
        ];
        match random(5) {
            0 => t.typed("go "),
            1 => {
                t.compose("ni");
                check(&mut t, step);
                t.commit(["你好 ", "", "呀"][random(3)]);
            }
            _ => t.keys(keys[random(keys.len())]),
        }
        check(&mut t, step);
    }

    fn check(t: &mut Test, step: usize) {
        t.input(|e, window, _| {
            let spec = e.layout.spec().unwrap().clone();
            let extents = |e: &NoteEditor| {
                let mut all = vec![];
                let mut next = Some(At { line: 0, row: 0 });
                while let Some(at) = next {
                    all.push((at, e.layout.extent(at)));
                    next = e.layout.down(at);
                }
                all
            };
            let (followed, height) = (extents(e), e.layout.height());
            for (at, (top, high)) in &followed {
                if e.layout.line(at.line).unwrap().row_count() > 0 {
                    assert_eq!(e.layout.at(top + high / 2.0), *at, "step {step}");
                }
            }
            e.layout.clear();
            e.lay_out_for(&spec, window);
            assert!(
                extents(e) == followed && e.layout.height() == height,
                "step {step}"
            );
        });
    }
}

/// PERF-1102, with the system's own fonts: what a key press costs up to the picture that is handed to the graphics card, in
/// a note of 100 KB. Also that no row is wider than the note, as they are cut by the widths of single characters.
/// `cargo test --release -p ft-ui typing_in_a_long_note -- --ignored --nocapture`
#[test]
#[ignore = "measures; needs the fonts of the desktop"]
fn typing_in_a_long_note() {
    use std::time::{Duration, Instant};

    let platform = gpui_platform_windows::WindowsPlatform::new(false).expect("the platform");
    let fonts = gpui::Platform::text_system(&platform);
    let words = "今天下午三点开会，讨论 FinalTools 的笔记功能。Remember to bring the AV notes, 1/2 fi ffl!\tTo Wa. ";
    let kilobytes = |line: &str, size: usize| line.repeat(size / line.len());
    let of_lines = |sign: &str| {
        format!(
            "{}end",
            format!("{sign}{words}{words}\n").repeat(100 * 1024 / (2 * words.len()))
        )
    };
    let notes = [
        ("lines", of_lines("")),
        ("to-dos", of_lines("[x] ")),
        ("headings", of_lines("# ")),
        ("short lines", "短 line\n".repeat(100 * 1024 / 9)),
        ("one line", kilobytes(words, 100 * 1024)),
        ("one line without blanks", kilobytes("a", 100 * 1024)),
        ("one line, 1 MB", kilobytes(words, 1000 * 1024)),
    ];
    let measure = |t: &mut Test, name: &str, act: &mut dyn FnMut(&mut Test)| {
        let mut times: Vec<Duration> = (0..30)
            .map(|_| {
                let began = Instant::now();
                act(t);
                began.elapsed()
            })
            .collect();
        times.sort();
        println!("  {name}: middle {:?}, longest {:?}", times[15], times[29]);
    };
    for (name, text) in notes {
        let dispatcher = gpui::TestDispatcher::new(0);
        let mut cx = TestAppContext::build_with_text_system(dispatcher, None, fonts.clone());
        let mut t = Test::new(&mut cx, &text, 1, 1.0);
        let window = t.window;
        let size = gpui::size(px(700.0), px(600.0));
        let began = Instant::now();
        window
            .update(&mut t.cx, |page, _, cx| {
                page.size = size;
                cx.notify();
            })
            .unwrap();
        t.cx.run_until_parked();
        let first = began.elapsed();
        println!("{name}: laid out in {first:?}");
        measure(&mut t, "typed at the beginning", &mut |t| t.typed("x"));
        measure(&mut t, "composed", &mut |t| t.compose("ni'hao"));
        t.commit("");
        measure(&mut t, "composed and committed", &mut |t| {
            t.compose("ni'hao");
            t.commit("你");
        });
        measure(&mut t, "Enter", &mut |t| t.keys("enter"));
        measure(&mut t, "Down", &mut |t| t.keys("down"));
        t.keys("ctrl-end");
        measure(&mut t, "typed at the end", &mut |t| t.typed("x"));
        measure(&mut t, "Up", &mut |t| t.keys("up"));
        let widest = t.input(|e, window, _| {
            let mut widest = 0f32;
            let mut next = Some(At { line: 0, row: 0 });
            while let Some(at) = next {
                let end = match e.layout.line(at.line).unwrap().what(at.row) {
                    // A blank at the end of a row may stand past it.
                    Row::Words { range, text, .. } => range.start + text.trim_end().len(),
                    Row::Picture(..) => 0,
                };
                widest = widest.max(f32::from(e.layout.x_of(at, end, window)));
                next = e.layout.down(at);
                if at.row > 2000 {
                    break;
                }
            }
            widest
        });
        println!("{name}: the widest row is {widest} of {}", 700.0 - 12.0);
        assert!(widest <= 700.0 - 6.0);
    }
}

/// REQ-1130: the first place found comes into sight and all are marked, until the note is changed.
#[gpui::test]
fn what_was_searched_for_is_marked(cx: &mut TestAppContext) {
    let text = format!("{}- 买牛奶和牛奶粉\n牛奶", "一\n".repeat(20));
    let mut t = Test::new(cx, &text, 8, 5.0);
    let found = |line, range| Found { line, range };
    let all = vec![found(20, 3..9), found(20, 12..18), found(21, 0..6)];
    t.put((0, 0));
    assert_eq!(t.down(), 0.0);
    t.input(|e, _, cx| e.mark(all.clone(), cx));
    assert!(t.down() > 0.0, "it was scrolled to");
    assert_eq!(t.caret(), (20, 9));

    let marks = |t: &mut Test| {
        t.input(|e, window, cx| {
            let theme = Theme::of(cx);
            let spec = e.layout.spec().unwrap().clone();
            let frame = e.paint_list(&spec, e.bounds.unwrap(), window, &theme);
            let quads = frame.quads.iter();
            quads.filter(|q| q.background == theme.hover.into()).count()
        })
    };
    // The second place is cut in two where its row ends, and the third is below what is in sight.
    assert_eq!(marks(&mut t), 3);

    // Looking around and an input method's text that is not committed leave them.
    t.keys("up down");
    assert!(marks(&mut t) >= 3);
    t.compose("ni");
    assert_eq!(marks(&mut t), 0, "not while the rows are other ones");
    t.compose("");
    assert!(marks(&mut t) >= 3);
    t.typed("x");
    assert_eq!(marks(&mut t), 0);
    t.keys("ctrl-z");
    assert_eq!(marks(&mut t), 0);

    // Another note has marks of its own.
    t.input(|e, _, cx| e.mark(all, cx));
    t.input(|e, _, cx| e.show_another(cx));
    assert_eq!(marks(&mut t), 0);
    // Nothing found does not move the caret.
    t.put((3, 0));
    t.input(|e, _, cx| e.mark(vec![], cx));
    assert_eq!(t.caret(), (3, 0));
}
