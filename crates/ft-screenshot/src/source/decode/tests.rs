use super::*;
use image::{
    codecs::{gif::GifEncoder, jpeg::JpegEncoder, png::PngEncoder},
    ExtendedColorType, Frame, ImageEncoder, RgbaImage,
};

fn encoded(bytes: &[u8], width: u32, height: u32, colour: ExtendedColorType) -> Vec<u8> {
    let mut file = Vec::new();
    PngEncoder::new(&mut file)
        .write_image(bytes, width, height, colour)
        .unwrap();
    file
}

fn picture() -> RgbaImage {
    RgbaImage::from_fn(40, 30, |x, y| {
        image::Rgba([(x * 6) as u8, (y * 8) as u8, (x ^ y) as u8, 255])
    })
}

fn jpeg_file() -> Vec<u8> {
    let rgb = image::DynamicImage::ImageRgba8(picture()).into_rgb8();
    let mut file = Vec::new();
    JpegEncoder::new_with_quality(&mut file, 90)
        .write_image(&rgb, 40, 30, ExtendedColorType::Rgb8)
        .unwrap();
    file
}

fn gif_file(frames: &[Frame]) -> Vec<u8> {
    let mut file = Vec::new();
    GifEncoder::new(&mut file)
        .encode_frames(frames.iter().cloned())
        .unwrap();
    file
}

fn one_gif() -> Vec<u8> {
    gif_file(&[Frame::new(picture())])
}

fn crc(bytes: &[u8]) -> u32 {
    !bytes.iter().fold(!0, |mut crc, &byte| {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xedb8_8320 * (crc & 1));
        }
        crc
    })
}

/// Rows as given, each with its filter byte, in an uncompressed stream.
fn raw_png(
    (width, height): (u32, u32),
    depth: u8,
    colour: u8,
    extra: &[(&[u8; 4], &[u8])],
    rows: &[u8],
) -> Vec<u8> {
    let mut header = [width.to_be_bytes(), height.to_be_bytes()].concat();
    header.extend([depth, colour, 0, 0, 0]);
    let (mut a, mut b) = (1u32, 0u32);
    for &byte in rows {
        a = (a + u32::from(byte)) % 65521;
        b = (b + a) % 65521;
    }
    let len = rows.len() as u16;
    let mut data = vec![0x78, 1, 1];
    data.extend(len.to_le_bytes());
    data.extend((!len).to_le_bytes());
    data.extend(rows);
    data.extend((b << 16 | a).to_be_bytes());
    let mut file = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut chunk = |kind: &[u8; 4], body: &[u8]| {
        let named = [kind, body].concat();
        file.extend((body.len() as u32).to_be_bytes());
        file.extend(&named);
        file.extend(crc(&named).to_be_bytes());
    };
    chunk(b"IHDR", &header);
    for (kind, body) in extra {
        chunk(kind, body);
    }
    chunk(b"IDAT", &data);
    chunk(b"IEND", b"");
    file
}

/// 8x8 with every sample at 128. `transform`: that of an Adobe marker.
fn flat_jpeg(components: u8, transform: Option<u8>) -> Vec<u8> {
    let mut file = vec![0xff, 0xd8];
    let mut segment = |marker: u8, body: &[u8]| {
        file.extend([0xff, marker]);
        file.extend((body.len() as u16 + 2).to_be_bytes());
        file.extend(body);
    };
    if let Some(transform) = transform {
        segment(
            0xee,
            &[b"Adobe\0\x64\0\0\0\0".as_slice(), &[transform]].concat(),
        );
    }
    segment(0xdb, &[[0].as_slice(), &[1; 64]].concat());
    let mut frame = vec![8, 0, 8, 0, 8, components];
    let mut scan = vec![components];
    for id in 1..=components {
        frame.extend([id, 0x11, 0]);
        scan.extend([id, 0]);
    }
    segment(0xc0, &frame);
    // One code of one bit each: no difference, and the end of a block.
    for table in [0x00, 0x10] {
        let mut codes = [0; 18];
        (codes[0], codes[1]) = (table, 1);
        segment(0xc4, &codes);
    }
    scan.extend([0, 63, 0]);
    segment(0xda, &scan);
    // Two zero bits for each block, then ones.
    file.push((0xff_u16 >> (2 * components)) as u8);
    file.extend([0xff, 0xd9]);
    file
}

