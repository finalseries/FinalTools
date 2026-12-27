//! The large view of one picture of a note (`specs/11-notes.md`, REQ-1120): first all of it, and after a press in its own size,
//! where it can be scrolled. `Esc` goes back to the note.

use ft_notes_core::note::Picture;
use gpui::{
    canvas, div, point, prelude::*, px, App, Bounds, ContentMask, Context, Entity, EventEmitter,
    FocusHandle, Focusable, KeyDownEvent, MouseButton, MouseDownEvent, Pixels, Point, ScrollEvent,
    SharedString, Size, Window,
};

use crate::album::{dots_in, in_units, make_next, Album, Dots, PictureLoader, Shown};
use crate::theme::Theme;

/// How far an arrow key or a line of the wheel goes.
const STEP: Pixels = px(60.0);

/// What the view tells whoever holds it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PictureViewEvent {
    /// Back to the note.
    Close,
}

pub struct PictureView {
    picture: Picture,
    loader: PictureLoader,
    /// Said when the copy is missing or damaged.
    missing: SharedString,
    focus: FocusHandle,
    album: Album,
    /// In its own size, and not all of it.
    own_size: bool,
    /// How far it is moved to the left and up.
    moved: Point<Pixels>,
    /// Where it was drawn last: the view, and the picture in it.
    view: Bounds<Pixels>,
    space: Bounds<Pixels>,
    scale: f32,
}

impl EventEmitter<PictureViewEvent> for PictureView {}

impl Focusable for PictureView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

/// All of a picture in a view of this size, never larger than it is.
fn whole(picture: &Picture, view: Size<Pixels>, scale: f32) -> Dots {
    let (width, height) = (picture.width.max(1), picture.height.max(1));
    let (across, down) = (dots_in(view.width, scale), dots_in(view.height, scale));
    if width <= across && height <= down {
        return gpui::size(width, height);
    }
    // In whole numbers: one pixel less is half of a very narrow picture.
    let part = |own: u32, of: u32, side: u32| {
        let (own, of, side) = (u64::from(own), u64::from(of), u64::from(side));
        ((own * of + side / 2) / side).max(1) as u32
    };
    match u64::from(width) * u64::from(down) > u64::from(height) * u64::from(across) {
        true => gpui::size(across, part(height, across, width)),
        false => gpui::size(part(width, down, height), down),
    }
}

/// Where one side of the picture begins: in the middle when there is room, and otherwise moved, but not past its end.
fn begin(view: Pixels, own: Pixels, moved: Pixels) -> Pixels {
    match view >= own {
        true => (view - own) / 2.0,
        false => -moved.clamp(px(0.0), own - view),
    }
}

impl PictureView {
    /// `missing` is what [`crate::note_editor::NoteTexts`] has.
    pub fn new(
        picture: Picture,
        loader: PictureLoader,
        missing: impl Into<SharedString>,
        cx: &mut Context<Self>,
    ) -> PictureView {
        PictureView {
            picture,
            loader,
            missing: missing.into(),
            focus: cx.focus_handle(),
            album: Album::default(),
            own_size: false,
            moved: Point::default(),
            view: Bounds::default(),
            space: Bounds::default(),
            scale: 1.0,
        }
    }

    pub fn set_missing(&mut self, missing: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.missing = missing.into();
        cx.notify();
    }

    fn dots(&self) -> Dots {
        match self.own_size {
            true => gpui::size(self.picture.width.max(1), self.picture.height.max(1)),
            false => whole(&self.picture, self.view.size, self.scale),
        }
    }

    /// Finds the picture's place in the view.
    fn lay_out(&mut self) {
        let own = in_units(self.dots(), self.scale);
        let left = begin(self.view.size.width, own.width, self.moved.x);
        let top = begin(self.view.size.height, own.height, self.moved.y);
        self.moved = point((-left).max(px(0.0)), (-top).max(px(0.0)));
        self.space = Bounds::new(self.view.origin + point(left, top), own);
    }

    /// The part of the picture that is at `at`: 0 to 1 across and down.
    fn part_at(&self, at: Point<Pixels>) -> (f32, f32) {
        // Before the first frame it has no size. A side can be less than one unit, where a unit is several pixels.
        let part = |from: Pixels, side: Pixels| if side > px(0.0) { from / side } else { 0.5 };
        let Bounds { origin, size } = self.space;
        let from = at - origin;
        (part(from.x, size.width), part(from.y, size.height))
    }

    /// Lays it out with this part at `at`, as far as there is something to scroll.
    fn lay_out_with(&mut self, (across, down): (f32, f32), at: Point<Pixels>) {
        let own = in_units(self.dots(), self.scale);
        self.moved = point(own.width * across, own.height * down) - (at - self.view.origin);
        self.lay_out();
    }

