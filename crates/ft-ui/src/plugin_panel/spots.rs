//! The places on a picture that can be pressed ([`ui::Spot`]). They lie on the picture as it is drawn, not on the room it
//! has: a picture scaled down to fit takes them with it. The pointer over one is a hand and a tint, the keyboard on one is a
//! frame in the accent, which goes when the pointer is used: a spot can be most of a picture, and pressed to watch it. A press is taken where it is let go, on the spot it began on, as on a button.

use std::rc::Rc;

use ft_plugin_core::ui::{self, Spot};
use gpui::{canvas, div, hsla, point, prelude::*, px, quad, size, AnyElement, BorderStyle, Bounds, Context, CursorStyle, DevicePixels, DispatchPhase, HitboxBehavior, Hsla, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ObjectFit, PathBuilder, Pixels, Point, Size, Window};

use super::{tile_of, Look, Panel, PanelEvent};
use crate::glass;
use crate::input_window::{InputEvent, InputHost, InputWindow};

/// How much grey lies over the spot under the pointer. Grey, since a picture's colours need not be the theme's: it is seen
/// on a dark picture and on a light one.
const TINT: f32 = 0.14;
/// The frame's line.
const FRAME: Pixels = px(2.0);

/// A spot as it is drawn.
struct Place {
    spot: String,
    /// What it is recorded, focused and pressed under.
    key: String,
    bounds: Bounds<Pixels>,
    round: bool,
}

impl Place {
    fn on(of: &str, spot: &Spot, picture: Bounds<Pixels>) -> Place {
        let origin = point(picture.origin.x + picture.size.width * spot.x, picture.origin.y + picture.size.height * spot.y);
        let bounds = Bounds { origin, size: size(picture.size.width * spot.width, picture.size.height * spot.height) };
        Place { spot: spot.id.clone(), key: tile_of(of, &spot.id), bounds, round: spot.round }
    }

    fn holds(&self, at: Point<Pixels>) -> bool {
        let (middle, half) = (self.bounds.center(), self.bounds.size / 2.0);
        // In parts of the way from the middle to a side.
        let (x, y) = ((at.x - middle.x) / half.width, (at.y - middle.y) / half.height);
        if self.round { x.hypot(y) <= 1.0 } else { x.abs() <= 1.0 && y.abs() <= 1.0 }
    }

    /// How thick the frame is: thinner than [`FRAME`] on a spot that has no room for two such lines, so that it is always seen.
    fn line(&self) -> Pixels {
        FRAME.min(self.bounds.size.width.min(self.bounds.size.height) / 2.0)
    }

    /// The tint and the frame, over what [`Place::holds`] says is the spot.
    fn paint(&self, tint: Hsla, frame: Hsla, window: &mut Window) {
        if !self.round {
            let radius = (self.bounds.size.width.min(self.bounds.size.height) / 2.0).min(px(glass::ROW_RADIUS));
            window.paint_quad(quad(self.bounds, radius, tint, FRAME, frame, BorderStyle::Solid));
            return;
        }
        let line = self.line();
        for (mut path, inside, colour) in [(PathBuilder::fill(), px(0.0), tint), (PathBuilder::stroke(line), line / 2.0, frame)] {
            let bounds = self.bounds.inset(inside);
            let (middle, half) = (bounds.center(), point(bounds.size.width / 2.0, bounds.size.height / 2.0));
            if colour.a == 0.0 {
                continue;
            }
            let (left, right) = (point(bounds.left(), middle.y), point(bounds.right(), middle.y));
            path.move_to(left);
            path.arc_to(half, px(0.0), false, true, right);
            path.arc_to(half, px(0.0), false, true, left);
            path.close();
            if let Ok(path) = path.build() {
                window.paint_path(path, colour);
            }
        }
    }
}

/// The spot at a place. Where two lie over each other it is the later one.
fn at(places: &[Place], position: Point<Pixels>) -> Option<&Place> {
    places.iter().rev().find(|p| p.holds(position))
}