fn bgra(file: &[u8]) -> Vec<u8> {
    decode(file).unwrap().into_bgra()
}

#[test]
fn every_png_colour_type_has_its_pixels_and_its_transparency() {
    use ExtendedColorType::*;
    for (colour, bytes, expected) in [
        (
            Rgba8,
            vec![1, 2, 3, 4, 5, 6, 7, 0],
            [3, 2, 1, 4, 7, 6, 5, 0],
        ),
        (Rgb8, vec![1, 2, 3, 5, 6, 7], [3, 2, 1, 255, 7, 6, 5, 255]),
        (L8, vec![9, 200], [9, 9, 9, 255, 200, 200, 200, 255]),
        (La8, vec![9, 1, 200, 0], [9, 9, 9, 1, 200, 200, 200, 0]),
    ] {
        let pixels = decode(&encoded(&bytes, 2, 1, colour)).unwrap();
        assert_eq!((pixels.width(), pixels.height()), (2, 1));
        assert_eq!(pixels.bgra(), expected, "{colour:?}");
        assert!(!pixels.reduced());
    }
    // Four colours of two bits. The second one is half transparent.
    let palette = [10, 11, 12, 20, 21, 22, 30, 31, 32, 40, 41, 42];
    let extra: [(&[u8; 4], &[u8]); 2] = [(b"PLTE", &palette), (b"tRNS", &[255, 128])];
    let indexed = raw_png((3, 1), 2, 3, &extra, &[0, 0b01_10_00_00]);
    let expected = [22, 21, 20, 128, 32, 31, 30, 255, 12, 11, 10, 255];
    assert_eq!(bgra(&indexed), expected);
    // Black is declared transparent.
    let grey = raw_png((2, 1), 1, 0, &[(b"tRNS", &[0, 0])], &[0, 0b0100_0000]);
    assert_eq!(bgra(&grey), [0, 0, 0, 0, 255, 255, 255, 255]);
}

#[test]
fn sixteen_bits_become_the_nearest_eight_and_say_so() {
    // 0x0181 is 1.498 of 255, and 0x0182 is 1.502.
    let row = [0, 0x01, 0x81, 0x01, 0x82, 0xff, 0xff, 0x80, 0x00];
    let pixels = decode(&raw_png((1, 1), 16, 6, &[], &row)).unwrap();
    assert_eq!(pixels.bgra(), [255, 2, 1, 128]);
    assert!(pixels.reduced());
    let pixels = decode(&raw_png((1, 1), 16, 0, &[], &[0, 0xff, 0xff])).unwrap();
    assert_eq!(pixels.bgra(), [255; 4]);
    assert!(pixels.reduced());
}

#[test]
fn every_jpeg_colour_model_is_decoded() {
    let decoded = decode(&jpeg_file()).unwrap();
    assert_eq!((decoded.width(), decoded.height()), (40, 30));
    let expected = picture();
    for (got, wanted) in decoded.bgra().chunks(4).zip(expected.pixels()) {
        let wanted = [wanted[2], wanted[1], wanted[0]];
        let far = got.iter().zip(wanted).any(|(a, b)| a.abs_diff(b) > 40);
        assert!(!far && got[3] == 255);
    }
    let grey = [128, 128, 128, 255].repeat(64);
    for (components, transform) in [(1, None), (3, None), (3, Some(0)), (3, Some(1))] {
        let file = flat_jpeg(components, transform);
        assert!(bgra(&file) == grey, "{components} {transform:?}");
    }
    // Half of each ink, and half black on top.
    for transform in [None, Some(0), Some(2)] {
        let pixels = bgra(&flat_jpeg(4, transform));
        let pixel: &[u8] = &pixels[..4];
        let near = |v: u8| v.abs_diff(64) <= 1;
        assert!(pixel[..3].iter().all(|&v| near(v)), "{pixel:?}");
        assert_eq!(pixel[3], 255);
    }
}

