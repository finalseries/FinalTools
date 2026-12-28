//! A line of the words that is longer than its place: it goes along while it is sung, so that all of it is seen. When each
//! word is sung is not known, only when the line begins and when the next one does.

use std::time::Instant;

use gpui::{canvas, point, prelude::*, px, ContentMask, Hsla, Pixels, SharedString, TextAlign, TextRun, Window};

/// The parts of the time it is sung in at which it sets off, and at which its end is there.
const STARTS: f32 = 0.2;
const ENDS: f32 = 0.8;
/// The most time it is sung in, in milliseconds for each em of it: a long rest may follow it.
const EM: f32 = 250.;
/// How far from an edge that has more behind it the letters begin to fade.
const FADE: f32 = 22.;
/// By how many milliseconds the plug-in may correct its clock without the line jumping.
const SLACK: f32 = 600.;

/// How long the line has been there, and how long it stays, in milliseconds.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Glide {
    gone: f32,
    lasts: f32,
    moves: bool,
    /// Windows shows no animations: first its beginning is there, then its end.
    still: bool,
}

impl Glide {
    /// Of a line that was sung.
    pub const SUNG: Glide = Glide { gone: 1., lasts: 1., moves: false, still: false };

    /// The part of the way that a line of so many ems has gone.
    fn part(self, ems: f32) -> f32 {
        let lasts = self.lasts.min(ems * EM).max(1.);
        let part = ((self.gone / lasts - STARTS) / (ENDS - STARTS)).clamp(0., 1.);
        if self.still {
            part.round()
        } else {
            part
        }
    }
}

/// Follows the line that is due. It goes by its own clock, as the plug-in's is put right now and then.
#[derive(Default)]
pub(super) struct Follows {
    from: u32,
    pub gone: f32,
    seen: Option<Instant>,
    /// It went on since then.
    moves: bool,
}

impl Follows {
    /// The line is there from `from` until `to`, and it is `at`.
    pub fn glide(&mut self, (from, to): (u32, u32), at: u32, moves: bool, still: bool, now: Instant) -> Glide {
        let told = at.saturating_sub(from) as f32;
        let since = self.seen.filter(|_| self.moves).map_or(0., |then| now.saturating_duration_since(then).as_secs_f32() * 1_000.);
        let gone = self.gone + since;
        self.gone = if self.seen.is_some() && self.from == from && (gone - told).abs() < SLACK { gone } else { told };
        (self.from, self.seen, self.moves) = (from, Some(now), moves);
        Glide { gone: self.gone, lasts: to.saturating_sub(from) as f32, moves, still }
    }
}

/// How much of a letter is seen whose middle is at `x` of a place `room` wide, with `before` and `after` of the line hidden.
fn seen(x: f32, room: f32, before: f32, after: f32) -> f32 {
    let edge = |from: f32, hidden: f32| 1. - (1. - (from / FADE).clamp(0., 1.)) * (hidden / FADE).clamp(0., 1.);
    edge(x, before) * edge(room - x, after)
}

/// The line in the font around it, as wide and high as its parent.
pub(crate) fn glides(text: SharedString, glide: Glide) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |b, _, window, cx| {
            let style = window.text_style();
            let font = style.font_size.to_pixels(window.rem_size());
            let run = style.to_run(text.len());
            let shape = |runs: &[TextRun], window: &Window| window.text_system().shape_line(text.clone(), font, runs, None);
            let mut line = shape(std::slice::from_ref(&run), window);
            let (wide, room) = (f32::from(line.width()), f32::from(b.size.width));
            let over = wide - room;
            let mut gone = 0.;
            if over > 0.5 {
                let part = glide.part(wide / f32::from(font));
                gone = over * part;
                if glide.moves && part < 1. {
                    window.request_animation_frame();
                }
                let mut runs: Vec<TextRun> = Vec::new();
                for (i, c) in text.char_indices() {
                    let end = i + c.len_utf8();
                    let middle = f32::from(line.x_for_index(i) + line.x_for_index(end)) / 2.;
                    let color: Hsla = run.color.opacity(seen(middle - gone, room, gone, over - gone));
                    match runs.last_mut().filter(|r| r.color == color) {
                        Some(same) => same.len += c.len_utf8(),
                        None => runs.push(TextRun { len: c.len_utf8(), color, ..run.clone() }),
                    }
                }
                line = shape(&runs, window);
            }
            window.with_content_mask(Some(ContentMask { bounds: b }), |window| {
                let at = point(b.left() - px(gone), b.top());
                let _ = line.paint(at, b.size.height, TextAlign::Left, None::<Pixels>, window, cx);
            });
        },
    )
    .size_full()
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn a_line_goes_along_while_it_is_sung() {
        let part = |gone, lasts, still| Glide { gone, lasts, moves: true, still }.part(20.);
        assert_eq!([0., 800., 2_000., 3_200., 4_000.].map(|gone| part(gone, 4_000., false)), [0., 0., 0.5, 1., 1.]);
        assert_eq!([1_900., 2_100.].map(|gone| part(gone, 4_000., true)), [0., 1.]);
        // A rest of half a minute follows it: 20 ems are sung in 5 seconds.
        assert_eq!(part(4_000., 30_000., false), 1.);
        assert_eq!((Glide::SUNG.part(20.), part(0., 0., false)), (1., 0.));
    }

    #[test]
    fn it_does_not_jump_with_the_clock_but_follows_a_seek() {
        let start = Instant::now();
        let mut follows = Follows::default();
        let mut gone = |line, at, moves, ms| follows.glide(line, at, moves, false, start + Duration::from_millis(ms)).gone.round();
        let line = (1_000, 5_000);
        assert_eq!(gone(line, 1_000, true, 0), 0.);
        assert_eq!(gone(line, 1_700, true, 1_000), 1_000., "the plug-in is a little behind");
        assert_eq!(gone(line, 2_300, false, 1_500), 1_500., "a pause");
        assert_eq!(gone(line, 2_300, true, 9_000), 1_500., "it was not sung meanwhile");
        assert_eq!(gone(line, 4_000, true, 9_100), 3_000., "a seek");
        assert_eq!(gone((5_000, 9_000), 5_020, true, 10_100), 20., "the next line");
    }

    #[test]
    fn letters_fade_only_where_more_is_hidden() {
        assert_eq!([seen(1., 100., 0., 50.), seen(99., 100., 50., 0.), seen(50., 100., 50., 50.)], [1.; 3]);
        assert!(seen(3., 100., 50., 0.) < 0.2 && seen(97., 100., 0., 50.) < 0.2);
        assert_eq!([seen(-5., 100., 50., 0.), seen(105., 100., 0., 50.)], [0.; 2]);
    }
}
