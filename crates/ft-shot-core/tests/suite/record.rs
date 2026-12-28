//! specs/screenshot/11.
use ft_shot_core::{
    output::LocalTime,
    record::*,
    region::{DesktopRect, Layout, Monitor},
};

fn rect(left: i32, top: i32, right: i32, bottom: i32) -> DesktopRect {
    DesktopRect { left, top, right, bottom }
}

fn two_screens() -> Layout {
    let monitor = |r| Monitor { rect: r, dpi: 96 };
    Layout::new(vec![monitor(rect(0, 0, 1920, 1080)), monitor(rect(1920, 0, 3840, 1080))]).unwrap()
}

#[test]
fn a_region_loses_an_odd_column_and_row_and_nothing_else() {
    assert_eq!(filmed(rect(-7, 3, 794, 604)), rect(-7, 3, 793, 603));
    assert_eq!(filmed(rect(1, 1, 65, 65)), rect(1, 1, 65, 65));
}

#[test]
fn a_region_is_refused_and_never_made_to_fit() {
    let layout = two_screens();
    for (region, why) in [
        (rect(0, 0, 64, 64), None),
        (rect(0, 0, 63, 640), Some(Refusal::TooSmall)),
        (rect(0, 0, 640, 63), Some(Refusal::TooSmall)),
        (rect(0, 0, 1920, 1080), None),
        (rect(1920, 0, 3840, 1080), None),
        (rect(1800, 100, 2100, 400), Some(Refusal::SeveralMonitors)),
        (rect(0, 1000, 300, 1200), Some(Refusal::SeveralMonitors)),
    ] {
        assert_eq!(refusal(&layout, region), why, "{region:?}");
    }
}

#[test]
fn pauses_are_not_in_the_time_of_the_film() {
    let mut clock = Clock::default();
    assert_eq!(clock.film(5 * SECOND), 0);
    clock.run(5 * SECOND);
    clock.run(6 * SECOND);
    assert_eq!(clock.film(15 * SECOND), 10 * SECOND);
    clock.pause(15 * SECOND);
    clock.pause(20 * SECOND);
    assert_eq!(clock.film(25 * SECOND), 10 * SECOND);
    clock.run(25 * SECOND);
    assert_eq!(clock.film(35 * SECOND), 20 * SECOND);
}

/// SC-REQ-1119. The time of a picture follows from its number alone.
#[test]
fn late_pictures_are_left_out_and_the_others_keep_their_time() {
    for rate in Rate::ALL {
        let n = u64::from(rate.per_second());
        let mut pace = Pace::new(rate);
        let mut film = 0;
        for picture in 0..n * 100 {
            assert_eq!(pace.due(film), Some(picture));
            assert_eq!(pace.due(film), None);
            film += pace.wait(film);
            assert_eq!(film, pace.time(picture + 1));
        }
        assert_eq!(film, 100 * SECOND);
        assert!(!pace.rough());
        // Half a second in which nothing could be written.
        assert_eq!(pace.due(film + SECOND / 2), Some(n * 100 + n / 2));
        assert!(pace.rough());
        // Smooth again for more than a whole second.
        for picture in n * 100 + n / 2 + 1..n * 103 {
            assert_eq!(pace.due(pace.time(picture)), Some(picture));
        }
        assert!(!pace.rough());
    }
}

#[test]
fn the_time_is_short_until_there_are_hours() {
    let texts = [0, 59, 60, 3599, 3600, 36_061].map(|s| clock_text(s * SECOND + SECOND - 1));
    assert_eq!(texts, ["00:00", "00:59", "01:00", "59:59", "1:00:00", "10:01:01"]);
}

fn name() -> FilmName {
    FilmName::new(LocalTime { year: 2026, month: 1, day: 2, hour: 3, minute: 4, second: 5 })
}

#[test]
fn names_say_when_the_film_began_and_whether_it_is_whole() {
    let first = |mut names: Box<dyn Iterator<Item = String>>| [names.next().unwrap(), names.next().unwrap()];
    assert_eq!(first(Box::new(name().finished())), ["錄屏 20260102-030405.mp4", "錄屏 20260102-030405 (2).mp4"]);
    assert_eq!(
        first(Box::new(name().working())),
        ["錄屏 20260102-030405（未完成，錄製中）.mp4", "錄屏 20260102-030405（未完成，錄製中） (2).mp4"]
    );
    let english = ft_common::lang::with(ft_common::lang::Lang::En, || name().finished().next());
    assert_eq!(english, name().finished().next());
}

/// Whatever is found in the folder is the user's, unless it has a name that only this program gives.
#[test]
fn only_its_own_names_count_as_left_behind() {
    for leaf in name().working().take(3) {
        let Some(Left::Film(left)) = Left::of(&leaf) else { panic!("{leaf}") };
        let next = left.finished().next().unwrap();
        assert_eq!(next, "錄屏 20260102-030405（未完成）.mp4");
        // It was told of, so not again.
        assert_eq!(Left::of(&next), None);
    }
    for leaf in name().scratch().take(3) {
        assert_eq!(Left::of(&leaf), Some(Left::Scratch));
    }
    for leaf in name().finished().take(2) {
        assert_eq!(Left::of(&leaf), None);
    }
    for leaf in [
        "",
        "錄屏 ",
        "錄屏 2026010-0304055（未完成，錄製中）.mp4",
        "錄屏 20260102-030405（未完成，錄製中）.mov",
        "錄屏 20260102-030405（未完成，錄製中）我的.mp4",
        "錄屏 20260102-030405（整理中）.mp4",
        "錄屏 20260102-030405（整理中）x.tmp",
        "錄屏 20260102-030405（整理中）1.tmp",
        "錄屏 20260102-030405（整理中） ().tmp",
        "錄屏 20260102-030405（整理中） (1.tmp",
        "教學 20260102-030405（整理中）.tmp",
        "錄屏 二零二六零一零二-030405（整理中）.tmp",
    ] {
        assert_eq!(Left::of(leaf), None, "{leaf}");
    }
}