    /// From all of it to its own size, or back. What is under `at` stays there.
    fn switch(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        let part = self.part_at(at);
        self.own_size = !self.own_size;
        self.lay_out_with(part, at);
        cx.notify();
    }

    /// False when it cannot be moved that way.
    fn go(&mut self, by: Point<Pixels>, cx: &mut Context<Self>) -> bool {
        let before = self.moved;
        self.moved += by;
        self.lay_out();
        let went = self.moved != before;
        if went {
            cx.notify();
        }
        went
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        if event.keystroke.modifiers.modified() {
            return;
        }
        // Nothing is passed over in a small window either.
        let gpui::Size { width, height } = self.view.size;
        let (across, down) = (STEP.min(width), STEP.min(height));
        let page = (height - STEP).max(down);
        let end = in_units(self.dots(), self.scale).height;
        let by = match event.keystroke.key.as_str() {
            "escape" => {
                cx.emit(PictureViewEvent::Close);
                cx.stop_propagation();
                return;
            }
            "enter" | "space" => {
                // Held down it would go back and forth.
                if !event.is_held {
                    self.switch(self.view.center(), cx);
                }
                cx.stop_propagation();
                return;
            }
            "left" => point(-across, px(0.0)),
            "right" => point(across, px(0.0)),
            "up" => point(px(0.0), -down),
            "down" => point(px(0.0), down),
            "pageup" => point(px(0.0), -page),
            "pagedown" => point(px(0.0), page),
            "home" => point(px(0.0), -end),
            "end" => point(px(0.0), end),
            _ => return,
        };
        self.go(by, cx);
        cx.stop_propagation();
    }

    fn on_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&self.focus, cx);
        // A double click is one press more than the view was opened with, not back and forth.
        if event.click_count <= 1 {
            self.switch(event.position, cx);
        }
    }

    fn on_wheel(&mut self, event: &ScrollEvent, cx: &mut Context<Self>) {
        let by = event.delta.pixel_delta(STEP);
        if self.go(point(-by.x, -by.y), cx) {
            cx.stop_propagation();
        }
    }

    /// The view as an element that fills what is around it. What is behind the picture is the holder's to paint.
    pub fn element(view: &Entity<PictureView>, cx: &App) -> impl IntoElement {
        let on = || view.clone();
        let (key, press, wheel, laid, painted) = (on(), on(), on(), on(), on());
        div()
            .id("ft-note-picture")
            .key_context("FtNotePicture")
            .track_focus(&view.focus_handle(cx))
            .size_full()
            .on_key_down(move |event, _, cx| key.update(cx, |v, cx| v.on_key_down(event, cx)))
            .on_mouse_down(MouseButton::Left, move |event, window, cx| {
                press.update(cx, |v, cx| v.on_mouse_down(event, window, cx));
            })
            .on_scroll(move |event, _, cx| wheel.update(cx, |v, cx| v.on_wheel(event, cx)))
            .child(
                canvas(
                    move |bounds, window, cx| {
                        laid.update(cx, |v, cx| v.frame(bounds, window.scale_factor(), cx))
                    },
                    move |bounds, shown, window, cx| {
                        let view = painted.read(cx);
                        let (space, missing) = (view.space, view.missing.clone());
                        window.with_content_mask(
                            Some(ContentMask { bounds }),
                            |window| match shown {
                                Shown::Ready(sheet) => sheet.paint(space, window),
                                Shown::Missing => say(missing, bounds, window, cx),
                                Shown::Waiting => {}
                            },
                        );
                    },
                )
                .size_full(),
            )
    }

    fn frame(&mut self, bounds: Bounds<Pixels>, scale: f32, cx: &mut Context<Self>) -> Shown {
        let middle = self.part_at(self.view.center());
        let other = scale != self.scale;
        (self.view, self.scale) = (bounds, scale);
        if other {
            // On another screen a pixel is another part of a unit. What was in the middle stays there.
            self.lay_out_with(middle, bounds.center());
        } else {
            self.lay_out();
        }
        self.album.begin();
        let shown = self.album.show(&self.picture, self.dots());
        let loader = self.loader.clone();
        make_next(self, |v| &mut v.album, || loader, cx);
        shown
    }
}

