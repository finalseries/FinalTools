//! A line of the words that is longer than its place: it goes along while it is sung, so that all of it is seen. When each
//! word is sung is not known, only when the line begins and when the next one does.

use std::time::{Duration, Instant};

use gpui::{canvas, point, Bounds, prelude::*, px, ContentMask, Hsla, LineLayout, Pixels, SharedString, TextAlign, TextRun, Window};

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
    /// Windows shows no animations: it goes by pieces, one after another.
    still: bool,
    sung: Option<Sung>,
}

/// How many letters of a line are sung, where that is known.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Sung {
    letters: f32,
    /// As many as have the colour: the same, or without animations all of the word that is sung.
    lit: f32,
    /// As many as will be.
    all: f32,
    /// None is meanwhile, for so many milliseconds.
    rests: Option<f32>,
}

/// What is sung after `gone` milliseconds, evenly from mark to mark.
fn sung(marks: &[(u32, u16)], gone: f32, still: bool) -> Option<Sung> {
    let last = marks.last()?;
    let next = marks.partition_point(|m| m.0 as f32 <= gone);
    let (from, to) = match (next.checked_sub(1).map(|n| marks[n]), marks.get(next)) {
        (_, None) => (*last, last),
        (None, Some(first)) => ((0, 0), &(first.0, 0)),
        (Some(from), Some(to)) => (from, to),
    };
    let part = (gone - from.0 as f32) / to.0.saturating_sub(from.0).max(1) as f32;
    let letters = f32::from(from.1) + f32::from(to.1 - from.1) * part;
    let lit = if still { to.1.into() } else { letters };
    let rests = marks.get(next).filter(|to| to.1 == from.1).map(|to| to.0 as f32 - gone);
    Some(Sung { letters, lit, all: last.1.into(), rests })
}

impl Glide {
    /// Of a line that goes, as another has come: it stays where it was.
    pub fn stopped(self) -> Glide {
        Glide { moves: false, ..self }
    }

    /// With what is known of when its words are sung.
    pub fn with(self, marks: &[(u32, u16)]) -> Glide {
        Glide { sung: sung(marks, self.gone, self.still), ..self }
    }

    /// Whether the next frame is another one, for a line that has `more` to go. While nothing is sung it stays as it is, and is
    /// drawn again with the next word ([`Glide::wakes`]). Marks may also follow at which nothing more is sung.
    fn goes_on(&self, more: bool) -> bool {
        self.moves
            && self.sung.map_or(more, |s| {
                let sings = s.rests.is_none() && s.letters < s.all;
                // Without animations a word has its colour at once, and only the piece that is seen changes meanwhile.
                sings && (!self.still || more)
            })
    }

    /// When another word begins: until then it may not be drawn at all.
    pub fn wakes(&self, marks: &[(u32, u16)]) -> Option<Duration> {
        let next = marks.get(marks.partition_point(|m| m.0 as f32 <= self.gone)).filter(|_| self.moves)?;
        Some(Duration::from_millis((next.0 as f32 - self.gone).ceil() as u64))
    }

    /// How far a line of so many ems, `over` wider than its place of `room`, has gone. What is sung is in the middle of it, where
    /// that is known (`till`).
    fn shift(self, ems: f32, over: f32, room: f32, till: Option<f32>) -> f32 {
        // What fades at one edge is clear in the next piece.
        let step = (room - 2. * FADE).max(room / 2.).max(1.);
        if let Some(till) = till {
            let to = if self.still { (till / step).floor() * step } else { till - room / 2. };
            return to.clamp(0., over);
        }
        let part = self.gone / self.lasts.min(ems * EM).max(1.);
        if self.still {
            let pieces = 1. + (over / step).ceil();
            return ((part * pieces).floor() * step).clamp(0., over);
        }
        over * ((part - STARTS) / (ENDS - STARTS)).clamp(0., 1.)
    }
}

/// Follows the line that is due. It goes by its own clock, as the plug-in's is put right now and then.
#[derive(Default)]
pub(super) struct Follows {
    from: u32,
    pub gone: f32,
    /// How long it was there by the plug-in's clock.
    told: f32,
    seen: Option<Instant>,
    /// It went on since then.
    moves: bool,
}

