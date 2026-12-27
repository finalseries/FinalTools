//! 09: bitmaps from the clipboard and from BMP files.
use ft_shot_core::source::{
    dib::{declares_alpha, from_clipboard, from_file, Alpha},
    Error, Pixels,
};

const RED: [u8; 4] = [0, 0, 255, 255];
const GREEN: [u8; 4] = [0, 255, 0, 255];
const BLUE: [u8; 4] = [255, 0, 0, 255];
const WHITE: [u8; 4] = [255; 4];
const PALETTE: [u32; 4] = [0x00ff_0000, 0x0000_ff00, 0x0000_00ff, 0x00ff_ffff];
const RGB: [u32; 3] = [0x00ff_0000, 0x0000_ff00, 0x0000_00ff];

#[derive(Clone)]
struct Dib {
    size: u32,
    width: i32,
    height: i32,
    depth: u16,
    coding: u32,
    image_size: u32,
    used: u32,
    masks: Vec<u32>,
    palette: Vec<u32>,
    data: Vec<u8>,
}

impl Dib {
    fn new(size: u32, (width, height): (i32, i32), depth: u16, data: &[u8]) -> Self {
        Self {
            size,
            width,
            height,
            depth,
            coding: 0,
            image_size: 0,
            used: 0,
            masks: Vec::new(),
            palette: Vec::new(),
            data: data.to_vec(),
        }
    }

    fn masks(mut self, coding: u32, masks: &[u32]) -> Self {
        self.coding = coding;
        self.masks = masks.to_vec();
        self
    }

    fn palette(mut self) -> Self {
        self.palette = PALETTE.to_vec();
        self.used = 4;
        self
    }

    fn table(&self) -> usize {
        let after = if self.size == 40 {
            self.masks.len() * 4
        } else {
            0
        };
        self.size as usize + after
    }

    fn bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        let words = [
            self.size,
            self.width as u32,
            self.height as u32,
            1 | u32::from(self.depth) << 16,
            self.coding,
            self.image_size,
            0,
            0,
            self.used,
            0,
        ];
        for word in words.iter().chain(&self.masks) {
            out.extend(word.to_le_bytes());
        }
        out.resize(self.table(), 0);
        for colour in &self.palette {
            out.extend(colour.to_le_bytes());
        }
        out.extend(&self.data);
        out
    }

    fn file(&self) -> Vec<u8> {
        let dib = self.bytes();
        let rows = 14 + dib.len() - self.data.len();
        let mut out = b"BM".to_vec();
        out.extend((14 + dib.len() as u32).to_le_bytes());
        out.extend([0; 4]);
        out.extend((rows as u32).to_le_bytes());
        out.extend(dib);
        out
    }

    /// The same picture both ways.
    fn read(&self) -> Pixels {
        let pasted = from_clipboard(&self.bytes(), Alpha::AsDeclared).unwrap();
        let opened = from_file(&self.file()).unwrap();
        assert!(pasted == opened);
        pasted
    }

    fn error(&self) -> Error {
        let error = from_clipboard(&self.bytes(), Alpha::AsDeclared).unwrap_err();
        assert_eq!(from_file(&self.file()).unwrap_err(), error);
        error
    }
}

fn shows(pixels: &Pixels, size: (u32, u32), expected: &[[u8; 4]]) {
    assert_eq!((pixels.width(), pixels.height()), size);
    assert_eq!(pixels.bgra(), expected.as_flattened());
}

