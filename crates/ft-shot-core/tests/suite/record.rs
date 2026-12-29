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

/// A tone of so many samples from a place on, which tells where each one belongs.
fn tone(from: u64, count: usize) -> Vec<Frame> {
    let one = |n: u64| ((n % 480) as f32 / 480. * std::f32::consts::TAU).sin() * 0.5;
    (from..from + count as u64).map(|n| [one(n), -one(n)]).collect()
}

fn taken(line: &mut Line, from: u64, count: usize) -> Vec<Frame> {
    let mut out = vec![[0.; 2]; count];
    line.take(from, &mut out);
    out
}

#[test]
fn what_is_heard_is_kept_as_it_is_and_silence_where_there_was_none() {
    let mut line = Line::default();
    for n in 0..20 {
        line.hear(sample_time(48_000 + n * 480), &tone(48_000 + n * 480, 480), false);
    }
    assert_eq!(line.end(), 48_000 + 9600);
    // Two samples late, which is a 24 000th of a second.
    assert_eq!(taken(&mut line, 48_002, 4800), tone(48_000, 4800));
    // What was taken is gone, and what is not there yet is silent.
    assert_eq!(taken(&mut line, 48_000, 4000), vec![[0.; 2]; 4000]);
    let rest = taken(&mut line, 57_000, 1200);
    assert_eq!(rest[..600], tone(56_998, 600));
    assert_eq!(rest[600..], [[0.; 2]; 600]);
    // Nothing played for 5 seconds. Then it goes on in its place.
    let later = 57_600 + 5 * 48_000;
    line.hear(sample_time(later), &tone(later, 4800), false);
    assert_eq!(taken(&mut line, later - 480, 480), vec![[0.; 2]; 480]);
    assert_eq!(taken(&mut line, later + 2, 4000), tone(later, 4000));
    // After a long one as well, without keeping all the silence.
    let later = later + 3600 * 48_000;
    line.hear(sample_time(later), &tone(later, 4800), false);
    assert_eq!(taken(&mut line, later + 2, 4000), tone(later, 4000));
}

/// A device that starts again can give what it gave already.
#[test]
fn nothing_is_heard_twice() {
    let mut line = Line::default();
    line.hear(sample_time(48_000), &tone(48_000, 9600), false);
    line.hear(sample_time(52_800), &tone(52_800, 9600), false);
    assert_eq!(line.end(), 62_400);
    let all = taken(&mut line, 48_002, 14_398);
    assert_eq!(all[..9596], tone(48_000, 9596));
    assert_eq!(all[9600..], tone(57_600, 4798));
}

/// SC-REQ-1118: devices of which the clock is wrong by 200 in a million, for half an hour.
#[test]
fn a_clock_that_runs_differently_does_not_move_the_sound() {
    for rate in [48_010_u64, 47_990] {
        let mut line = Line::default();
        let (mut place, mut worst, mut last) = (0_u64, 0, 0_f32);
        for n in 0..30 * 60 * 100_u64 {
            // Two of the system's packets are a little early or late.
            let jitter = (n * 7919 % 11) * SECOND / 5000;
            let at = SECOND + n * 480 * SECOND / rate + jitter;
            // A slow tone: each step of it is small, unless something is missing.
            let one = |k: u64| (((n * 480 + k) % 4800) as f32 / 4800. * std::f32::consts::TAU).sin();
            let frames: Vec<_> = (0..480).map(|k| [one(k); 2]).collect();
            line.hear(at, &frames, false);
            let true_end = sample(SECOND + (n + 1) * 480 * SECOND / rate);
            worst = worst.max(line.end().abs_diff(true_end));
            let start = if n == 0 { line.end() - 480 } else { place };
            let count = (line.end() - start) as usize;
            let got = taken(&mut line, start, count);
            for [x, _] in got {
                assert!((x - last).abs() < 0.004, "{n}: {last} {x}");
                last = x;
            }
            place = line.end();
        }
        // 20 of the 100 milliseconds there are.
        assert!(worst < 960, "{worst}");
    }
}

/// SC-REQ-1105.
#[test]
fn a_pause_is_not_in_the_sound_and_the_length_is_that_of_the_film() {
    let mut track = Track::default();
    let mut clock = Clock::default();
    let (mut pieces, mut now) = (Vec::new(), 77 * SECOND);
    // An odd time for each, so that rounding could add up.
    for _ in 0..300 {
        clock.run(now);
        track.run(now, clock.film(now));
        now += SECOND / 7 + 3;
        pieces.extend(std::iter::from_fn(|| track.next(now - LATE.min(SECOND / 20), 1000)));
        assert!(!track.over());
        clock.pause(now);
        track.pause(clock.film(now));
        now += SECOND + 11;
        pieces.extend(std::iter::from_fn(|| track.next(now, 1000)));
        assert!(track.over());
    }
    let film = clock.film(now);
    let mut done = 0;
    for piece in &pieces {
        assert!(piece.count > 0 && piece.count <= 1000);
        assert_eq!(piece.film, done);
        done += piece.count as u64;
        // From the time of the film to that of the clock and back.
        let turn = film / 300 + SECOND + 11;
        let since = sample_time(piece.heard) + SECOND / 1000 - 77 * SECOND;
        let of_film = since / turn * (film / 300) + since % turn;
        assert!(sample(of_film).abs_diff(piece.film + 48) < 4, "{piece:?}");
    }
    assert_eq!(done, sample(film));
    assert_eq!(track.rest(film, 1000), None);
    let rest = track.rest(film + SECOND / 30, 1000).unwrap();
    assert_eq!((rest.film, rest.count), (done, 1000));
    assert_eq!(track.rest(film + SECOND / 30, 1000).unwrap().count, 600);
}

