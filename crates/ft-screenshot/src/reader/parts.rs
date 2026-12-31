//! A picture that is too large for the engine is read in parts. They overlap,
//! so that whatever one edge cuts through is whole in the part beside it. What
//! was then read twice is kept once.
use ft_shot_core::ocr::Area;

/// Pixels that two neighbours share. More than most lines are high.
pub const OVERLAP: u32 = 120;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Part {
    pub left: u32,
    pub top: u32,
    pub width: u32,
    pub height: u32,
}

/// Row by row, each of them from the left. No side is longer than `side`, and
/// none has more than `area` pixels. None if these leave no room.
pub fn plan(size: (u32, u32), side: u32, area: u32) -> Option<Vec<Vec<Part>>> {
    // So wide at most that a part can be as high as it has to be.
    let widest = side.min(area / size.1.clamp(1, 4 * OVERLAP));
    if widest < 4 * OVERLAP {
        return None;
    }
    let columns = spans(size.0, widest);
    let width = columns.iter().map(|c| c.1).max()?;
    let rows = spans(size.1, (area / width.max(1)).min(side));
    let row = |&(top, height): &(u32, u32)| {
        let part = |&(left, width): &(u32, u32)| Part {
            left,
            top,
            width,
            height,
        };
        columns.iter().map(part).collect()
    };
    Some(rows.iter().map(row).collect())
}

/// Where each begins, and how long it is. All of about the same length.
fn spans(len: u32, longest: u32) -> Vec<(u32, u32)> {
    if len <= longest {
        return vec![(0, len)];
    }
    let steps = u64::from((len - OVERLAP).div_ceil(longest - OVERLAP));
    let new = u64::from(len - OVERLAP);
    let start = |n: u64| (new * n / steps) as u32;
    (0..steps)
        .map(|n| (start(n), start(n + 1) + OVERLAP - start(n)))
        .collect()
}

pub struct Word {
    pub text: Vec<u16>,
    /// In the whole picture.
    pub at: Area,
}

/// Never empty.
pub type Line = Vec<Word>;

/// The lines of two parts beside each other. A line that goes on in the other
/// part becomes one again.
pub fn beside(left: Vec<Line>, right: Vec<Line>, cut: f32) -> Vec<Line> {
    merge(left, right, |_, word| middle(word) < cut)
}

/// The lines of two parts, one below the other. All words of a line come from
/// the same part, but for those that only the other one has read.
pub fn below(mut upper: Vec<Line>, lower: Vec<Line>, cut: f32) -> Vec<Line> {
    // What ends above the lower part is not in it. A long picture has much of it.
    let top = (lower.iter().flatten()).fold(f32::INFINITY, |top, word| top.min(word.at.top));
    let above = upper
        .iter()
        .take_while(|line| area(line).bottom <= top)
        .count();
    let end = upper.split_off(above);
    upper.extend(merge(end, lower, |line, _| {
        (line.top + line.bottom) / 2. < cut
    }));
    upper
}

/// Every word once, in the lines of `a` and then those of `b`. `first` tells
/// for a line of `a` and a word of it whether `a` is where to read it.
fn merge(a: Vec<Line>, b: Vec<Line>, first: impl Fn(&Area, &Area) -> bool) -> Vec<Line> {
    let areas = |lines: &[Line]| -> Vec<Area> { lines.iter().flatten().map(|w| w.at).collect() };
    let first: Vec<bool> = (a.iter())
        .flat_map(|line| {
            let (all, first) = (area(line), &first);
            line.iter().map(move |word| first(&all, &word.at))
        })
        .collect();
    let (keep_a, keep_b) = once(&areas(&a), &areas(&b), &first);
    let mut lines = only(a, &keep_a);
    let whole = lines.len();
    for line in only(b, &keep_b) {
        let nearest = (lines[..whole].iter().enumerate())
            .filter_map(|(at, other)| Some((at, gap(other, &line)?)))
            .min_by(|a, b| a.1.total_cmp(&b.1));
        match nearest {
            Some((at, _)) => {
                lines[at].extend(line);
                // One may have a word from the middle of the other.
                lines[at].sort_by(|a, b| middle(&a.at).total_cmp(&middle(&b.at)));
            }
            None => lines.push(line),
        }
    }
    lines
}

/// From the left.
fn middle(word: &Area) -> f32 {
    (word.left + word.right) / 2.
}

/// Between the two words that are closest, if they can be of one line.
fn gap(a: &Line, b: &Line) -> Option<f32> {
    let between = |a: &Area, b: &Area| {
        let gap = (b.left - a.right).max(a.left - b.right).max(0.);
        let height = (a.bottom - a.top).max(b.bottom - b.top);
        let near = gap <= height * 1.5;
        (near && shared(a.top, a.bottom, b.top, b.bottom)).then_some(gap)
    };
    (a.iter())
        .flat_map(|a| b.iter().filter_map(move |b| between(&a.at, &b.at)))
        .min_by(f32::total_cmp)
}