impl Panel {
    /// The spots of picture `id`, over all the room it has. `pixels` is the picture's own size, none while it is not there: then
    /// nobody knows where its spots are, and there are none to press.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn spots(&self, id: &str, spots: &[Spot], pixels: Option<Size<DevicePixels>>, host: &Rc<dyn InputHost>, look: &Look, window: &Window, cx: &mut Context<InputWindow>) -> Vec<AnyElement> {
        // The focus is an element's. These have no size, so that no press goes to them.
        let handles = spots.iter().filter_map(|s| self.handles.get(&tile_of(id, &s.id)));
        let mut all: Vec<AnyElement> = handles.clone().map(|h| div().absolute().size_0().track_focus(h).into_any_element()).collect();
        let focused = window.last_input_was_keyboard().then(|| spots.iter().map(|s| tile_of(id, &s.id)).find(|key| self.handles.get(key).is_some_and(|h| h.is_focused(window)))).flatten();
        let (id, owner, spots, drawn) = (id.to_string(), id.to_string(), spots.to_vec(), self.drawn.clone());
        let (view, host, accent) = (cx.entity(), host.clone(), look.accent);
        let over = canvas(
            move |room, window, _| {
                let picture = pixels.map(|pixels| ObjectFit::ScaleDown.get_bounds(room, pixels));
                let places: Rc<[Place]> = picture.iter().flat_map(|picture| spots.iter().map(|s| Place::on(&id, s, *picture))).collect();
                let mut drawn = drawn.borrow_mut();
                for spot in spots.iter().filter(|_| picture.is_none()) {
                    drawn.remove(&tile_of(&id, &spot.id));
                }
                drawn.extend(places.iter().map(|p| (p.key.clone(), p.bounds)));
                (places, window.insert_hitbox(room, HitboxBehavior::Normal))
            },
            move |_, (places, hitbox), window, _| {
                let hovered = hitbox.is_hovered(window).then(|| at(&places, window.mouse_position())).flatten().map(|p| p.key.clone());
                for place in places.iter() {
                    let (over, framed) = (hovered.as_ref() == Some(&place.key), focused.as_ref() == Some(&place.key));
                    if over || framed {
                        let (clear, tint) = (gpui::transparent_black(), hsla(0.0, 0.0, 0.5, TINT));
                        place.paint(if over { tint } else { clear }, if framed { accent } else { clear }, window);
                    }
                }
                if hovered.is_some() {
                    window.set_cursor_style(CursorStyle::PointingHand, &hitbox);
                }
                let (all, over, of) = (places.clone(), hitbox.clone(), view.clone());
                window.on_mouse_event(move |e: &MouseMoveEvent, phase, window, cx| {
                    if phase == DispatchPhase::Bubble {
                        let now = over.is_hovered(window).then(|| at(&all, e.position)).flatten().map(|p| &p.key);
                        if now != hovered.as_ref() {
                            of.update(cx, |_, cx| cx.notify());
                        }
                    }
                });
                let (all, over, of) = (places.clone(), hitbox.clone(), view.clone());
                window.on_mouse_event(move |e: &MouseDownEvent, phase, window, cx| {
                    if phase != DispatchPhase::Bubble || e.button != MouseButton::Left {
                        return;
                    }
                    let place = over.is_hovered(window).then(|| at(&all, e.position)).flatten();
                    of.update(cx, |this, cx| match place {
                        Some(place) => {
                            this.panel.pressed = Some(place.key.clone());
                            this.panel.focus(&place.key, window, cx);
                            window.prevent_default();
                            cx.notify();
                        }
                        // The release of the press before it went elsewhere.
                        None => this.panel.pressed = this.panel.pressed.take().filter(|key| all.iter().all(|p| p.key != *key)),
                    });
                });
                window.on_mouse_event(move |e: &MouseUpEvent, phase, window, cx| {
                    if phase != DispatchPhase::Bubble || e.button != MouseButton::Left {
                        return;
                    }
                    let held = view.update(cx, |this, _| this.panel.pressed.take_if(|key| places.iter().any(|p| p.key == *key)));
                    let place = hitbox.is_hovered(window).then(|| at(&places, e.position)).flatten();
                    if let Some(place) = place.filter(|p| held.as_ref() == Some(&p.key)) {
                        host.event(InputEvent::Panel(PanelEvent::Component(ui::Event::SpotClicked { id: owner.clone(), spot: place.spot.clone() })));
                    }
                });
            },
        );
        all.push(over.absolute().top_0().left_0().size_full().into_any_element());
        all
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_round_spot_has_no_corners_and_the_later_of_two_is_on_top() {
        let picture = Bounds { origin: point(px(100.0), px(50.0)), size: size(px(200.0), px(100.0)) };
        let spot = |id: &str, x, y, width, height, round| Place::on("p", &Spot { id: id.into(), x, y, width, height, round }, picture);
        let places = [spot("dial", 0.25, 0.0, 0.5, 1.0, true), spot("box", 0.0, 0.0, 0.25, 0.5, false), spot("top", 0.4, 0.4, 0.2, 0.2, false)];
        let hit = |x: f32, y: f32| at(&places, point(px(x), px(y))).map(|p| p.spot.as_str());
        assert_eq!(places[0].bounds, Bounds { origin: point(px(150.0), px(50.0)), size: size(px(100.0), px(100.0)) });
        assert_eq!([hit(152.0, 100.0), hit(200.0, 52.0), hit(156.0, 56.0)], [Some("dial"), Some("dial"), None]);
        assert_eq!([hit(101.0, 51.0), hit(149.0, 99.0), hit(101.0, 101.0)], [Some("box"), Some("box"), None]);
        // The frame of a thin one is drawn within it, and has a size.
        for (width, line) in [(0.5, 2.0), (0.015, 1.5), (0.01, 1.0), (0.001, 0.1)] {
            let thin = spot("thin", 0.0, 0.0, width, 1.0, true);
            assert!((thin.line() - px(line)).abs() < px(0.001) && thin.bounds.inset(thin.line() / 2.0).size.width > px(0.0), "{width}");
        }
        assert_eq!([hit(200.0, 100.0), hit(200.0, 80.0), hit(99.0, 60.0)], [Some("top"), Some("dial"), None]);
    }
}