/// SC-REQ-1117.
#[test]
fn two_sources_are_added_and_never_cut_off() {
    let of = |frames: &[Frame], several| {
        let mut bytes = Vec::new();
        pcm(frames, several, &mut bytes);
        bytes.as_chunks::<2>().0.iter().map(|b| i16::from_le_bytes(*b)).collect::<Vec<_>>()
    };
    assert_eq!(of(&[[1., -1.], [0., 0.5], [2., -2.]], false), [32767, -32767, 0, 16384, 32767, -32767]);
    assert_eq!(of(&[[0.5, -0.8]], true), [16384, -26214]);
    let loud: Vec<_> = (0..200).map(|n| [n as f32 / 100., -(n as f32) / 100.]).collect();
    let soft = of(&loud, true);
    for pair in soft.as_chunks::<2>().0.windows(2) {
        assert!(pair[1][0] > pair[0][0] && pair[1][0] < 32767 && pair[1][1] == -pair[1][0]);
    }
    let mut line = [Line::default(), Line::default()];
    let mut out = vec![[0.; 2]; 100];
    for line in &mut line {
        line.hear(SECOND, &[[0.25, 0.]; 200], false);
        line.take(48_050, &mut out);
    }
    assert_eq!(out, vec![[0.5, 0.]; 100]);
}

/// SC-REQ-1140. A step is a decibel, and what is not heard has none.
#[test]
fn the_level_has_a_step_for_each_decibel() {
    assert_eq!([0., 0.0005, 0.001, 0.00101, 0.01, 0.1, 0.5, 1., 3.].map(level), [0, 0, 0, 1, 20, 40, 54, 60, 60]);
}

/// SC-REQ-1139.
#[test]
fn a_volume_is_from_nothing_to_twice_as_loud() {
    assert_eq!(Volume::default().gain(), 1.);
    let at = |part| Volume::at(part).percent();
    assert_eq!([-1., 0., 0.26, 0.49, 0.5, 0.51, 1., 7.].map(at), [0, 0, 50, 100, 100, 100, 200, 200]);
    for percent in (0..=200).step_by(5) {
        let volume = Volume::try_from(percent).unwrap();
        assert_eq!(Volume::at(volume.part()), volume);
    }
    assert_eq!(serde_json::from_str::<Volume>("200").unwrap(), Volume::MOST);
    for bad in ["201", "-1", "0.5", "null"] {
        assert!(serde_json::from_str::<Volume>(bad).is_err(), "{bad}");
    }
    let kept: Sounds = serde_json::from_str(r#"{"system_volume":0}"#).unwrap();
    assert_eq!((kept.volume(Source::System).gain(), kept.volume(Source::Microphone)), (0., Volume::PLAIN));
    assert_eq!(kept.microphone, None);
}

/// SC-REQ-1141.
#[test]
fn a_microphone_that_gives_nothing_is_told_until_it_was_heard_once() {
    let mut quiet = Quiet::default();
    let at = |tenths: u64| 7 * SECOND + tenths * SECOND / 10;
    // It takes its time to open, and that does not count.
    assert!(!quiet.look(at(0), None) && !quiet.look(at(90), Some(0.)));
    assert!(!quiet.look(at(139), Some(0.0009)) && quiet.look(at(140), Some(0.0009)));
    assert!(quiet.look(at(300), Some(0.)) && !quiet.look(at(301), Some(0.001)));
    assert!(!quiet.look(at(900), Some(0.)));
    // Another one, or the same turned on again.
    quiet = Quiet::default();
    assert!(!quiet.look(at(901), Some(0.)) && quiet.look(at(951), Some(0.)));
    // It was gone for a while, and gets its time again.
    assert!(!quiet.look(at(960), None) && !quiet.look(at(961), Some(0.)));
    // What was heard before it was gone says nothing of what is there now.
    assert!(!quiet.look(at(962), Some(0.5)) && !quiet.look(at(1100), Some(0.)));
    assert!(!quiet.look(at(1101), None) && !quiet.look(at(1102), Some(0.)));
    assert!(!quiet.look(at(1151), Some(0.)) && quiet.look(at(1152), Some(0.)));
}