/// REQ-1122.
fn say(text: SharedString, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
    let style = window.text_style();
    let size = style.font_size.to_pixels(window.rem_size());
    let run = gpui::TextRun {
        color: Theme::of(cx).secondary.into(),
        ..style.to_run(text.len())
    };
    let line = window.text_system().shape_line(text, size, &[run], None);
    let row = size * 1.7;
    let at = bounds.center() - point(line.width() / 2.0, row / 2.0);
    let _ = line.paint(at, row, gpui::TextAlign::Left, None, window, cx);
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::sync::Arc;

    use ft_notes_core::note::{Digest, Format};
    use gpui::{size, Modifiers, Render, ScrollDelta, TestAppContext, VisualTestContext};

    use super::*;

    struct Page(Entity<PictureView>);

    impl Render for Page {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let view = div().w(px(200.0)).h(px(100.0));
            div()
                .size_full()
                .child(view.child(PictureView::element(&self.0, cx)))
        }
    }

    fn picture(width: u32, height: u32) -> Picture {
        Picture {
            sha256: Digest([1; 32]),
            format: Format::Png,
            width,
            height,
        }
    }

    fn open(
        cx: &mut TestAppContext,
        picture: Picture,
        there: bool,
    ) -> (Entity<PictureView>, VisualTestContext) {
        cx.update(crate::theme::install);
        let loader: PictureLoader =
            Arc::new(move |p: &Picture| there.then(|| image::RgbaImage::new(p.width, p.height)));
        let window = cx.add_window(|window, cx| {
            let view = cx.new(|cx| PictureView::new(picture, loader, "missing", cx));
            window.focus(&view.focus_handle(cx), cx);
            Page(view)
        });
        cx.run_until_parked();
        let view = window.root(cx).unwrap().read_with(cx, |p, _| p.0.clone());
        (view, VisualTestContext::from_window(window.into(), cx))
    }

    /// Where the picture is: left, top, width and height in pixels of the screen.
    fn space(view: &Entity<PictureView>, cx: &mut VisualTestContext) -> [f32; 4] {
        cx.run_until_parked();
        view.read_with(cx, |v, _| {
            let Bounds { origin, size } = v.space;
            [origin.x, origin.y, size.width, size.height].map(|p| f32::from(p) * v.scale)
        })
    }

    #[test]
    fn all_of_a_picture_and_never_larger_than_it_is() {
        let fit = |width, height, scale| {
            let dots = whole(&picture(width, height), size(px(200.0), px(100.0)), scale);
            (dots.width, dots.height)
        };
        let long = whole(&picture(98, 6272), size(px(200.0), px(128.0)), 1.0);
        assert_eq!((long.width, long.height), (2, 128));
        // A view that is a whole number of pixels high at every scaling, and pictures that fill it exactly.
        for scale in [1.0, 1.25, 1.5, 1.75, 2.0, 2.25, 3.0] {
            for high in 1..2000 {
                let view = size(px(5000.0), px(high as f32 / scale));
                let square = whole(&picture(high * 2, high * 2), view, scale);
                assert_eq!((square.width, square.height), (high, high), "{scale}");
                let narrow = whole(&picture(high * 3, high * 49), view, scale);
                let across = f64::from(high) * 3.0 / 49.0;
                assert_eq!(narrow.height, high, "{scale}");
                assert!((f64::from(narrow.width) - across).abs() <= 0.5 || narrow.width == 1);
            }
        }
        assert_eq!(fit(50, 40, 1.0), (50, 40));
        assert_eq!(fit(400, 100, 1.0), (200, 50));
        assert_eq!(fit(400, 100, 2.0), (400, 100));
        assert_eq!(fit(100, 4000, 1.0), (3, 100));
        assert_eq!(fit(10, 40000, 1.0), (1, 100));
    }

    #[gpui::test]
    fn a_large_picture_is_seen_whole_and_in_its_own_size(cx: &mut TestAppContext) {
        let (view, mut cx) = open(cx, picture(1600, 1600), true);
        let scale = view.read_with(&cx, |v, _| v.scale);
        let (wide, high) = (200.0 * scale, 100.0 * scale);
        assert_eq!(
            space(&view, &mut cx),
            [(wide - high) / 2.0, 0.0, high, high]
        );
        // The point that was pressed stays under the pointer.
        let at = point(px(100.0), px(25.0));
        cx.simulate_click(at, Modifiers::none());
        let own = [wide / 2.0 - 800.0, high / 4.0 - 400.0, 1600.0, 1600.0];
        assert_eq!(space(&view, &mut cx), own);
        cx.simulate_keystrokes("home left");
        let left = own[0] + 60.0 * scale;
        assert_eq!(space(&view, &mut cx)[..2], [left, 0.0]);
        cx.simulate_keystrokes("end");
        assert_eq!(space(&view, &mut cx)[1], high - 1600.0);
        cx.simulate_event(ScrollEvent {
            position: at,
            delta: ScrollDelta::Pixels(point(px(0.0), px(30.0))),
            ..Default::default()
        });
        assert_eq!(space(&view, &mut cx)[1], high - 1600.0 + 30.0 * scale);
        cx.simulate_keystrokes("space");
        assert_eq!(space(&view, &mut cx)[2], high);
        // It was made for both.
        view.read_with(&cx, |v, _| assert!(!v.album.is_missing(&v.picture)));
    }

    /// All of it is then half a unit wide, where a unit is two pixels of the screen.
    #[gpui::test]
    fn a_very_long_picture_opens_in_its_middle(cx: &mut TestAppContext) {
        let (view, mut cx) = open(cx, picture(1000, 200_000), false);
        view.update(&mut cx, |v, cx| {
            (v.scale, v.view.size) = (2.0, size(px(200.0), px(100.0)));
            v.lay_out();
            assert_eq!(v.space.size.width, px(0.5));
            v.switch(v.view.center(), cx);
            assert_eq!(v.space.center(), v.view.center());
        });
    }

    #[gpui::test]
    fn the_same_part_is_seen_on_a_screen_with_another_scaling(cx: &mut TestAppContext) {
        let (view, mut cx) = open(cx, picture(1600, 1600), false);
        view.update(&mut cx, |v, cx| {
            let bounds = Bounds::new(Point::default(), size(px(200.0), px(100.0)));
            v.frame(bounds, 1.0, cx);
            v.switch(bounds.center(), cx);
            assert_eq!(v.moved, point(px(700.0), px(750.0)));
            v.go(point(px(100.0), px(-250.0)), cx);
            for (scale, x, y) in [
                (2.0, 350.0, 225.0),
                (1.0, 800.0, 500.0),
                (1.0, 800.0, 500.0),
            ] {
                v.frame(bounds, scale, cx);
                assert_eq!(v.moved, point(px(x), px(y)));
            }
        });
    }

    #[gpui::test]
    fn a_key_never_moves_past_what_is_in_sight(cx: &mut TestAppContext) {
        let (view, mut cx) = open(cx, picture(4000, 4000), false);
        view.update(&mut cx, |v, cx| {
            v.own_size = true;
            for (side, step, page) in [
                (40.0, 40.0, 40.0),
                (100.0, 60.0, 60.0),
                (300.0, 60.0, 240.0),
            ] {
                (v.scale, v.view.size) = (1.0, size(px(side), px(side)));
                for (key, x, y) in [
                    ("right", step, 0.0),
                    ("left", -step, 0.0),
                    ("down", 0.0, step),
                    ("up", 0.0, -step),
                    ("pagedown", 0.0, page),
                    ("pageup", 0.0, -page),
                ] {
                    v.moved = point(px(1000.0), px(1000.0));
                    v.lay_out();
                    let event = KeyDownEvent {
                        keystroke: gpui::Keystroke::parse(key).unwrap(),
                        is_held: false,
                        prefer_character_input: false,
                    };
                    v.on_key_down(&event, cx);
                    assert_eq!(v.moved, point(px(1000.0 + x), px(1000.0 + y)), "{key}");
                }
            }
        });
    }

    #[gpui::test]
    fn a_key_that_is_held_switches_once(cx: &mut TestAppContext) {
        let (view, mut cx) = open(cx, picture(4000, 4000), false);
        view.update(&mut cx, |v, cx| {
            for key in ["enter", "space"] {
                let before = v.own_size;
                for is_held in [false, true, true] {
                    let event = KeyDownEvent {
                        keystroke: gpui::Keystroke::parse(key).unwrap(),
                        is_held,
                        prefer_character_input: false,
                    };
                    v.on_key_down(&event, cx);
                    assert_ne!(v.own_size, before);
                }
            }
        });
    }

    #[gpui::test]
    fn a_small_picture_stays_in_the_middle_and_esc_closes(cx: &mut TestAppContext) {
        let (view, mut cx) = open(cx, picture(20, 10), false);
        let before = space(&view, &mut cx);
        assert_eq!(before[2..], [20.0, 10.0]);
        cx.simulate_keystrokes("enter down pagedown");
        assert_eq!(space(&view, &mut cx), before);
        view.read_with(&cx, |v, _| assert!(v.album.is_missing(&v.picture)));
        let told = Rc::new(RefCell::new(0));
        let heard = told.clone();
        cx.update(|_, cx| {
            cx.subscribe(&view, move |_, _: &PictureViewEvent, _| {
                *heard.borrow_mut() += 1
            })
            .detach();
        });
        cx.simulate_keystrokes("escape");
        assert_eq!(*told.borrow(), 1);
    }
}
