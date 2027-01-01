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

/// SC-REQ-1146.
#[test]
fn a_gif_is_as_large_as_it_was_chosen_and_never_nothing() {
    let all = |sides| GifSize::ALL.map(|size| size.of(sides));
    assert_eq!(all((800, 600)), [(800, 600), (600, 450), (400, 300)]);
    assert_eq!(all((802, 66)), [(802, 66), (602, 50), (401, 33)]);
    assert_eq!(GifSize::Half.of((1, 1)), (1, 1));
    let first = Choices::default();
    assert_eq!((first.format, first.size, first.rate.per_second()), (Format::Mp4, GifSize::Full, 15));
    let kept: Choices = serde_json::from_str(r#"{"format":"gif","rate":"twenty"}"#).unwrap();
    assert_eq!((kept.format, kept.size, kept.rate), (Format::Gif, GifSize::Full, GifRate::Twenty));
    assert_eq!(serde_json::from_str::<Choices>(&serde_json::to_string(&kept).unwrap()).unwrap(), kept);
}

/// SC-REQ-1149: as many as were chosen, each where it is in the film.
#[test]
fn a_gif_keeps_the_time_of_its_film() {
    for (film, gif) in [(30, GifRate::Ten), (30, GifRate::Fifteen), (30, GifRate::Twenty), (60, GifRate::Fifteen)] {
        for off in [-3_000_i64, 0, 3_000] {
            let mut beat = Beat::new(gif);
            let mut taken = Vec::new();
            for n in 0..film * 20 {
                let at = (n * SECOND).div_ceil(film).saturating_add_signed(off);
                if let Some(begins) = beat.take(at) {
                    let film = at as f64 / SECOND as f64;
                    assert!((begins as f64 / 100. - film).abs() < 0.04, "{film} {begins}");
                    taken.push(begins);
                }
            }
            assert_eq!(taken.len() as u32, 20 * gif.per_second(), "{film} {gif:?}");
            assert_eq!(taken[0], 0);
            assert!(taken.windows(2).all(|two| two[1] - two[0] >= 5));
        }
    }
    // Nothing is made up where the film has less.
    let mut beat = Beat::new(GifRate::Twenty);
    let begins: Vec<_> = (0..20).filter_map(|n| beat.take(n * SECOND / 4)).collect();
    assert_eq!(begins, (0..20).map(|n| n * 25).collect::<Vec<_>>());
    // After a gap each has the time it has in the film, and is there long enough.
    let of = |ms: &[u64]| {
        let mut beat = Beat::new(GifRate::Ten);
        ms.iter().filter_map(|ms| beat.take(ms * SECOND / 1000)).collect::<Vec<_>>()
    };
    assert_eq!(of(&[0, 367, 733, 860]), [0, 37, 70, 86]);
    assert_eq!(of(&[0, 195, 200, 300]), [0, 20, 22, 30]);
    assert_eq!(Beat::end(10 * SECOND + SECOND / 30, 993), 1003);
    assert_eq!(Beat::end(SECOND, 100), 102);
}

/// SC-REQ-1150, SC-EDGE-1121.
#[test]
fn a_gif_is_called_as_its_film() {
    let names = |film: &str| gif_names(film).take(2).collect::<Vec<_>>();
    assert_eq!(names("錄屏 20260102-030405.mp4"), ["錄屏 20260102-030405.gif", "錄屏 20260102-030405 (2).gif"]);
    assert_eq!(names("錄屏 20260102-030405 (3).mp4")[0], "錄屏 20260102-030405 (3).gif");
    // Half of one is found again by the next helper.
    for film in name().finished().take(3).chain(name().working().take(1)) {
        let scratch = FilmName::of(&film).unwrap().scratch().next().unwrap();
        assert_eq!(Left::of(&scratch), Some(Left::Scratch));
        for gif in names(&film) {
            assert_eq!(Left::of(&gif), None);
        }
    }
    assert_eq!(FilmName::of("holiday.mp4"), None);
}

/// SC-REQ-1147, 1151.
#[test]
fn the_end_of_a_gif_is_told() {
    let sizes = [0, 1, 52 << 10, 104_857, 104_858, 1 << 20, 3_355_443, 10_433_331, 10_433_332, 84 << 20];
    let told = ["0 KB", "1 KB", "52 KB", "103 KB", "0.1 MB", "1.0 MB", "3.2 MB", "9.9 MB", "10 MB", "84 MB"];
    assert_eq!(sizes.map(size_text), told.map(str::to_owned));
    let of = |ended| made_text(ended, "a.gif", 3 << 20);
    assert!(of(Ended::Finished).contains("a.gif") && of(Ended::Finished).contains("3.0 MB"));
    assert_ne!(of(Ended::DiskLow), of(Ended::Finished));
    let all = [Unmade::Cancelled, Unmade::DiskLow, Unmade::FileFull, Unmade::Write, Unmade::Read];
    // Also why the recording stopped, if that is not told yet.
    let ends = [Ended::Finished, Ended::Displays];
    let mut texts: Vec<_> = ends.iter().flat_map(|ended| all.map(|why| why.text(*ended, "a.mp4"))).collect();
    assert!(texts.iter().all(|text| text.contains("a.mp4")));
    texts.sort();
    texts.dedup();
    assert_eq!(texts.len(), 2 * all.len());
    assert!(making_text(42, 5 << 20).contains("42%"));
    let both = both_text(&of(Ended::Finished), "a.mp4");
    assert!(both.contains("a.gif") && both.contains("a.mp4"));
}

fn pixels(bgra: &[u8]) -> Vec<Pixel> {
    bgra.as_chunks::<4>().0.iter().map(|[b, g, r, _]| [*r, *g, *b, 0]).collect()
}

/// SC-REQ-1149: the colours of the film, whatever a decoder puts beside them.
#[test]
fn a_picture_comes_back_from_the_film_as_it_was() {
    let (width, height) = (6, 4);
    let colors = [[0, 0, 0, 255], [255, 255, 255, 255], [40, 60, 220, 255], [30, 200, 40, 255], [230, 90, 20, 255], [128; 4]];
    for color in colors {
        let picture = color.repeat(width * height);
        let mut film = Vec::new();
        nv12(&picture, width, height, &mut film);
        // With columns and rows that are not to be seen.
        let (pitch, rows) = (16, 8);
        let mut data = vec![77; pitch * rows * 3 / 2];
        for y in 0..height {
            data[y * pitch..][..width].copy_from_slice(&film[y * width..][..width]);
        }
        for y in 0..height / 2 {
            data[(rows + y) * pitch..][..width].copy_from_slice(&film[(height + y) * width..][..width]);
        }
        let mut out = Vec::new();
        Nv12 { data: &data, pitch, rows }.pixels((width, height), &mut out).unwrap();
        for (now, was) in out.iter().zip(pixels(&picture)) {
            assert!((0..3).all(|n| now[n].abs_diff(was[n]) <= 2), "{now:?} {was:?}");
        }
        let too_little = Nv12 { data: &data[..pitch * rows + pitch], pitch, rows };
        assert_eq!(too_little.pixels((width, height), &mut out), None);
        assert_eq!(Nv12 { data: &data, pitch, rows }.pixels((18, height), &mut out), None);
    }
}

#[test]
fn a_smaller_picture_has_the_mean_of_what_it_covers() {
    let grey = |n: u8| [n, n, n, 0];
    let mut out = Vec::new();
    let picture: Vec<_> = [0, 100, 200, 100, 50, 50, 10, 30].map(grey).to_vec();
    Scale::new((4, 2), (2, 1)).apply(&picture, &mut out);
    assert_eq!(out, [grey(50), grey(85)]);
    // A pixel can belong to two.
    Scale::new((4, 1), (3, 1)).apply(&picture[..4], &mut out);
    assert_eq!(out, [grey(25), grey(150), grey(125)]);
    assert!(!Scale::new((4, 2), (4, 2)).changes());
    let even = vec![[200, 7, 90, 0]; 1919 * 13];
    for size in GifSize::ALL {
        let (w, h) = size.of((1919, 13));
        let (w, h) = (w as usize, h as usize);
        Scale::new((1919, 13), (w, h)).apply(&even, &mut out);
        assert!(out.len() == w * h && out.iter().all(|pixel| *pixel == even[0]));
    }
}

/// Lays the parts over each other, as a program does that shows a GIF.
fn lay(part: &Part, width: usize, shown: &mut [Pixel]) {
    assert!(part.colors.len().is_multiple_of(3) && part.colors.len() <= 768);
    for (row, y) in part.indices.chunks_exact(part.width).zip(part.top..) {
        for (index, x) in row.iter().zip(part.left..) {
            if Some(*index) != part.clear {
                let [r, g, b] = part.colors.as_chunks::<3>().0[usize::from(*index)];
                shown[y * width + x] = [r, g, b, 0];
            }
        }
    }
    assert_eq!(part.indices.len(), part.width * part.height);
}

#[test]
fn only_what_changed_is_in_the_next_picture() {
    let (width, height) = (40, 30);
    let mut picture = vec![[250, 250, 250, 0]; width * height];
    picture[5] = [200, 10, 10, 0];
    let mut changes = Changes::new((width, height));
    let mut shown = vec![[0; 4]; width * height];
    let first = changes.next(&picture).unwrap();
    assert_eq!((first.width, first.height, first.clear), (width, height, None));
    lay(&first, width, &mut shown);
    assert_eq!(shown, picture);
    assert_eq!(changes.next(&picture), None);
    // What an encoder does to a picture that is still.
    let noisy: Vec<_> = picture.iter().map(|p| [p[0] - 2, p[1], p[2].saturating_sub(1), 0]).collect();
    assert_eq!(changes.next(&noisy), None);
    // It does not add up.
    let worse: Vec<_> = picture.iter().map(|p| [p[0] - 4, p[1], p[2], 0]).collect();
    assert!(changes.next(&worse).is_some());
    let mut changes = Changes::new((width, height));
    changes.next(&picture);
    picture[10 * width + 7] = [1, 2, 3, 0];
    picture[12 * width + 4] = [9, 200, 3, 0];
    let part = changes.next(&picture).unwrap();
    assert_eq!((part.left, part.top, part.width, part.height), (4, 10, 4, 3));
    lay(&part, width, &mut shown);
    assert_eq!(shown, picture);
    assert_eq!(changes.next(&picture), None);
}

#[test]
fn a_film_with_too_little_in_it_is_refused() {
    let of = |pitch, rows, size| Nv12 { data: &[0; 2], pitch, rows }.pixels(size, &mut Vec::new());
    assert_eq!(of(2, usize::MAX / 2 + 1, (2, 1)), None);
    assert_eq!(of(usize::MAX, 1, (usize::MAX, 1)), None);
    assert_eq!(of(2, 1, (2, 1)), None);
}

/// SC-REQ-1149: a white screen with more pixels than fit in 32 bits stays white.
#[test]
fn a_large_even_picture_keeps_its_colour() {
    let (width, height) = (4_200, 4_100);
    let part = Changes::new((width, height)).next(&vec![[255, 255, 255, 0]; width * height]).unwrap();
    assert_eq!(part.colors, [255; 3]);
}

/// SC-REQ-1149: with more colours than there is room for, each is near.
#[test]
fn many_colours_become_the_nearest_few() {
    let (width, height) = (256, 128);
    let of = |x: usize, y: usize| [x as u8, (y * 2) as u8, (x ^ y) as u8, 0];
    let mut picture: Vec<_> = (0..height).flat_map(|y| (0..width).map(move |x| of(x, y))).collect();
    // A small thing with a colour of its own keeps it.
    let small = [255, 0, 255, 0];
    for y in 0..3 {
        picture[y * width..][..3].fill(small);
    }
    let mut shown = vec![[0; 4]; width * height];
    let part = Changes::new((width, height)).next(&picture).unwrap();
    assert!(part.colors.len() > 240 * 3);
    lay(&part, width, &mut shown);
    let off = |(a, b): (&Pixel, &Pixel)| (0..3).map(|n| u64::from(a[n].abs_diff(b[n])).pow(2)).sum::<u64>();
    let mean = shown.iter().zip(&picture).map(off).sum::<u64>() / picture.len() as u64 / 3;
    assert!(mean < 150, "{mean}");
    assert!(shown[0].iter().zip(small).all(|(a, b)| a.abs_diff(b) < 30), "{:?}", shown[0]);
    // All of them, where they are few.
    let few: Vec<_> = (0..width * height).map(|n| [(n % 16 * 16) as u8, (n % 15 * 16) as u8, 0, 0]).collect();
    let part = Changes::new((width, height)).next(&few).unwrap();
    lay(&part, width, &mut shown);
    assert_eq!(shown, few);
}