#[test]
fn colours_are_those_of_the_standard() {
    // BGRA, then the 8-bit BT.709 values in the limited range.
    for (pixel, yuv) in [
        ([0, 0, 0, 255], [16, 128, 128]),
        ([255, 255, 255, 255], [235, 128, 128]),
        ([0, 0, 255, 255], [63, 102, 240]),
        ([0, 255, 0, 255], [173, 42, 26]),
        ([255, 0, 0, 255], [32, 240, 118]),
    ] {
        let mut out = Vec::new();
        nv12(&pixel.repeat(4 * 2), 4, 2, &mut out);
        assert_eq!(out[..8], [yuv[0]; 8], "{pixel:?}");
        assert_eq!(out[8..], [yuv[1], yuv[2], yuv[1], yuv[2]], "{pixel:?}");
    }
}

#[test]
fn a_colour_belongs_to_its_own_square() {
    let (red, blue) = ([0, 0, 255, 255], [255, 0, 0, 255]);
    let row: Vec<u8> = [red, red, blue, blue].concat();
    let mut out = Vec::new();
    nv12(&[&row[..], &row, &row, &row].concat(), 4, 4, &mut out);
    assert_eq!(out[..4], [63, 63, 32, 32]);
    assert_eq!(out[16..20], [102, 240, 240, 118]);
    assert_eq!(out[20..], out[16..20]);
}

#[test]
fn each_kind_of_pointer_covers_what_it_should() {
    let below = [10, 20, 30, 255];
    let drawn = |shape: &Shape, at| {
        let mut picture = below.repeat(9);
        shape.draw(&mut picture, (3, 3), at);
        picture.as_chunks::<4>().0.to_vec()
    };
    let shape = |kind, height, pitch, data: &[u8]| Shape { kind, width: 2, height, pitch, data: data.to_vec() };

    let color = shape(Kind::Color, 1, 8, &[200, 100, 0, 255, 200, 100, 0, 0]);
    assert_eq!(drawn(&color, (1, 1))[4..6], [[200, 100, 0, 255], below]);
    let half = shape(Kind::Color, 1, 8, &[210, 120, 130, 128, 0, 0, 0, 0]);
    assert_eq!(drawn(&half, (0, 0))[0], [110, 70, 80, 255]);

    let masked = shape(Kind::Masked, 1, 8, &[1, 2, 3, 0, 255, 255, 255, 255]);
    assert_eq!(drawn(&masked, (0, 2))[6..8], [[1, 2, 3, 255], [245, 235, 225, 255]]);

    // Black, white, nothing and the opposite of what is there.
    let mono = shape(Kind::Mono, 4, 2, &[0b0000_0000, 0, 0b1100_0000, 0, 0b0100_0000, 0, 0b0100_0000, 0]);
    let picture = drawn(&mono, (0, 0));
    assert_eq!(picture[..2], [[0, 0, 0, 255], [255, 255, 255, 255]]);
    assert_eq!(picture[3..5], [below, [245, 235, 225, 255]]);

    // Partly or wholly beside the picture, and with fewer bytes than it says.
    assert_eq!(drawn(&color, (-1, 0)), below.repeat(9).as_chunks::<4>().0);
    assert_eq!(drawn(&color, (2, 0))[2], [200, 100, 0, 255]);
    for at in [(3, 0), (0, 3), (i32::MIN, 0), (i32::MAX, i32::MAX)] {
        assert_eq!(drawn(&color, at), below.repeat(9).as_chunks::<4>().0);
    }
    drawn(&shape(Kind::Color, 5, 8, &[0; 8]), (0, 0));
}

/// A screen of 5 by 3 whose card gives it turned, with two bytes of padding.
#[test]
fn a_part_of_a_turned_screen_comes_out_upright() {
    let (width, height) = (5usize, 3usize);
    let pixel = |x: usize, y: usize| [x as u8, y as u8, 7, 255];
    for (turn, card) in [(Turn::None, (5, 3)), (Turn::Quarter, (3, 5)), (Turn::Half, (5, 3)), (Turn::ThreeQuarters, (3, 5))] {
        // Turning what the card has clockwise gives what the user sees.
        let pitch = card.0 * 4 + 2;
        let mut given = vec![0; pitch * card.1];
        for row in 0..card.1 {
            for column in 0..card.0 {
                let (x, y) = match turn {
                    Turn::None => (column, row),
                    Turn::Quarter => (width - 1 - row, column),
                    Turn::Half => (width - 1 - column, height - 1 - row),
                    Turn::ThreeQuarters => (row, height - 1 - column),
                };
                given[row * pitch + column * 4..][..4].copy_from_slice(&pixel(x, y));
            }
        }
        let part = rect(1, 0, 4, 2);
        let from = turn.source(part, (width as i32, height as i32));
        let start = from.top as usize * pitch + from.left as usize * 4;
        let mut out = Vec::new();
        turn.upright(&given[start..], pitch, (3, 2), &mut out);
        let expected: Vec<u8> = (0..2).flat_map(|y| (1..4).flat_map(move |x| pixel(x, y))).collect();
        assert_eq!(out, expected, "{turn:?}");
        let sides = (from.width(), from.height());
        assert_eq!(sides, if card.0 == 5 { (3, 2) } else { (2, 3) }, "{turn:?}");
    }
}