#[test]
fn a_gif_shows_its_first_frame_on_the_whole_screen() {
    let frame = |v| Frame::new(RgbaImage::from_pixel(4, 2, image::Rgba([v, 0, 0, 255])));
    let file = gif_file(&[frame(250), frame(10), frame(20)]);
    assert_eq!(bgra(&file), [0, 0, 250, 255].repeat(8));
    // A single pixel at (2, 1) of 4x2, in the second of two colours.
    let mut small = b"GIF89a\x04\0\x02\0\x80\0\0".to_vec();
    small.extend([1, 2, 3, 40, 50, 60]);
    small.extend([0x2c, 2, 0, 1, 0, 1, 0, 1, 0, 0]);
    // Codes of three bits: clear, 1, end.
    small.extend([2, 2, 0b01_001_100, 0b1, 0, 0x3b]);
    let mut expected = [0; 32];
    expected[24..28].copy_from_slice(&[60, 50, 40, 255]);
    assert_eq!(bgra(&small), expected);
}

#[test]
fn a_file_cut_anywhere_is_damaged_and_never_a_partial_picture() {
    for (name, file) in [
        ("png", encoded(&picture(), 40, 30, ExtendedColorType::Rgba8)),
        ("jpeg", jpeg_file()),
        ("gif", one_gif()),
    ] {
        let whole = bgra(&file);
        // Any extra bytes at the end do not matter.
        assert!(bgra(&[&file, b"extra".as_slice()].concat()) == whole);
        for end in 18..file.len() {
            assert_eq!(decode(&file[..end]), Err(Error::Damaged), "{name} {end}");
        }
    }
}

#[test]
fn damage_within_the_pixels_of_a_png_is_found() {
    let file = encoded(&picture(), 40, 30, ExtendedColorType::Rgba8);
    let data = file.windows(4).position(|w| w == b"IDAT").unwrap() + 4;
    for at in (data + 2..file.len() - 16).step_by(7) {
        let mut changed = file.clone();
        changed[at] ^= 0x55;
        assert_eq!(decode(&changed), Err(Error::Damaged), "{at}");
    }
}

#[test]
fn changed_bytes_never_panic() {
    let mut seed = 0x2545_f491_u32;
    let mut random = || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed as usize
    };
    for file in [
        encoded(&picture(), 40, 30, ExtendedColorType::Rgba8),
        jpeg_file(),
        flat_jpeg(4, Some(2)),
        one_gif(),
    ] {
        for _ in 0..400 {
            let mut changed = file.clone();
            for _ in 0..1 + random() % 4 {
                let at = random() % changed.len();
                changed[at] = random() as u8;
            }
            let _ = decode(&changed);
        }
    }
}

#[test]
fn a_picture_is_turned_upright() {
    // Exif, big-endian: orientation 6, to be turned right.
    let mut tiff = b"MM\0\x2a\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0\x06\0\0".to_vec();
    tiff.extend([0; 4]);
    let png = raw_png((2, 1), 8, 0, &[(b"eXIf", &tiff)], &[0, 10, 20]);
    let pixels = decode(&png).unwrap();
    assert_eq!((pixels.width(), pixels.height()), (1, 2));
    assert_eq!(pixels.bgra(), [10, 10, 10, 255, 20, 20, 20, 255]);
    let mut jpeg = jpeg_file();
    let body = [b"Exif\0\0".as_slice(), &tiff].concat();
    let len = (body.len() as u16 + 2).to_be_bytes();
    let marker = [[0xff, 0xe1].as_slice(), &len, &body].concat();
    jpeg.splice(2..2, marker);
    let pixels = decode(&jpeg).unwrap();
    assert_eq!((pixels.width(), pixels.height()), (30, 40));
}

#[test]
fn a_huge_size_is_refused_before_anything_is_decoded() {
    let huge = raw_png((100_000_000, 100_000_000), 8, 6, &[], &[0]);
    assert_eq!(decode(&huge), Err(Error::OutOfMemory));
    // Possible, but the pixels are not there.
    let short = raw_png((3000, 2000), 8, 6, &[], &[0, 1, 2, 3, 4]);
    assert_eq!(decode(&short), Err(Error::Damaged));
}

#[test]
fn other_formats_are_not_supported() {
    for file in [
        b"RIFF\x24\0\0\0WEBPVP8 ".as_slice(),
        b"",
        b"text",
        b"BM is text",
    ] {
        assert_eq!(decode(file), Err(Error::Unsupported));
    }
}