fn area(line: &Line) -> Area {
    let mut all = line.iter().map(|w| w.at);
    let first = all.next().unwrap_or_default();
    all.fold(first, |a, b| Area {
        left: a.left.min(b.left),
        top: a.top.min(b.top),
        right: a.right.max(b.right),
        bottom: a.bottom.max(b.bottom),
    })
}

/// Keeps the words that are marked, in order, and no line without any.
fn only(lines: Vec<Line>, keep: &[bool]) -> Vec<Line> {
    let mut keep = keep.iter();
    let lines = lines.into_iter().map(|mut line| {
        line.retain(|_| keep.next() == Some(&true));
        line
    });
    lines.filter(|line| !line.is_empty()).collect()
}

/// Which of both to keep, so that nothing is there twice. What is dropped has
/// always been read in the other part too. Of two, the one further from the
/// edge of its part wins: `first` tells for each of `a` whether that is it.
fn once(a: &[Area], b: &[Area], first: &[bool]) -> (Vec<bool>, Vec<bool>) {
    let mut keep_a: Vec<bool> = (a.iter().zip(first))
        .map(|(a, first)| *first || !b.iter().any(|b| same(a, b)))
        .collect();
    let kept = |a: &[Area], keep: &[bool], b: &Area| {
        (a.iter().zip(keep)).any(|(a, keep)| *keep && same(a, b))
    };
    let keep_b: Vec<bool> = b.iter().map(|b| !kept(a, &keep_a, b)).collect();
    for (at, a) in a.iter().enumerate() {
        keep_a[at] = keep_a[at] || !kept(b, &keep_b, a);
    }
    (keep_a, keep_b)
}

/// At the same place, although one of them may be cut off.
fn same(a: &Area, b: &Area) -> bool {
    shared(a.top, a.bottom, b.top, b.bottom) && shared(a.left, a.right, b.left, b.right)
}

/// Half of the shorter one, at least, lies within the other.
fn shared(a: f32, a_end: f32, b: f32, b_end: f32) -> bool {
    let both = a_end.min(b_end) - a.max(b);
    both > 0. && both >= (a_end - a).min(b_end - b) / 2.
}

#[cfg(test)]
mod tests {
    use super::*;

    fn word(text: &str, left: f32, top: f32) -> Word {
        let width = text.chars().count() as f32 * 14.;
        Word {
            text: text.encode_utf16().collect(),
            at: Area {
                left,
                top,
                right: left + width,
                bottom: top + 14.,
            },
        }
    }

    fn line(words: &[(&str, f32)], top: f32) -> Line {
        words.iter().map(|(t, left)| word(t, *left, top)).collect()
    }

    fn texts(lines: &[Line]) -> Vec<String> {
        let text = |l: &Line| {
            let words = l.iter().map(|w| String::from_utf16(&w.text).unwrap());
            words.collect::<Vec<_>>().join(" ")
        };
        lines.iter().map(text).collect()
    }

    #[test]
    fn parts_cover_everything_overlap_and_stay_within_the_limits() {
        let one = |width, height| {
            let part = Part {
                left: 0,
                top: 0,
                width,
                height,
            };
            Some(vec![vec![part]])
        };
        assert_eq!(plan((1920, 1080), 5000, 3_000_000), one(1920, 1080));
        assert_eq!(plan((1, 1), 5000, 3_000_000), one(1, 1));
        assert_eq!(plan((1000, 1000), 4 * OVERLAP - 1, 3_000_000), None);
        for (size, side) in [
            ((1000, 30_000), 5000),
            ((30_000, 1000), 5000),
            ((5001, 5001), 5000),
            ((3840, 2160), 1300),
            ((3840, 2160), 5000),
            ((801, 100_000), 800),
            ((11_520, 2160), 5000),
        ] {
            let rows = plan(size, side, 3_000_000).unwrap();
            let columns = &rows[0];
            for part in rows.iter().flatten() {
                assert!(part.width <= side && part.height <= side, "{part:?}");
                let area = u64::from(part.width) * u64::from(part.height);
                assert!(area <= 3_000_000, "{part:?}");
            }
            for pair in columns.windows(2) {
                assert_eq!(pair[0].left + pair[0].width, pair[1].left + OVERLAP);
            }
            for pair in rows.windows(2) {
                assert_eq!(pair[0][0].top + pair[0][0].height, pair[1][0].top + OVERLAP);
            }
            let end = rows.last().unwrap().last().unwrap();
            assert_eq!((end.left + end.width, end.top + end.height), size);
            assert_eq!((columns[0].left, columns[0].top), (0, 0));
        }
    }

    /// As for the first and for the second reading of a large picture.
    #[test]
    fn a_wide_part_does_not_have_more_pixels_because_it_must_be_high() {
        for (size, side, area) in [
            ((5000, 15_000), 5000, 1_500_000),
            ((5000, 15_000), 3333, 1_333_333),
            ((30_000, 481), 5000, 1_500_000),
            ((480, 480), 480, 480 * 480),
        ] {
            for part in plan(size, side, area).unwrap().iter().flatten() {
                assert!(part.width <= side && part.height <= side, "{part:?}");
                assert!(part.width * part.height <= area, "{part:?}");
            }
        }
        // A low one may be wider.
        assert_eq!(plan((5000, 300), 5000, 1_500_000).unwrap()[0].len(), 1);
        assert_eq!(plan((5000, 15_000), 5000, 480 * 480 - 1), None);
    }