impl Follows {
    /// The line is there from `from` until `to`, and it is `at`, where the person may hold it.
    pub fn glide(&mut self, (from, to): (u32, u32), at: u32, held: bool, moves: bool, still: bool, now: Instant) -> Glide {
        let told = at.saturating_sub(from) as f32;
        let since = self.seen.filter(|_| self.moves).map_or(0., |then| now.saturating_duration_since(then).as_secs_f32() * 1_000.);
        let gone = self.gone + since;
        // With a pause it stays where it is, and what comes after that is a seek.
        let sought = held || !moves && !self.moves && told != self.told;
        let goes_on = self.seen.is_some() && self.from == from && !sought && (gone - told).abs() < SLACK;
        self.gone = if goes_on { gone } else { told };
        (self.from, self.told, self.seen, self.moves) = (from, told, Some(now), moves);
        Glide { gone: self.gone, lasts: to.saturating_sub(from) as f32, moves, still, sung: None }
    }
}

/// How much of a letter is seen whose middle is at `x` of a place `room` wide, with `before` and `after` of the line hidden.
fn seen(x: f32, room: f32, before: f32, after: f32) -> f32 {
    let edge = |from: f32, hidden: f32| 1. - (1. - (from / FADE).clamp(0., 1.)) * (hidden / FADE).clamp(0., 1.);
    edge(x, before) * edge(room - x, after)
}

/// Written from right to left: Hebrew, Arabic and what is written like it, but not the numbers in that.
fn from_right(c: char) -> bool {
    let number = matches!(c, '\u{600}'..='\u{605}' | '\u{660}'..='\u{669}' | '\u{66b}' | '\u{66c}' | '\u{6dd}' | '\u{6f0}'..='\u{6f9}' | '\u{890}' | '\u{891}' | '\u{8e2}' | '\u{10d30}'..='\u{10d39}' | '\u{10e60}'..='\u{10e7e}');
    !number && matches!(c, '\u{590}'..='\u{8ff}' | '\u{fb1d}'..='\u{fdff}' | '\u{fe70}'..='\u{feff}' | '\u{10800}'..='\u{10fff}' | '\u{1e800}'..='\u{1efff}')
}

/// Whether a line is read from its right end: its first letter says so, whatever numbers and signs are before it.
fn begins_right(text: &str) -> bool {
    text.chars().find(|c| from_right(*c) || c.is_alphabetic()).is_some_and(from_right)
}

/// Some letters that are drawn as one, and where that is.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Drawn {
    letters: (f32, f32),
    x: (f32, f32),
    from_right: bool,
}

impl Drawn {
    /// How much of it is sung with so many letters of the line.
    fn part(&self, letters: f32) -> f32 {
        ((letters - self.letters.0) / (self.letters.1 - self.letters.0).max(1.)).clamp(0., 1.)
    }

    /// Where what is sung of it ends.
    fn edge(&self, letters: f32) -> f32 {
        let part = (self.x.1 - self.x.0) * self.part(letters);
        if self.from_right { self.x.1 - part } else { self.x.0 + part }
    }
}

/// All of a line from left to right, of glyphs that are each at a byte of `text` and an `x`.
fn drawn(text: &str, glyphs: &[(usize, f32)], wide: f32) -> Vec<Drawn> {
    let mut begins: Vec<usize> = glyphs.iter().map(|g| g.0).collect();
    begins.sort_unstable();
    begins.dedup();
    // Of each byte at which one begins, how many letters are before it.
    let begin = |(n, (at, _)): (usize, (usize, char))| begins.binary_search(&at).is_ok().then_some(n as f32);
    let counts: Vec<f32> = text.char_indices().enumerate().filter_map(begin).collect();
    let all = text.chars().count() as f32;
    let one = |(n, (at, x)): (usize, &(usize, f32))| {
        let k = begins.binary_search(at).ok()?;
        let letters = (*counts.get(k)?, counts.get(k + 1).copied().unwrap_or(all));
        let from_right = text.get(*at..)?.chars().next().is_some_and(from_right);
        Some(Drawn { letters, x: (*x, glyphs.get(n + 1).map_or(wide, |g| g.1)), from_right })
    };
    glyphs.iter().enumerate().filter_map(one).collect()
}