fn words(values: &[u32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

fn halves(values: &[u16]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

#[test]
fn rows_are_stored_from_the_bottom_unless_the_height_is_negative() {
    let data = words(&[0x00ff_0000, 0x0000_ff00, 0x0000_00ff, 0x00ff_ffff]);
    let up = Dib::new(40, (2, 2), 32, &data).read();
    shows(&up, (2, 2), &[BLUE, WHITE, RED, GREEN]);
    let down = Dib::new(40, (2, -2), 32, &data).read();
    shows(&down, (2, 2), &[RED, GREEN, BLUE, WHITE]);
}

#[test]
fn every_depth_and_header_gives_the_same_colours() {
    let expected = [RED, GREEN, BLUE, WHITE];
    let bytes = [0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255];
    for size in [40, 52, 56, 64, 108, 124] {
        let dib = |depth, data: &[u8]| Dib::new(size, (4, 1), depth, data);
        for dib in [
            dib(1, &[0b0110_0000, 0, 0, 0]).palette(),
            dib(4, &[0x01, 0x23, 0, 0]).palette(),
            dib(8, &[0, 1, 2, 3]).palette(),
            dib(24, &bytes),
            dib(32, &words(&PALETTE)),
        ] {
            let pixels = dib.read();
            if dib.depth == 1 {
                shows(&pixels, (4, 1), &[RED, GREEN, GREEN, RED]);
            } else {
                shows(&pixels, (4, 1), &expected);
            }
            assert!(!pixels.reduced());
        }
        if size != 64 {
            let data = halves(&[0x7c00, 0x03e0, 0x001f, 0x7fff]);
            shows(&dib(16, &data).read(), (4, 1), &expected);
            let data = halves(&[0xf800, 0x07e0, 0x001f, 0xffff]);
            let five_six_five = dib(16, &data).masks(3, &[0xf800, 0x07e0, 0x001f]);
            shows(&five_six_five.read(), (4, 1), &expected);
            let swapped = words(&[0x0000_00ff, 0x0000_ff00, 0x00ff_0000, 0x00ff_ffff]);
            let swapped = dib(32, &swapped).masks(3, &[0xff, 0xff00, 0x00ff_0000]);
            shows(&swapped.read(), (4, 1), &expected);
        }
    }
}

#[test]
fn the_oldest_header_has_short_fields_and_three_byte_colours() {
    let header = |depth: u16| {
        let mut out = 12u32.to_le_bytes().to_vec();
        out.extend(halves(&[4, 1, 1, depth]));
        out
    };
    let mut full = header(24);
    full.extend([0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255]);
    let mut indexed = header(4);
    indexed.extend([0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255]);
    indexed.extend([0; 12 * 3]);
    indexed.extend([0x01, 0x23, 0, 0]);
    for dib in [full, indexed] {
        let pixels = from_clipboard(&dib, Alpha::AsDeclared).unwrap();
        shows(&pixels, (4, 1), &[RED, GREEN, BLUE, WHITE]);
    }
}

#[test]
fn only_a_declared_mask_makes_the_fourth_byte_transparency() {
    let data = words(&[0x80ff_0000, 0x0000_ff00]);
    let clear = [[0, 0, 255, 0x80], [0, 255, 0, 0]];
    let argb = [RGB[0], RGB[1], RGB[2], 0xff00_0000];
    let dib = |size| Dib::new(size, (2, 1), 32, &data);
    for (dib, declared) in [
        (dib(40), false),
        (dib(40).masks(3, &RGB), false),
        (dib(40).masks(6, &argb), true),
        (dib(52).masks(3, &RGB), false),
        (dib(56).masks(3, &argb), true),
        (dib(108).masks(3, &argb), true),
        (dib(108).masks(0, &argb), true),
        (dib(124).masks(3, &argb), true),
        (dib(124).masks(3, &RGB), false),
        (dib(124), false),
    ] {
        assert_eq!(declares_alpha(&dib.bytes()), declared);
        let expected = if declared { clear } else { [RED, GREEN] };
        shows(&dib.read(), (2, 1), &expected);
        // CF_DIB is opaque whatever its header says.
        let ignored = from_clipboard(&dib.bytes(), Alpha::Ignored).unwrap();
        shows(&ignored, (2, 1), &[RED, GREEN]);
    }
    let data = halves(&[0xfc00, 0x03e0]);
    let packed = Dib::new(124, (2, 1), 16, &data).masks(3, &[0x7c00, 0x03e0, 0x1f, 0x8000]);
    shows(&packed.read(), (2, 1), &[RED, [0, 255, 0, 0]]);
}

#[test]
fn a_clipboard_picture_that_would_be_invisible_is_opaque_but_a_file_is_not() {
    let argb = [RGB[0], RGB[1], RGB[2], 0xff00_0000];
    let dib = Dib::new(124, (2, 1), 32, &words(&[0x00ff_0000, 0x0000_ff00])).masks(3, &argb);
    let pasted = from_clipboard(&dib.bytes(), Alpha::AsDeclared).unwrap();
    shows(&pasted, (2, 1), &[RED, GREEN]);
    let opened = from_file(&dib.file()).unwrap();
    shows(&opened, (2, 1), &[[0, 0, 255, 0], [0, 255, 0, 0]]);
}

#[test]
fn channels_above_eight_bits_are_rounded_and_reported() {
    let data = words(&[1023 << 20 | 2 << 10 | 3, 512 << 20]);
    let dib = Dib::new(124, (2, 1), 32, &data).masks(3, &[0x3ff0_0000, 0x000f_fc00, 0x3ff]);
    let pixels = dib.read();
    shows(&pixels, (2, 1), &[[1, 0, 255, 255], [0, 0, 128, 255]]);
    assert!(pixels.reduced());
}

#[test]
fn an_embedded_profile_changes_nothing() {
    let argb = [RGB[0], RGB[1], RGB[2], 0xff00_0000];
    let mut dib = Dib::new(124, (2, 1), 32, &words(&[0x80ff_0000, 0xff00_ff00])).masks(3, &argb);
    let plain = dib.read();
    // PROFILE_EMBEDDED, its place after the rows, and its length.
    dib.masks.push(0x4d42_4544);
    dib.masks.extend([0; 13]);
    dib.masks.extend([132, 64, 0]);
    dib.data.extend([0x5a; 64]);
    assert_eq!(dib.bytes().len(), 196);
    assert!(dib.read() == plain);

    // Pixels that look like repeated masks, with a profile long enough to
    // pass for the rest of the rows.
    let mut lookalike = Dib::new(124, (3, 1), 32, &words(&RGB)).masks(3, &RGB);
    lookalike.masks.extend([0, 0x4d42_4544]);
    lookalike.masks.extend([0; 13]);
    lookalike.masks.extend([136, 64, 0]);
    lookalike.data.extend([0x5a; 64]);
    assert_eq!(lookalike.bytes().len(), 200);
    shows(&lookalike.read(), (3, 1), &[RED, GREEN, BLUE]);
}

#[test]
fn masks_repeated_after_a_long_header_are_not_pixels() {
    let mut dib = Dib::new(124, (2, 1), 32, &words(&[0x00ff_0000, 0x0000_ff00])).masks(3, &RGB);
    let plain = dib.read();
    dib.data = [words(&RGB), dib.data].concat();
    let pixels = from_clipboard(&dib.bytes(), Alpha::AsDeclared).unwrap();
    assert!(pixels == plain);
    // The same bytes are pixels if nothing would be left for them otherwise.
    dib.width = 3;
    dib.data.truncate(12);
    let pixels = from_clipboard(&dib.bytes(), Alpha::AsDeclared).unwrap();
    shows(&pixels, (3, 1), &[RED, GREEN, BLUE]);
}

/// The examples of the documentation, whose colours are their own index.
#[test]
fn runs_follow_the_documented_examples() {
    let grey = |values: &[u8]| values.iter().map(|&v| [v, v, v, 255]).collect::<Vec<_>>();
    let runs = |depth: u16, coding, size, data: &[u8]| {
        let mut dib = Dib::new(40, size, depth, data);
        dib.coding = coding;
        dib.palette = (0..1 << depth).map(|v| v * 0x0001_0101).collect();
        dib
    };
    let long = [
        3, 4, 5, 6, 0, 3, 0x45, 0x56, 0x67, 0, 2, 0x78, 0, 2, 5, 1, 2, 0x78, 0, 0, 9, 0x1e, 0, 1,
    ];
    let mut expected = vec![0; 20 * 3];
    expected[..9].fill(0x1e);
    expected[20 + 18..40].fill(0x78);
    expected[40..53].copy_from_slice(&[4, 4, 4, 6, 6, 6, 6, 6, 0x45, 0x56, 0x67, 0x78, 0x78]);
    let eight = runs(8, 1, (20, 3), &long);
    shows(&eight.read(), (20, 3), &grey(&expected));

    let short = [
        3, 4, 5, 6, 0, 6, 0x45, 0x56, 0x67, 0, 4, 0x78, 0, 2, 5, 1, 4, 0x78, 0, 0, 9, 0x1e, 0, 1,
    ];
    let mut expected = vec![0; 27 * 3];
    expected[..9].copy_from_slice(&[1, 14, 1, 14, 1, 14, 1, 14, 1]);
    expected[27 + 23..54].copy_from_slice(&[7, 8, 7, 8]);
    expected[54..72].copy_from_slice(&[0, 4, 0, 0, 6, 0, 6, 0, 4, 5, 5, 6, 6, 7, 7, 8, 7, 8]);
    let four = runs(4, 2, (27, 3), &short);
    shows(&four.read(), (27, 3), &grey(&expected));

    for (dib, data) in [(&eight, &long), (&four, &short)] {
        for end in 0..data.len() {
            let mut cut = dib.clone();
            cut.data.truncate(end);
            assert_eq!(cut.error(), Error::Damaged, "{end}");
        }
        // One column or row too few.
        for (width, height) in [(dib.width - 1, 3), (dib.width, 2), (dib.width, -3)] {
            let mut small = dib.clone();
            (small.width, small.height) = (width, height);
            assert_eq!(small.error(), Error::Damaged);
        }
    }
}

#[test]
fn runs_stay_within_the_picture_and_their_stated_length() {
    let runs = |size, data: &[u8]| {
        let mut dib = Dib::new(40, size, 8, data).palette();
        dib.coding = 1;
        dib
    };
    // The end marker is outside the length the header gives.
    let mut stated = runs((1, 1), &[1, 1, 0, 1]);
    stated.image_size = 4;
    shows(&stated.read(), (1, 1), &[GREEN]);
    stated.image_size = 2;
    assert_eq!(stated.error(), Error::Damaged);

    // Up from the end of a full line, and an ended last line.
    let up = runs((2, 2), &[2, 1, 0, 2, 0, 1, 0, 0, 0, 1]);
    shows(&up.read(), (2, 2), &[RED, RED, GREEN, GREEN]);
    for outside in [
        &[0, 2, 2, 0, 0, 1][..],
        &[0, 2, 0, 2, 0, 1],
        &[0, 2, 255, 255, 0, 1],
        &[2, 1, 0, 2, 1, 0, 0, 1],
        &[0, 0, 0, 0, 0, 0, 0, 1],
    ] {
        assert_eq!(runs((2, 2), outside).error(), Error::Damaged);
    }
}

#[test]
fn a_bitmap_cut_anywhere_fails_and_extra_bytes_do_not_matter() {
    let argb = [RGB[0], RGB[1], RGB[2], 0xff00_0000];
    for dib in [
        Dib::new(40, (3, 2), 1, &[0; 8]).palette(),
        Dib::new(40, (3, 2), 8, &[1; 8]).palette(),
        Dib::new(40, (3, 2), 16, &[1; 16]).masks(3, &[0xf800, 0x07e0, 0x1f]),
        Dib::new(40, (3, 2), 24, &[1; 24]),
        Dib::new(124, (3, -2), 32, &[1; 24]).masks(3, &argb),
    ] {
        let expected = dib.read();
        let (pasted, opened) = (dib.bytes(), dib.file());
        for end in 0..pasted.len() {
            assert!(from_clipboard(&pasted[..end], Alpha::AsDeclared).is_err());
        }
        for end in 0..opened.len() {
            assert!(from_file(&opened[..end]).is_err());
        }
        let mut longer = dib.clone();
        longer.data.extend([7; 40]);
        assert!(longer.read() == expected);
    }
}

#[test]
fn inconsistent_headers_are_damaged_and_unknown_ones_unsupported() {
    let good = Dib::new(40, (1, 1), 32, &[0; 4]);
    let with = |change: fn(&mut Dib)| {
        let mut dib = good.clone();
        change(&mut dib);
        dib.error()
    };
    for change in [
        (|d| d.width = 0) as fn(&mut Dib),
        |d| d.width = -1,
        |d| d.width = i32::MIN,
        |d| d.width = i32::MAX,
        |d| d.height = 0,
        |d| d.height = i32::MIN,
        |d| d.height = i32::MAX,
        // A mask with a gap, two that overlap, none, and one too wide.
        |d| *d = d.clone().masks(3, &[0x00f0_f000, 0xff, 0]),
        |d| *d = d.clone().masks(3, &[0xff00, 0xff00, 0xff]),
        |d| *d = d.clone().masks(3, &[0, 0, 0]),
        |d| {
            d.depth = 16;
            *d = d.clone().masks(3, &[0x1_f000, 0x0f00, 0xff]);
        },
        // An index past the colour table.
        |d| {
            *d = d.clone().palette();
            d.depth = 8;
            d.data = vec![4, 0, 0, 0];
        },
    ] {
        assert_eq!(with(change), Error::Damaged);
    }
    for change in [
        (|d| d.size = 41) as fn(&mut Dib),
        |d| d.size = u32::MAX,
        |d| d.depth = 0,
        |d| d.depth = 2,
        |d| d.depth = 64,
        |d| d.coding = 1,
        |d| d.coding = 4,
        |d| d.coding = 5,
        |d| d.coding = u32::MAX,
    ] {
        let mut dib = good.clone();
        change(&mut dib);
        let mut bytes = good.bytes();
        bytes[..4].copy_from_slice(&dib.size.to_le_bytes());
        bytes[14..16].copy_from_slice(&dib.depth.to_le_bytes());
        bytes[16..20].copy_from_slice(&dib.coding.to_le_bytes());
        let error = from_clipboard(&bytes, Alpha::Ignored).unwrap_err();
        assert_eq!(error, Error::Unsupported);
        assert!(!declares_alpha(&bytes));
    }
    // Only the clipboard has to find the rows behind the colour table.
    let mut table = good.clone();
    table.used = u32::MAX;
    let pasted = from_clipboard(&table.bytes(), Alpha::Ignored);
    assert_eq!(pasted.unwrap_err(), Error::Damaged);
    assert!(from_file(&table.file()).is_ok());
    let mut planes = good.bytes();
    planes[12] = 2;
    let error = from_clipboard(&planes, Alpha::Ignored).unwrap_err();
    assert_eq!(error, Error::Damaged);
}

#[test]
fn a_file_says_where_its_rows_are() {
    let dib = Dib::new(40, (2, 1), 8, &[3, 1, 0, 0]).palette();
    let mut file = dib.file();
    let rows = file.len() - 4;
    // A gap before the rows, and a table shorter than the header claims.
    file.splice(rows..rows, [9; 6]);
    file[10] += 6;
    file[14 + 32] = 200;
    shows(&from_file(&file).unwrap(), (2, 1), &[WHITE, GREEN]);
    for wrong in [0, 13, 14, 53, 100, u32::MAX] {
        file[10..14].copy_from_slice(&wrong.to_le_bytes());
        assert_eq!(from_file(&file).unwrap_err(), Error::Damaged, "{wrong}");
    }
}