    #[test]
    fn a_line_read_twice_is_kept_once_and_whole() {
        // The parts share 800 to 1000, and the edge cuts through the last line.
        let upper = vec![
            line(&[("甲", 0.)], 700.),
            line(&[("乙", 0.), ("丙", 20.)], 850.),
            line(&[("丁", 0.)], 930.),
            line(&[("X", 0.)], 992.),
        ];
        let lower = vec![
            line(&[("乙", 1.), ("两", 21.)], 851.),
            line(&[("丁", 0.)], 931.),
            line(&[("戊", 0.)], 990.),
            line(&[("己", 0.)], 1200.),
        ];
        let all = below(upper, lower, 900.);
        assert_eq!(texts(&all), ["甲", "乙 丙", "丁", "戊", "己"]);
    }

    #[test]
    fn what_only_one_part_has_read_stays() {
        let upper = vec![line(&[("甲", 0.)], 950.), line(&[("乙", 300.)], 820.)];
        let lower = vec![line(&[("丙", 0.)], 810.), line(&[("丁", 100.)], 950.)];
        let all = below(upper, lower, 900.);
        assert_eq!(texts(&all), ["甲", "乙", "丙", "丁"]);
    }

    #[test]
    fn a_word_that_one_part_missed_stays_in_its_line() {
        let all = [("甲", 0.), ("乙", 15.), ("丙", 30.), ("丁", 45.)];
        let some = |which: &[usize]| {
            let words: Vec<_> = which.iter().map(|n| all[*n]).collect();
            line(&words, 0.)
        };
        // Above and below the cut, so that each part wins once.
        for top in [880., 910.] {
            let at = |which: &[usize], more: f32| {
                let mut line = some(which);
                for word in &mut line {
                    word.at.top += top + more;
                    word.at.bottom += top + more;
                }
                vec![line]
            };
            for (upper, lower) in [
                (&[0, 1, 2, 3][..], &[0][..]),
                (&[0], &[0, 1, 2, 3]),
                (&[0, 1, 3], &[1, 2, 3]),
                (&[0, 2, 3], &[0, 1, 3]),
                (&[0, 1], &[2, 3]),
            ] {
                let all = below(at(upper, 0.), at(lower, 1.), 900.);
                assert_eq!(texts(&all), ["甲 乙 丙 丁"], "{top}, {upper:?}, {lower:?}");
                let all = beside(at(upper, 0.), at(lower, 1.), 22.);
                assert_eq!(texts(&all), ["甲 乙 丙 丁"], "{top}, {upper:?}, {lower:?}");
            }
        }
        // Too far away to be of the same line.
        let upper = vec![line(&[("甲", 0.), ("乙", 200.)], 910.)];
        let all = below(upper, vec![line(&[("甲", 0.)], 910.)], 900.);
        assert_eq!(texts(&all), ["乙", "甲"]);
    }

    /// A small mark stands low, just behind where the next word begins.
    #[test]
    fn a_mark_below_the_start_of_a_word_stays_before_it() {
        let mut left = line(&[("甲", 880.), ("、", 898.)], 0.);
        left[1].at = Area {
            left: 898.,
            top: 12.,
            right: 902.,
            bottom: 20.,
        };
        let right = line(&[("乙", 897.), ("丙", 912.)], 0.);
        let all = beside(vec![left], vec![right], 902.);
        assert_eq!(texts(&all), ["甲 、 乙 丙"]);
    }

    /// One line on one side of the cut, two pieces of it on the other.
    #[test]
    fn pieces_of_one_line_are_not_lost() {
        let long = || line(&[("甲", 0.), ("乙", 200.)], 892.5);
        let pieces = || vec![line(&[("甲", 0.)], 891.), line(&[("乙", 200.)], 896.)];
        let all = below(vec![long()], pieces(), 900.);
        assert_eq!(texts(&all), ["甲 乙"]);
        let all = below(pieces(), vec![long()], 900.);
        assert_eq!(texts(&all).concat().matches('甲').count(), 1);
        assert_eq!(texts(&all).concat().matches('乙').count(), 1);
    }

    #[test]
    fn a_line_across_two_columns_becomes_one_again() {
        // The parts share 800 to 1000. Each edge cuts through a word.
        let left = vec![
            line(
                &[("发", 860.), ("票", 880.), ("金", 900.), ("额", 920.)],
                100.,
            ),
            line(&[("左", 10.)], 200.),
            line(&[("word", 780.), ("longest", 850.), ("cu", 962.)], 300.),
        ];
        let right = vec![
            line(
                &[("票", 880.), ("金", 900.), ("额", 920.), ("共", 1010.)],
                101.,
            ),
            line(&[("右", 1300.)], 200.),
            line(&[("rd", 808.), ("longest", 850.), ("cut", 962.)], 300.),
        ];
        let all = beside(left, right, 900.);
        assert_eq!(
            texts(&all),
            ["发 票 金 额 共", "左", "word longest cut", "右"],
        );
    }
}