/// Where so many letters of a line end.
fn end_of(all: &[Drawn], letters: f32) -> f32 {
    let own = |d: &&Drawn| d.letters.0 <= letters && letters < d.letters.1;
    let last = || all.iter().max_by(|a, b| a.letters.1.total_cmp(&b.letters.1));
    all.iter().find(own).or_else(last).map_or(0., |d| d.edge(letters))
}

/// The line from left to right in as few parts as it takes, each with whether it is sung.
fn halves(all: &[Drawn], letters: f32) -> Vec<(f32, f32, bool)> {
    let mut parts: Vec<(f32, f32, bool)> = Vec::new();
    for d in all {
        let edge = d.edge(letters);
        for (from, to, lit) in [(d.x.0, edge, !d.from_right), (edge, d.x.1, d.from_right)] {
            if to <= from {
                continue;
            }
            match parts.last_mut().filter(|p| p.2 == lit) {
                Some(same) => same.1 = to,
                None => parts.push((from, to, lit)),
            }
        }
    }
    parts
}

fn glyphs(line: &LineLayout) -> Vec<(usize, f32)> {
    line.runs.iter().flat_map(|run| run.glyphs.iter()).map(|g| (g.index, g.position.x.into())).collect()
}

/// The line in the font around it, as wide and high as its parent. What of it is not sung yet has the colour `rest`.
pub(crate) fn glides(text: SharedString, glide: Glide, rest: Hsla) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |b, _, window, cx| {
            let style = window.text_style();
            let font = style.font_size.to_pixels(window.rem_size());
            let run = style.to_run(text.len());
            let shape = |runs: &[TextRun], window: &Window| window.text_system().shape_line(text.clone(), font, runs, None);
            let line = shape(std::slice::from_ref(&run), window);
            let (wide, room) = (f32::from(line.width()), f32::from(b.size.width));
            let over = wide - room;
            let mixed = text.chars().any(from_right);
            let all = glide.sung.map_or_else(Vec::new, |_| drawn(&text, &glyphs(&line), wide));
            let till = glide.sung.map(|s| end_of(&all, s.letters));
            let long = over > 0.5;
            let shift = |till| if long { glide.shift(wide / f32::from(font), over, room, till) } else { 0. };
            let mut gone = shift(till);
            let more = long && gone != glide.sung.map_or(over, |s| shift(Some(end_of(&all, s.all))));
            if glide.goes_on(more) {
                window.request_animation_frame();
            }
            if till.is_none() && long && begins_right(&text) {
                gone = over - gone;
            }
            let coloured = |full: Hsla, window: &Window| {
                if !long && full == run.color {
                    return line.clone();
                }
                // The colours of a line go with its letters from left to right.
                if !long || mixed {
                    return shape(&[TextRun { color: full, ..run.clone() }], window);
                }
                let mut runs: Vec<TextRun> = Vec::new();
                for (i, c) in text.char_indices() {
                    let end = i + c.len_utf8();
                    let middle = f32::from(line.x_for_index(i) + line.x_for_index(end)) / 2.;
                    let color = full.opacity(seen(middle - gone, room, gone, over - gone));
                    match runs.last_mut().filter(|r| r.color == color) {
                        Some(same) => same.len += c.len_utf8(),
                        None => runs.push(TextRun { len: c.len_utf8(), color, ..run.clone() }),
                    }
                }
                shape(&runs, window)
            };
            let at = point(b.left() - px(gone), b.top());
            let parts = glide.sung.map_or_else(|| vec![(0., wide, true)], |s| halves(&all, s.lit));
            let (first, last) = (0, parts.len().saturating_sub(1));
            let mut lines = [None, None];
            for (n, (from, to, lit)) in parts.into_iter().enumerate() {
                // Letters lean over what is theirs, and at the ends nothing is beside them.
                let from = if n == first { b.left() } else { (at.x + px(from)).clamp(b.left(), b.right()) };
                let to = if n == last { b.right() } else { (at.x + px(to)).clamp(b.left(), b.right()) };
                if to > from {
                    let bounds = Bounds::from_corners(point(from, b.top()), point(to, b.bottom()));
                    let line = lines[usize::from(lit)].get_or_insert_with(|| coloured(if lit { run.color } else { rest }, window));
                    window.with_content_mask(Some(ContentMask { bounds }), |window| {
                        let _ = line.paint(at, b.size.height, TextAlign::Left, None::<Pixels>, window, cx);
                    });
                }
            }
        },
    )
    .size_full()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_goes_along_while_it_is_sung() {
        let shift = |gone, lasts| Glide { gone, lasts, moves: true, still: false, sung: None }.shift(20., 100., 200., None);
        assert_eq!([0., 800., 2_000., 3_200., 4_000.].map(|gone| shift(gone, 4_000.)), [0., 0., 50., 100., 100.]);
        // A rest of half a minute follows it: 20 ems are sung in 5 seconds.
        assert_eq!((shift(4_000., 30_000.), shift(0., 0.)), (100., 0.));
    }

    /// Of 900 in a place of 300 the middle is seen too.
    #[test]
    fn without_animations_it_goes_by_pieces_that_leave_nothing_out() {
        let mut at: Vec<f32> = (0..=100).map(|k| Glide { gone: k as f32 * 40., lasts: 4_000., moves: true, still: true, sung: None }.shift(60., 600., 300., None)).collect();
        at.dedup();
        assert!(at.len() == 4 && at[0] == 0. && at[3] == 600., "{at:?}");
        assert!(at.windows(2).all(|w| w[1] > w[0] && w[1] - w[0] <= 300. - 2. * FADE), "{at:?}");
    }

    #[test]
    fn it_does_not_jump_with_the_clock_but_follows_a_seek() {
        let start = Instant::now();
        let mut follows = Follows::default();
        let mut gone = |line, at, moves, ms| follows.glide(line, at, false, moves, false, start + Duration::from_millis(ms)).gone.round();
        let line = (1_000, 5_000);
        assert_eq!(gone(line, 1_000, true, 0), 0.);
        assert_eq!(gone(line, 1_700, true, 1_000), 1_000., "the plug-in is a little behind");
        assert_eq!(gone(line, 2_200, false, 1_500), 1_500., "a pause does not take it back");
        assert_eq!(gone(line, 2_200, false, 1_550), 1_500., "nor does another frame");
        assert_eq!(gone(line, 2_700, false, 1_600), 1_700., "a short seek with the pause");
        assert_eq!(gone(line, 2_700, true, 9_000), 1_700., "it was not sung meanwhile");
        assert_eq!(gone(line, 4_000, true, 9_100), 3_000., "a seek");
        assert_eq!(gone((5_000, 9_000), 5_020, true, 10_100), 20., "the next line");
        assert_eq!(follows.glide((5_000, 9_000), 5_300, true, false, false, start + Duration::from_millis(10_150)).gone, 300., "held");
    }

    #[test]
    fn the_words_are_sung_from_mark_to_mark() {
        let marks = [(100, 0), (300, 4), (500, 4), (900, 6)];
        let at = |gone, still| sung(&marks, gone, still).map(|s| (s.letters, s.lit)).unwrap();
        let of = [0., 100., 200., 400., 700., 900., 5_000.].map(|gone| at(gone, false));
        assert_eq!(of.map(|s| s.0), [0., 0., 2., 4., 5., 6., 6.]);
        assert!(of.iter().all(|s| s.0 == s.1));
        assert_eq!([50., 100., 600., 900.].map(|gone| at(gone, true)), [(0., 0.), (0., 4.), (4.5, 6.), (6., 6.)]);
        let all = |marks: &[(u32, u16)], gone| sung(marks, gone, false).map(|s| (s.letters, s.all));
        assert_eq!(all(&[(300, 1), (300, 2)], 300.), Some((2., 2.)));
        assert_eq!((all(&[], 5.), all(&[(0, 0), (9, 0)], 5.)), (None, Some((0., 0.))));
        assert_eq!(all(&[(0, 0), (100, 1), (60_000, 1)], 100.), Some((1., 1.)), "nothing more is sung");
        // It is still for as long as nothing is sung, and drawn with the next word.
        let rests = |gone| sung(&marks, gone, false).unwrap().rests;
        assert_eq!([50., 150., 350., 600., 950.].map(rests), [Some(50.), None, Some(150.), None, None]);
        let wakes = |gone| Glide { gone, moves: true, ..Glide::default() }.wakes(&marks);
        assert_eq!([350., 950.].map(wakes), [Some(Duration::from_millis(150)), None]);
        assert_eq!(Glide::default().wakes(&marks), None, "a pause");
        let marks = [(0, 0), (400, 1), (60_400, 1), (61_000, 2), (90_000, 2)];
        let goes_on = |still, more| [200., 400., 30_000., 60_500., 61_000., 70_000.].map(|gone| Glide { gone, still, moves: true, ..Glide::default() }.with(&marks).goes_on(more));
        assert_eq!(goes_on(false, false), [true, false, false, true, false, false]);
        assert_eq!((goes_on(true, false), goes_on(true, true)), ([false; 6], [true, false, false, true, false, false]));
        let plain = Glide { moves: true, ..Glide::default() };
        assert!(plain.goes_on(true) && !plain.goes_on(false) && !plain.stopped().goes_on(true));
        let line = Glide::default().with(&marks);
        assert_eq!([50., 250., 900.].map(|till| line.shift(9., 300., 200., Some(till))), [0., 150., 300.]);
        // Without animations what is sung is always in the piece that is there.
        let line = Glide { still: true, ..line };
        for till in (0..=900).map(|n| n as f32) {
            let gone = line.shift(9., 600., 300., Some(till));
            assert!((gone..=gone + 300.).contains(&till), "{till} {gone}");
        }
    }

    #[test]
    fn letters_are_sung_in_the_direction_they_are_written() {
        // Of three the last is twice as wide.
        let line = drawn("a一c", &[(0, 0.), (1, 10.), (4, 20.)], 40.);
        assert_eq!([0., 2.5, 3., 9.].map(|n| end_of(&line, n)), [0., 30., 40., 40.]);
        assert_eq!((halves(&line, 0.), halves(&line, 2.5)), (vec![(0., 40., false)], vec![(0., 30., true), (30., 40., false)]));
        // Two that are drawn as one.
        let line = drawn("fio", &[(0, 0.), (2, 10.)], 15.);
        assert_eq!([1., 2., 2.5].map(|n| end_of(&line, n)), [5., 10., 12.5]);
        // The first is the one on the right.
        let line = drawn("אבג", &[(4, 0.), (2, 10.), (0, 20.)], 30.);
        assert_eq!([0., 1., 1.5, 3.].map(|n| end_of(&line, n)), [30., 20., 15., 0.]);
        assert_eq!(halves(&line, 1.), [(0., 20., false), (20., 30., true)]);
        let right = ["אבג", "(1) אב cd", "١٢٣٤٥٦٧٨٩٠ حب", "1234567890 אב"].map(begins_right);
        assert_eq!((right, ["ab אב", "一 אב", "123", ""].map(begins_right)), ([true; 4], [false; 4]));
        // But its numbers are not.
        let line = drawn("١٢", &[(0, 0.), (2, 10.)], 20.);
        assert_eq!((end_of(&line, 0.5), halves(&line, 1.)), (5., vec![(0., 10., true), (10., 20., false)]));
        // In a line that begins from the left.
        let line = drawn("ab אב", &[(0, 0.), (1, 10.), (2, 20.), (5, 30.), (3, 40.)], 50.);
        assert_eq!(halves(&line, 4.), [(0., 30., true), (30., 40., false), (40., 50., true)]);
        assert_eq!((drawn("", &[], 0.), end_of(&[], 1.)), (vec![], 0.));
    }

    #[test]
    fn letters_fade_only_where_more_is_hidden() {
        assert_eq!([seen(1., 100., 0., 50.), seen(99., 100., 50., 0.), seen(50., 100., 50., 50.)], [1.; 3]);
        assert!(seen(3., 100., 50., 0.) < 0.2 && seen(97., 100., 0., 50.) < 0.2);
        assert_eq!([seen(-5., 100., 50., 0.), seen(105., 100., 0., 50.)], [0.; 2]);
    }
}
