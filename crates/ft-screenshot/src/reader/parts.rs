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
/// none has more than about `area` pixels. None if `side` leaves no room.
pub fn plan(size: (u32, u32), side: u32, area: u32) -> Option<Vec<Vec<Part>>> {
    if side < 4 * OVERLAP {
        return None;
    }
    let columns = spans(size.0, side);
    let width = columns.iter().map(|c| c.1).max()?;
    let rows = spans(size.1, (area / width).clamp(4 * OVERLAP, side));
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
    let areas = |lines: &[Line]| -> Vec<Area> { lines.iter().flatten().map(|w| w.at).collect() };
    let middle = |a: &Area| (a.left + a.right) / 2.;
    let (keep_left, keep_right) = once(&areas(&left), &areas(&right), |a| middle(a) < cut);
    let mut lines = only(left, &keep_left);
    let whole = lines.len();
    for line in only(right, &keep_right) {
        let start = line[0].at;
        // From the end of one to the start of the other.
        let gap = |before: &Line| {
            let end = before.last().map(|w| w.at)?;
            let gap = start.left - end.right;
            let height = (end.bottom - end.top).max(start.bottom - start.top);
            let near = gap.abs() <= height * 1.5;
            (near && shared(end.top, end.bottom, start.top, start.bottom)).then_some(gap.abs())
        };
        let nearest = (lines[..whole].iter().enumerate())
            .filter_map(|(at, before)| Some((at, gap(before)?)))
            .min_by(|a, b| a.1.total_cmp(&b.1));
        match nearest {
            Some((at, _)) => lines[at].extend(line),
            None => lines.push(line),
        }
    }
    lines
}

/// The lines of two parts, one below the other.
pub fn below(upper: Vec<Line>, lower: Vec<Line>, cut: f32) -> Vec<Line> {
    let areas = |lines: &[Line]| -> Vec<Area> { lines.iter().map(area).collect() };
    let middle = |a: &Area| (a.top + a.bottom) / 2.;
    let (keep_upper, keep_lower) = once(&areas(&upper), &areas(&lower), |a| middle(a) < cut);
    let kept = |lines: Vec<Line>, keep: Vec<bool>| {
        let lines = lines.into_iter().zip(keep);
        lines.filter(|(_, keep)| *keep).map(|(line, _)| line)
    };
    kept(upper, keep_upper)
        .chain(kept(lower, keep_lower))
        .collect()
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
/// edge of its part wins: `first` tells whether that is the first part.
fn once(a: &[Area], b: &[Area], first: impl Fn(&Area) -> bool) -> (Vec<bool>, Vec<bool>) {
    let mut keep_a: Vec<bool> = (a.iter())
        .map(|a| first(a) || !b.iter().any(|b| same(a, b)))
        .collect();
    let kept = |a: &[Area], keep: &[bool], b: &Area| {
        (a.iter().zip(keep)).any(|(a, keep)| *keep && same(a, b))
    };
    let keep_b: Vec<bool> = b.iter().map(|b| !kept(a, &keep_a, b)).collect();
    for (at, a) in a.iter().enumerate() {
        keep_a[at] |= !kept(b, &keep_b, a);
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
