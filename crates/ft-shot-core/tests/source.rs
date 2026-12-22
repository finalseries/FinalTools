//! 09: telling formats apart, complete files, orientation and jobs.
use ft_shot_core::source::{
    eight_bits,
    format::{choose, plan, Plan},
    scan::{gif, jpeg, png, Facts},
    sniff, Error, Jobs, Kind, Orientation, Pixels, Stage, HEAD, MAX_SIDE,
};

fn crc(bytes: &[u8]) -> u32 {
    let mut crc = !0u32;
    for byte in bytes {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            crc = if crc & 1 == 1 {
                crc >> 1 ^ 0xedb8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

fn chunk(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let named = [kind, body].concat();
    let len = (body.len() as u32).to_be_bytes();
    [&len[..], &named, &crc(&named).to_be_bytes()].concat()
}

fn header(depth: u8) -> Vec<u8> {
    let body = [
        &3u32.to_be_bytes()[..],
        &2u32.to_be_bytes(),
        &[depth, 6, 0, 0, 0],
    ]
    .concat();
    chunk(b"IHDR", &body)
}

fn png_file(depth: u8, more: &[Vec<u8>]) -> Vec<u8> {
    let mut file = b"\x89PNG\r\n\x1a\n".to_vec();
    file.extend(header(depth));
    file.extend(more.concat());
    file.extend(chunk(b"IDAT", &[1, 2, 3]));
    file.extend(chunk(b"IEND", &[]));
    file
}

fn segment(marker: u8, body: &[u8]) -> Vec<u8> {
    let len = (body.len() as u16 + 2).to_be_bytes();
    [&[0xff, marker][..], &len, body].concat()
}

fn frame(depth: u8, height: u16, components: u8) -> Vec<u8> {
    let [h, l] = height.to_be_bytes();
    let mut body = vec![depth, h, l, 0, 3, components];
    body.extend([1, 0x11, 0].repeat(components.into()));
    body
}

fn jpeg_file(before: &[Vec<u8>], frame: Vec<u8>) -> Vec<u8> {
    let mut file = vec![0xff, 0xd8];
    file.extend(before.concat());
    file.extend(frame);
    // A stuffed 0xff, a restart, then a second scan after fill bytes.
    file.extend(segment(0xda, &[1, 1, 0, 0, 63, 0]));
    file.extend([5, 0xff, 0, 6, 0xff, 0xd0, 7, 0xff, 0xff]);
    file.extend(segment(0xda, &[1, 1, 0, 0, 63, 0]));
    file.extend([8, 9, 0xff, 0xd9]);
    file
}

fn gif_file() -> Vec<u8> {
    let mut file = b"GIF89a\x03\0\x02\0\x80\0\0".to_vec();
    file.extend([0; 6]);
    file.extend([0x21, 0xf9, 4, 1, 0, 0, 0, 0]);
    let local = [0x2c, 1, 0, 1, 0, 1, 0, 1, 0, 0x81];
    file.extend(local);
    file.extend([0; 12]);
    file.extend([2, 2, 0x4c, 1, 0]);
    file.extend([0x2c, 0, 0, 0, 0, 1, 0, 1, 0, 0, 2, 2, 0x4c, 1, 0, 0x3b]);
    file
}

/// A TIFF block with one directory.
fn tiff(big: bool, entries: &[(u16, u16, u32, u16)]) -> Vec<u8> {
    let short = |v: u16| {
        if big {
            v.to_be_bytes()
        } else {
            v.to_le_bytes()
        }
    };
    let long = |v: u32| {
        if big {
            v.to_be_bytes()
        } else {
            v.to_le_bytes()
        }
    };
    let mut out = if big { b"MM\0*" } else { b"II*\0" }.to_vec();
    out.extend(long(8));
    out.extend(short(entries.len() as u16));
    for &(tag, kind, count, value) in entries {
        out.extend(short(tag));
        out.extend(short(kind));
        out.extend(long(count));
        out.extend(short(value));
        out.extend([0, 0]);
    }
    out
}

fn turned(value: u16) -> Vec<u8> {
    tiff(true, &[(0x0112, 3, 1, value)])
}

fn exif(tiff: &[u8]) -> Vec<u8> {
    segment(0xe1, &[b"Exif\0\0", tiff].concat())
}

fn facts(deep: bool, orientation: u16) -> Facts {
    Facts {
        width: 3,
        height: 2,
        deep,
        orientation: Orientation::new(orientation).unwrap(),
    }
}

#[test]
fn contents_alone_decide_the_format() {
    assert_eq!(crc(b"IEND"), 0xae42_6082);
    let mut bmp = b"BM".to_vec();
    bmp.extend([0; 12]);
    bmp.extend(40u32.to_le_bytes());
    for (file, kind) in [
        (png_file(8, &[]), Kind::Png),
        (jpeg_file(&[], segment(0xc0, &frame(8, 2, 3))), Kind::Jpeg),
        (gif_file(), Kind::Gif),
        (b"GIF87a".to_vec(), Kind::Gif),
        (bmp, Kind::Bmp),
    ] {
        assert_eq!(sniff(&file[..file.len().min(HEAD)]), Some(kind));
    }
    for other in [
        &b""[..],
        b"B",
        b"BM",
        b"BMW is a car maker, not a bitmap.",
        b"RIFF\x24\0\0\0WEBPVP8 ....",
        b"II*\0\x08\0\0\0..........",
        b"MZ\x90\0..............",
        b"GIF88a............",
        b"\x89PNG\n\x1a\n...........",
    ] {
        assert_eq!(sniff(other), None);
    }
}

#[test]
fn a_file_cut_anywhere_is_damaged_and_extra_bytes_do_not_matter() {
    let thumbnail = [&tiff(false, &[(0x0112, 3, 1, 6)])[..], &[0xff, 0xd9]].concat();
    type Scan = fn(&[u8]) -> Result<Facts, Error>;
    for (scan, file, expected) in [
        (png as Scan, png_file(8, &[]), facts(false, 1)),
        // The end marker of a thumbnail is not that of the file.
        (
            jpeg as Scan,
            jpeg_file(&[exif(&thumbnail)], segment(0xc2, &frame(8, 2, 3))),
            facts(false, 6),
        ),
        (gif as Scan, gif_file(), facts(false, 1)),
    ] {
        assert_eq!(scan(&file), Ok(expected));
        let longer = [&file[..], b"\xff\xd8 more"].concat();
        assert_eq!(scan(&longer), Ok(expected));
        for end in 0..file.len() {
            assert_eq!(scan(&file[..end]), Err(Error::Damaged), "{end}");
        }
    }
}

#[test]
fn png_chunks_that_matter_must_be_intact() {
    assert_eq!(png(&png_file(16, &[])), Ok(facts(true, 1)));
    for depth in [1, 2, 4, 8] {
        assert_eq!(png(&png_file(depth, &[])), Ok(facts(false, 1)));
    }
    let good = png_file(8, &[chunk(b"tEXt", b"note")]);
    let broken = |from_end: usize| {
        let mut file = good.clone();
        let at = file.len() - from_end;
        file[at] ^= 1;
        png(&file)
    };
    assert_eq!(broken(1), Err(Error::Damaged));
    let mut size = good.clone();
    size[19] ^= 1;
    assert_eq!(png(&size), Err(Error::Damaged));
    // The checksum of a note, which says nothing about the pixels.
    let note = good.windows(4).position(|w| w == b"note").unwrap();
    let mut noted = good.clone();
    noted[note + 5] ^= 1;
    assert_eq!(png(&noted), Ok(facts(false, 1)));
    let two_headers = png_file(8, &[header(8)]);
    assert_eq!(png(&two_headers), Err(Error::Damaged));
    let mut full_end = good[..good.len() - 12].to_vec();
    full_end.extend(chunk(b"IEND", &[0]));
    assert_eq!(png(&full_end), Err(Error::Damaged));
    let no_data = [&good[..33], &chunk(b"IEND", &[])].concat();
    assert_eq!(png(&no_data), Err(Error::Damaged));
}

#[test]
fn jpeg_variants_that_are_not_decoded_are_unsupported() {
    for components in [1, 3, 4] {
        for marker in [0xc0, 0xc1, 0xc2] {
            let file = jpeg_file(&[], segment(marker, &frame(8, 2, components)));
            assert_eq!(jpeg(&file), Ok(facts(false, 1)));
        }
    }
    for marker in [0xc3, 0xc5, 0xc6, 0xc7, 0xc9, 0xca, 0xcb, 0xcd, 0xce, 0xcf] {
        let file = jpeg_file(&[], segment(marker, &frame(8, 2, 3)));
        assert_eq!(jpeg(&file), Err(Error::Unsupported));
    }
    for (depth, height, components) in [(12, 2, 3), (8, 0, 3), (8, 2, 2)] {
        let file = jpeg_file(&[], segment(0xc1, &frame(depth, height, components)));
        assert_eq!(jpeg(&file), Err(Error::Unsupported));
    }
    let good = segment(0xc0, &frame(8, 2, 3));
    for before in [
        good.clone(),
        vec![0],
        vec![0xff, 0xd9],
        vec![0xff, 0xe0, 0, 1],
    ] {
        assert_eq!(
            jpeg(&jpeg_file(&[before], good.clone())),
            Err(Error::Damaged)
        );
    }
    assert_eq!(jpeg(&jpeg_file(&[], Vec::new())), Err(Error::Damaged));
}

#[test]
fn gif_needs_a_frame_and_a_screen() {
    let good = gif_file();
    let mut narrow = good.clone();
    narrow[6] = 0;
    let empty = [&good[..19], &[0x3b]].concat();
    let unknown = [&good[..19], &[0x99]].concat();
    for file in [narrow, empty, unknown] {
        assert_eq!(gif(&file), Err(Error::Damaged));
    }
}

#[test]
fn orientation_is_read_from_both_formats_and_ignored_unless_valid() {
    let both = |tiff: &[u8]| {
        let from_png = png(&png_file(8, &[chunk(b"eXIf", tiff)])).unwrap();
        let file = jpeg_file(&[exif(tiff)], segment(0xc0, &frame(8, 2, 3)));
        let from_jpeg = jpeg(&file).unwrap();
        assert_eq!(from_png, from_jpeg);
        from_png.orientation.value()
    };
    for value in 1..=8 {
        for big in [false, true] {
            let entries = [(0x010f, 2, 4, 0), (0x0112, 3, 1, value)];
            assert_eq!(u16::from(both(&tiff(big, &entries))), value);
        }
    }
    for invalid in [
        turned(0),
        turned(9),
        turned(u16::MAX),
        tiff(true, &[(0x0112, 4, 1, 6)]),
        tiff(true, &[(0x0112, 3, 2, 6)]),
        tiff(true, &[(0x0112, 3, 1, 6), (0x0112, 3, 1, 6)]),
        tiff(true, &[]),
        turned(6)[..17].to_vec(),
        // Cut after the value, and within an entry that follows it.
        turned(6)[..20].to_vec(),
        tiff(true, &[(0x0112, 3, 1, 6), (0x0132, 2, 1, 0)])[..30].to_vec(),
        b"MM\0*\xff\xff\xff\xff".to_vec(),
        b"MM".to_vec(),
        b"XX\0*\0\0\0\x08".to_vec(),
        Vec::new(),
    ] {
        assert_eq!(both(&invalid), 1);
    }
    // Two blocks, and one whose checksum is wrong.
    let block = chunk(b"eXIf", &turned(6));
    let twice = png(&png_file(8, &[block.clone(), block.clone()]));
    assert_eq!(twice, Ok(facts(false, 1)));
    let mut bad = block;
    *bad.last_mut().unwrap() ^= 1;
    assert_eq!(png(&png_file(8, &[bad])), Ok(facts(false, 1)));
    let twice = [exif(&turned(6)), exif(&turned(6))];
    let twice = jpeg(&jpeg_file(&twice, segment(0xc0, &frame(8, 2, 3))));
    assert_eq!(twice, Ok(facts(false, 1)));
}

#[test]
fn each_orientation_is_turned_upright() {
    let picture = |width: u32, letters: &str| {
        let letters = letters.replace('/', "");
        let bgra: Vec<u8> = letters.bytes().flat_map(|c| [c, 1, 2, c / 2]).collect();
        let height = letters.len() as u32 / width;
        Pixels::new(width, height, bgra, true).unwrap()
    };
    for (value, width, expected) in [
        (1, 3, "abc/def/ghi/jkl"),
        (2, 3, "cba/fed/ihg/lkj"),
        (3, 3, "lkj/ihg/fed/cba"),
        (4, 3, "jkl/ghi/def/abc"),
        (5, 4, "adgj/behk/cfil"),
        (6, 4, "jgda/kheb/lifc"),
        (7, 4, "lifc/kheb/jgda"),
        (8, 4, "cfil/behk/adgj"),
    ] {
        let orientation = Orientation::new(value).unwrap();
        let upright = picture(3, "abc/def/ghi/jkl").upright(orientation);
        assert!(upright.unwrap() == picture(width, expected), "{value}");
    }
    // The middle row of an odd height stays.
    let flipped = picture(1, "a/b/c").upright(Orientation::new(4).unwrap());
    assert!(flipped.unwrap() == picture(1, "c/b/a"));
}

#[test]
fn sixteen_bits_become_the_nearest_of_eight() {
    for value in 0..=u16::MAX {
        let exact = (f64::from(value) / 257.0).round();
        assert_eq!(f64::from(eight_bits(value)), exact);
    }
}

#[test]
fn a_picture_needs_every_pixel_and_never_shows_them_in_debug_output() {
    let picture = Pixels::new(1, 2, vec![0xab; 8], false).unwrap();
    assert_eq!(format!("{picture:?}"), "Pixels(1x2)");
    for (width, height, len) in [(0, 1, 0), (1, 0, 0), (1, 2, 7), (1, 2, 9), (2, 2, 8)] {
        let picture = Pixels::new(width, height, vec![0; len], false);
        assert_eq!(picture.unwrap_err(), Error::Damaged);
    }
    let long = Pixels::new(MAX_SIDE + 1, 1, Vec::new(), false);
    assert_eq!(long.unwrap_err(), Error::OutOfMemory);
}

/// The orders Windows was measured to list, by what the source placed.
#[test]
fn the_format_the_source_placed_is_read() {
    let both = |v5_placed| Some(Plan::DibThenV5 { v5_placed });
    for (listed, expected) in [
        (&[8, 2, 17][..], both(false)),
        (&[17, 2, 8], Some(Plan::V5)),
        (&[2, 8, 17], both(false)),
        (&[8, 17, 2], Some(Plan::V5)),
        (&[17, 8, 2], Some(Plan::V5)),
        (&[2, 17, 8], both(true)),
        (&[13, 49_161, 8, 2, 17, 1], both(false)),
        (&[17], Some(Plan::V5)),
        (&[8], both(false)),
        (&[], None),
        (&[13, 1, 7, 16], None),
        (&[15, 49_158], None),
    ] {
        assert_eq!(plan(listed), expected, "{listed:?}");
    }
}

#[test]
fn a_synthesized_v5_is_used_only_if_it_declares_alpha() {
    let dib = |size: u32, alpha: u32, pixel: u32| {
        let mut words = vec![size, 1, 1, 1 | 32 << 16, 3, 0, 0, 0, 0, 0];
        words.extend([0x00ff_0000, 0xff00, 0xff, alpha]);
        words.resize(size as usize / 4, 0);
        if size == 40 {
            words.extend([0x00ff_0000, 0xff00, 0xff]);
        }
        words.push(pixel);
        words
            .iter()
            .flat_map(|w| w.to_le_bytes())
            .collect::<Vec<_>>()
    };
    let plain = dib(40, 0, 0x8001_0203);
    let clear = dib(124, 0xff00_0000, 0x8004_0506);
    let opaque = dib(124, 0, 0x8007_0809);
    let chosen = |v5: Option<&[u8]>, placed| {
        let pixels = choose(&plain, v5, placed).unwrap();
        <[u8; 4]>::try_from(pixels.bgra()).unwrap()
    };
    assert_eq!(chosen(None, false), [3, 2, 1, 0xff]);
    assert_eq!(chosen(Some(&opaque), false), [3, 2, 1, 0xff]);
    assert_eq!(chosen(Some(&clear), false), [6, 5, 4, 0x80]);
    assert_eq!(chosen(Some(&opaque), true), [9, 8, 7, 0xff]);
    // A V5 that Windows made but cannot be read does not hide the DIB.
    assert_eq!(chosen(Some(&clear[..100]), false), [3, 2, 1, 0xff]);
    assert!(choose(&plain[..40], None, false).is_err());
}

#[test]
fn each_stage_has_its_own_limit_and_late_results_are_void() {
    let mut jobs = Jobs::default();
    assert!(!jobs.active());
    let first = jobs.start("first", Stage::Opening, 0).unwrap();
    let second = jobs.start("second", Stage::Opening, 10).unwrap();
    assert_ne!(first, second);
    assert_eq!(jobs.expire(999), None);
    // Opened after 900 ms, and the source then takes up to three seconds.
    assert!(jobs.enter(second, Stage::Reading, 900));
    assert_eq!(jobs.expire(1000), Some((first, Stage::Opening)));
    assert_eq!(jobs.finish(first), None);
    assert!(!jobs.enter(first, Stage::Reading, 1000));
    assert_eq!(jobs.expire(3899), None);
    assert_eq!(jobs.expire(3900), Some((second, Stage::Reading)));
    assert!(!jobs.active());

    let file = jobs.start("file", Stage::Loading, 5000).unwrap();
    // Slow is not stuck.
    for now in [34_999, 64_998, 94_997] {
        assert_eq!(jobs.expire(now), None);
        assert!(jobs.enter(file, Stage::Loading, now));
    }
    assert!(jobs.enter(file, Stage::Decoding, 95_000));
    assert_eq!(jobs.expire(u64::MAX), None);
    assert_eq!(jobs.finish(file), Some("file"));
    assert_eq!(jobs.finish(file), None);

    let stuck = jobs.start("stuck", Stage::Loading, 0).unwrap();
    assert_eq!(jobs.expire(30_000), Some((stuck, Stage::Loading)));
    let ending = jobs.start("ending", Stage::Decoding, 0).unwrap();
    jobs.cancel_all();
    assert_eq!(jobs.finish(ending), None);
    assert!(!jobs.active());
}
