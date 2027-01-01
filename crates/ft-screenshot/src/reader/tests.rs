use super::{
    file::{is_here, open, Files},
    shrink::{fit, Shrink},
    *,
};
use crate::ocr::Runtime;
use ft_clip_core::{
    content::{Alpha, ImageBody},
    model::ItemId,
    store::blob::{pixel_file, BlobKind},
};
use ft_shots_core::wire::{frame, receive_picture, receive_pixels, PICTURE_MOST};
use image::{codecs, ExtendedColorType, ImageEncoder};
use std::{
    fs,
    io::PipeReader,
    os::windows::ffi::OsStrExt,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU32, AtomicUsize, Ordering},
};
use windows::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_ARCHIVE, FILE_ATTRIBUTE_OFFLINE, FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS,
    FILE_ATTRIBUTE_RECALL_ON_OPEN,
};

/// Reads the name of the file in place of the picture.
#[derive(Default)]
struct Fake {
    /// Whether other programs went first, for each request.
    ways: Mutex<Vec<bool>>,
    hanging: AtomicUsize,
}

impl Eyes for Fake {
    fn languages(&self) -> Option<Vec<Language>> {
        Some(vec![Language {
            tag: "zh-Hans-CN".into(),
            name: "中文".into(),
        }])
    }

    fn read(&self, source: &Source, language: &str, stops: &Stops) -> Option<String> {
        let (Source::File { path } | Source::Pixels { path }) = source;
        let name = String::from_utf16_lossy(path);
        match name.as_str() {
            "damaged" => None,
            "panic" => panic!("{name}"),
            // Ends as soon as it is told to, but with a text.
            "slow" => {
                let stop = stops.one();
                stop.wait();
                Some(name)
            }
            "hanging" => {
                self.hanging.fetch_add(1, Ordering::Relaxed);
                loop {
                    thread::park();
                }
            }
            "long" => Some("字".repeat(2 << 20)),
            _ => Some(format!("{name} in {language}")),
        }
    }

    fn thumb(&self, _: &Source, width: u32, height: u32) -> Option<Image> {
        Some(Image {
            width,
            height,
            bgra: vec![7; (width * height * 4) as usize],
        })
    }

    fn picture(&self, source: &Source) -> Option<Image> {
        self.thumb(source, 2000, 1)
    }

    fn give_way(&self, on: bool) {
        self.ways.lock().unwrap().push(on);
    }
}

struct Host {
    eyes: Arc<Fake>,
    input: Option<io::PipeWriter>,
    output: PipeReader,
    reader: thread::JoinHandle<Option<()>>,
}

impl Host {
    fn new(limit: Duration) -> Self {
        let (from, input) = io::pipe().unwrap();
        let (output, mut to) = io::pipe().unwrap();
        let eyes = Arc::new(Fake::default());
        let own = eyes.clone();
        let reader = thread::spawn(move || serve(from, &mut to, own, limit));
        Self {
            eyes,
            input: Some(input),
            output,
            reader,
        }
    }

    fn started(limit: Duration) -> Self {
        let mut host = Self::new(limit);
        host.ask(ToReader::Start { version: VERSION });
        assert!(host.next() == Some(FromReader::Ready { version: VERSION }));
        host
    }

    fn ask(&mut self, message: ToReader) {
        send(self.input.as_mut().unwrap(), &message).unwrap();
    }

    fn read(&mut self, id: u64, name: &str) {
        self.ask(ToReader::Read {
            id,
            source: Source::File {
                path: name.encode_utf16().collect(),
            },
            language: "de".into(),
        });
    }

    /// None once the reader has gone.
    fn next(&mut self) -> Option<FromReader> {
        receive(&mut self.output).ok()
    }

    fn ends(mut self) {
        assert!(self.next().is_none());
        self.reader.join().unwrap();
    }
}

fn text(id: u64, text: &str) -> Option<FromReader> {
    let text = text.into();
    Some(FromReader::Text { id, text })
}

const LONG: Duration = Duration::from_secs(60);
const SHORT: Duration = Duration::from_millis(600);

#[test]
fn requests_are_answered_in_order_and_a_failure_is_one_of_them() {
    let mut host = Host::started(LONG);
    host.read(1, "a");
    host.read(2, "damaged");
    host.read(3, "panic");
    host.read(4, "long");
    host.ask(ToReader::Thumb {
        id: 5,
        source: Source::Pixels { path: vec![] },
        width: 3,
        height: 2,
    });
    host.ask(ToReader::Picture {
        id: 7,
        source: Source::Pixels { path: vec![] },
    });
    host.ask(ToReader::Languages {});
    host.read(6, "b");
    assert!(host.next() == text(1, "a in de"));
    for id in [2, 3, 4] {
        assert!(host.next() == Some(FromReader::Failed { id }), "{id}");
    }
    let thumb = FromReader::Thumb {
        id: 5,
        width: 3,
        height: 2,
    };
    assert!(host.next() == Some(thumb));
    assert_eq!(receive_pixels(&mut host.output, 3, 2).unwrap(), [7; 24]);
    let whole = FromReader::Picture {
        id: 7,
        width: 2000,
        height: 1,
    };
    assert!(host.next() == Some(whole));
    let pixels = receive_picture(&mut host.output, 2000, 1).unwrap();
    assert!(pixels == vec![7; 8000]);
    let Some(FromReader::Languages { list }) = host.next() else {
        panic!("languages")
    };
    assert_eq!(list, host.eyes.languages().unwrap());
    assert!(host.next() == text(6, "b in de"));
    let ways = host.eyes.ways.lock().unwrap().clone();
    assert_eq!(ways, [true, true, true, true, false, false, false, true]);
    host.input = None;
    host.ends();
}

#[test]
fn a_picture_over_the_limit_fails_and_the_next_one_is_read() {
    let mut host = Host::started(SHORT);
    let start = Instant::now();
    host.read(1, "slow");
    host.read(2, "a");
    assert!(host.next() == Some(FromReader::Failed { id: 1 }));
    assert!(start.elapsed() >= SHORT);
    assert!(host.next() == text(2, "a in de"));
    // One that does not even stop.
    host.read(3, "hanging");
    host.read(4, "b");
    assert!(host.next() == Some(FromReader::Failed { id: 3 }));
    assert!(host.next() == text(4, "b in de"));
    // Before the first one failed, it had gone first for a while.
    let ways = host.eyes.ways.lock().unwrap().clone();
    assert_eq!(ways[..3], [true, false, true]);
    // The second one of them is too much.
    host.read(5, "hanging");
    host.read(6, "c");
    assert!(host.next() == Some(FromReader::Failed { id: 5 }));
    host.ends();
}

/// REQ-1529. More requests and a late text are there already when the time is over.
#[test]
fn a_text_that_comes_after_the_limit_does_not_count_whatever_else_waits() {
    let eyes = Arc::new(Fake::default());
    let (tx, events) = mpsc::channel();
    let ask = |name: &str| ToReader::Read {
        id: 1,
        source: Source::File {
            path: name.encode_utf16().collect(),
        },
        language: "de".into(),
    };
    let late = Some(Answer::Text("late".into()));
    for event in [
        Event::Asked(ask("a")),
        Event::Asked(ask("b")),
        Event::Done(1, late),
    ] {
        assert!(tx.send(event).is_ok());
    }
    let mut desk = Desk {
        eyes: eyes.clone(),
        limit: Duration::ZERO,
        tx,
        events,
        waiting: VecDeque::new(),
        last: 0,
        stuck: 0,
    };
    assert!(matches!(desk.answer(ask("slow")), Some(None)));
    assert_eq!((desk.waiting.len(), desk.stuck), (2, 0));
    assert_eq!(*eyes.ways.lock().unwrap(), [true, false]);
}

#[test]
fn the_reader_goes_when_its_input_ends_even_in_the_middle_of_a_picture() {
    let mut host = Host::started(LONG);
    host.read(1, "hanging");
    while host.eyes.hanging.load(Ordering::Relaxed) == 0 {
        thread::yield_now();
    }
    host.input = None;
    let start = Instant::now();
    host.ends();
    assert!(start.elapsed() < LONG / 2);
}

#[test]
fn the_reader_goes_when_a_message_is_broken_or_out_of_place() {
    let broken = |bytes: &[u8]| {
        let mut host = Host::started(LONG);
        host.input.as_mut().unwrap().write_all(bytes).unwrap();
        host.ends();
    };
    broken(&[0xff; 8]);
    broken(b"\x02\0\0\0{}");
    broken(b"\x02\0\0\0ab");
    broken(&frame(&ToReader::Start { version: VERSION }).unwrap());

    let mut early = Host::new(LONG);
    early.ask(ToReader::Languages {});
    early.ends();
    // It says which version it has, and leaves the rest to the host.
    let mut other = Host::new(LONG);
    other.ask(ToReader::Start { version: 99 });
    assert!(other.next() == Some(FromReader::Ready { version: VERSION }));
    other.ends();
}

/// Counts what is opened.
struct Cloud {
    before: Option<u32>,
    after: u32,
    opened: AtomicUsize,
}

impl Files for Cloud {
    type File = ();
    fn attributes(&self, _: &Path) -> Option<u32> {
        self.before
    }
    fn open(&self, _: &Path) -> Option<()> {
        self.opened.fetch_add(1, Ordering::Relaxed);
        Some(())
    }
    fn attributes_of(&self, _: &()) -> Option<u32> {
        Some(self.after)
    }
}

/// REQ-1524.
#[test]
fn a_file_that_is_only_in_the_cloud_is_never_opened() {
    let usual = FILE_ATTRIBUTE_ARCHIVE.0;
    let try_open = |before, after| {
        let cloud = Cloud {
            before,
            after,
            opened: AtomicUsize::new(0),
        };
        let path = Path::new("a.png");
        let given = open(&cloud, path).is_some();
        assert_eq!(cloud.opened.into_inner() == 1, before == Some(usual));
        given
    };
    assert!(try_open(Some(usual), usual));
    assert!(!try_open(None, usual));
    for away in [
        FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS,
        FILE_ATTRIBUTE_RECALL_ON_OPEN,
        FILE_ATTRIBUTE_OFFLINE,
    ] {
        assert!(!try_open(Some(usual | away.0), usual));
        // Sent away between the two questions.
        assert!(!try_open(Some(usual), usual | away.0));
    }
}

struct Folder(PathBuf);

impl Folder {
    fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let next = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!("ft-shot-reader-{}-{next}", std::process::id());
        let path = std::env::temp_dir().join(name);
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn file(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.0.join(name);
        fs::write(&path, bytes).unwrap();
        path
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn units(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().collect()
}

fn file(path: &Path) -> Source {
    Source::File { path: units(path) }
}

/// Offline, but on this drive: as a file in the cloud, whoever asks.
#[test]
fn a_real_file_that_is_away_gives_nothing() {
    use windows::{core::HSTRING, Win32::Storage::FileSystem::SetFileAttributesW};
    let folder = Folder::new();
    for name in ["a.png", "a.mp4"] {
        let path = folder.file(name, &png(4, 4, &[1; 64]));
        assert!(is_here(&file::Drive, &path));
        unsafe { SetFileAttributesW(&HSTRING::from(path.as_os_str()), FILE_ATTRIBUTE_OFFLINE) }
            .unwrap();
        assert!(system::Windows.thumb(&file(&path), 9, 9).is_none());
        assert!(system::Windows.picture(&file(&path)).is_none());
        let stops = Stops::default();
        assert!(system::Windows
            .read(&file(&path), "en-US", &stops)
            .is_none());
    }
}

#[test]
fn others_may_write_move_and_delete_what_is_open() {
    let folder = Folder::new();
    let path = folder.file("a.png", b"a");
    let _open = open(&file::Drive, &path).unwrap();
    fs::OpenOptions::new().append(true).open(&path).unwrap();
    let moved = folder.0.join("b.png");
    fs::rename(&path, &moved).unwrap();
    fs::remove_file(&moved).unwrap();
    assert!(open(&file::Drive, &folder.0).is_none());
    assert!(open(&file::Drive, Path::new("NUL")).is_none());
}

#[test]
fn a_path_longer_than_usual_is_found() {
    let folder = Folder::new();
    let deep = (0..4).fold(folder.0.clone(), |path, _| path.join("d".repeat(80)));
    fs::create_dir_all(&deep).unwrap();
    let path = deep.join("a.png");
    fs::write(&path, png(1, 1, &[9, 9, 9, 255])).unwrap();
    let thumb = system::Windows.thumb(&file(&path), 5, 5).unwrap();
    assert_eq!(thumb.bgra, [9, 9, 9, 255]);
}

#[test]
fn a_thumbnail_fits_keeps_its_shape_and_is_never_larger() {
    for (picture, within, expected) in [
        ((1920, 1080), (96, 96), Some((96, 54))),
        ((1080, 1920), (96, 96), Some((54, 96))),
        ((1000, 30_000), (96, 64), Some((2, 64))),
        ((30_000, 10), (96, 64), Some((96, 1))),
        ((40, 30), (96, 64), Some((40, 30))),
        ((96, 64), (96, 64), Some((96, 64))),
        ((97, 64), (96, 64), Some((96, 63))),
        ((3, 2), (0, 5), None),
        ((0, 2), (5, 5), None),
    ] {
        assert_eq!(fit(picture, within), expected, "{picture:?}");
    }
}

#[test]
fn a_smaller_picture_has_the_average_of_each_area() {
    let shrink = |from: (u32, u32), to, bgra: &[u8]| {
        let mut shrink = Shrink::new(from, to);
        // However many rows come at a time.
        bgra.chunks(from.0 as usize * 4)
            .for_each(|r| shrink.rows(r));
        shrink.finish()
    };
    let grey = |light: &[u8]| -> Vec<u8> { light.iter().flat_map(|&l| [l, l, l, 255]).collect() };
    let four = grey(&[0, 100, 200, 100]);
    assert_eq!(shrink((2, 2), (1, 1), &four), Some(grey(&[100])));
    assert_eq!(shrink((2, 2), (2, 2), &four), Some(four.clone()));
    // Three to two: the middle one belongs to both, by halves.
    let three = grey(&[0, 90, 240]);
    assert_eq!(shrink((3, 1), (2, 1), &three), Some(grey(&[30, 190])));
    assert_eq!(shrink((1, 3), (1, 2), &three), Some(grey(&[30, 190])));
    // What cannot be seen has no colour.
    let half = [[10, 20, 30, 255], [250, 250, 250, 0]].concat();
    assert_eq!(shrink((2, 1), (1, 1), &half), Some(vec![10, 20, 30, 128]));
    assert_eq!(shrink((2, 2), (1, 1), &four[..8]), None);
    for (from, to) in [
        ((97, 61), (31, 19)),
        ((50, 7), (49, 6)),
        ((1000, 3), (7, 1)),
    ] {
        let all = grey(&vec![77; (from.0 * from.1) as usize]);
        let expected = grey(&vec![77; (to.0 * to.1) as usize]);
        assert_eq!(shrink(from, to, &all), Some(expected));
    }
}

fn png(width: u32, height: u32, bgra: &[u8]) -> Vec<u8> {
    let mut rgba = bgra.to_vec();
    rgba.as_chunks_mut::<4>()
        .0
        .iter_mut()
        .for_each(|p| p.swap(0, 2));
    let mut file = Vec::new();
    codecs::png::PngEncoder::new(&mut file)
        .write_image(&rgba, width, height, ExtendedColorType::Rgba8)
        .unwrap();
    file
}

/// Left half blue, right half red.
fn halves(width: u32, height: u32) -> Vec<u8> {
    let pixel = |i| match i % width < width / 2 {
        true => [250, 10, 20, 255],
        false => [20, 10, 250, 255],
    };
    (0..width * height).flat_map(pixel).collect()
}

fn bmp(width: u32, height: u32, bgra: &[u8]) -> Vec<u8> {
    let mut file = b"BM".to_vec();
    for field in [54 + bgra.len() as u32, 0, 54, 40, width] {
        file.extend(field.to_le_bytes());
    }
    file.extend((height as i32).wrapping_neg().to_le_bytes());
    file.extend([1, 0, 32, 0]);
    file.extend([0; 24]);
    file.extend(bgra);
    file
}

/// Close to these two colours, whatever the format did to them.
fn is_halves(thumb: &Image) {
    let row = thumb.width as usize * 4;
    let near = |at: usize, colour: [u8; 4]| {
        let found = &thumb.bgra[at..at + 4];
        let far = found.iter().zip(colour).any(|(a, b)| a.abs_diff(b) > 12);
        assert!(!far, "{found:?} at {at}");
    };
    for y in 0..thumb.height as usize {
        near(y * row, [250, 10, 20, 255]);
        near(y * row + row - 4, [20, 10, 250, 255]);
    }
}

#[test]
fn every_kind_of_picture_has_a_thumbnail() {
    let (width, height) = (64, 32);
    let bgra = halves(width, height);
    let mut rgba = bgra.clone();
    rgba.as_chunks_mut::<4>()
        .0
        .iter_mut()
        .for_each(|p| p.swap(0, 2));
    let rgb: Vec<u8> = (rgba.as_chunks::<4>().0.iter())
        .flat_map(|p| [p[0], p[1], p[2]])
        .collect();
    let (mut jpeg, mut gif, mut webp, mut webp3) = (vec![], vec![], vec![], vec![]);
    codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 95)
        .write_image(&rgb, width, height, ExtendedColorType::Rgb8)
        .unwrap();
    codecs::gif::GifEncoder::new(&mut gif)
        .encode(&rgba, width, height, ExtendedColorType::Rgba8)
        .unwrap();
    codecs::webp::WebPEncoder::new_lossless(&mut webp)
        .encode(&rgba, width, height, ExtendedColorType::Rgba8)
        .unwrap();
    codecs::webp::WebPEncoder::new_lossless(&mut webp3)
        .encode(&rgb, width, height, ExtendedColorType::Rgb8)
        .unwrap();
    let folder = Folder::new();
    let png = png(width, height, &bgra);
    for (name, bytes) in [
        ("a.png", &png),
        ("a.jpg", &jpeg),
        ("a.gif", &gif),
        ("a.webp", &webp),
        ("b.webp", &webp3),
        ("a.bmp", &bmp(width, height, &bgra)),
        // Contents alone decide.
        ("wrong.gif", &png),
    ] {
        let path = folder.file(name, bytes);
        let thumb = system::Windows.thumb(&file(&path), 16, 16);
        let thumb = thumb.unwrap_or_else(|| panic!("{name}"));
        assert_eq!((thumb.width, thumb.height), (16, 8), "{name}");
        is_halves(&thumb);
        let cut = folder.file(name, &bytes[..bytes.len() - 20]);
        let thumb = system::Windows.thumb(&file(&cut), 16, 16);
        assert!(thumb.is_none(), "{name} cut off");
    }
    for bytes in [
        &b""[..],
        b"RIFF",
        b"RIFF\0\0\0\0WEBP",
        b"just text, but long enough",
    ] {
        let path = folder.file("other.png", bytes);
        assert!(system::Windows.thumb(&file(&path), 16, 16).is_none());
    }
}

#[test]
fn the_pixel_file_of_the_clipboard_history_is_checked() {
    let folder = Folder::new();
    let image = ImageBody::new(64, 32, halves(64, 32), Alpha::Declared).unwrap();
    let bytes = pixel_file(BlobKind::Pixels, ItemId(5), &image);
    let pixels = |path: &Path| Source::Pixels { path: units(path) };
    let path = folder.file("5.px", &bytes);
    let thumb = system::Windows.thumb(&pixels(&path), 16, 16).unwrap();
    assert_eq!((thumb.width, thumb.height), (16, 8));
    is_halves(&thumb);
    assert!(system::Windows.thumb(&file(&path), 16, 16).is_none());
    let mut changed = bytes.clone();
    *changed.last_mut().unwrap() ^= 1;
    for wrong in [
        &changed[..],
        &bytes[..bytes.len() - 1],
        &bytes[..9],
        &pixel_file(BlobKind::Thumb, ItemId(5), &image),
        &png(64, 32, &halves(64, 32)),
    ] {
        let path = folder.file("5.px", wrong);
        assert!(system::Windows.thumb(&pixels(&path), 16, 16).is_none());
    }
}

/// REQ-1523.
#[test]
fn a_whole_picture_has_the_pixels_of_its_file() {
    let limit = ft_clip_core::settings::ClipSettings::IMAGE_LIMIT;
    assert_eq!(*limit.end(), PICTURE_MOST);
    let folder = Folder::new();
    let bgra: Vec<u8> = (0..300 * 200 * 4).map(|i| (i * 7 % 251) as u8).collect();
    let same = |source: Source| {
        let image = system::Windows.picture(&source).unwrap();
        assert_eq!((image.width, image.height), (300, 200));
        assert!(image.bgra == bgra);
    };
    same(file(&folder.file("a.png", &png(300, 200, &bgra))));
    let body = ImageBody::new(300, 200, bgra.clone(), Alpha::Declared).unwrap();
    let stored = folder.file("5.px", &pixel_file(BlobKind::Pixels, ItemId(5), &body));
    same(Source::Pixels {
        path: units(&stored),
    });
    let cut = folder.file("b.png", &png(300, 200, &bgra)[..900]);
    assert!(system::Windows.picture(&file(&cut)).is_none());
    // As its contents alone say, it would be a picture.
    let film = folder.file("a.mp4", &png(300, 200, &bgra));
    assert!(system::Windows.picture(&file(&film)).is_none());
}

/// The ways of a picture that is too large to be decoded as a whole, and of a
/// file that is too long to be read into memory.
#[test]
fn strips_from_windows_are_the_same_picture() {
    use picture::{of_file, Limits};
    let _runtime = Runtime::enter().unwrap();
    let folder = Folder::new();
    let (width, height) = (700, 900);
    let bgra: Vec<u8> = (0..width * height)
        .flat_map(|i| [i as u8, (i / 700) as u8, (i * 7) as u8, 255])
        .collect();
    let all = |path: &Path, file| {
        let limits = Limits { whole: 0, file };
        let picture = of_file(open(&file::Drive, path)?, &limits)?;
        assert_eq!(picture.size(), (width, height));
        let mut rows = Vec::new();
        picture.rows(&mut |bgra| {
            rows.extend_from_slice(bgra);
            Some(())
        })?;
        Some(rows)
    };
    for (name, bytes) in [
        ("a.png", png(width, height, &bgra)),
        ("a.bmp", bmp(width, height, &bgra)),
    ] {
        for limit in [1 << 30, 1000] {
            let path = folder.file(name, &bytes);
            assert!(all(&path, limit).as_ref() == Some(&bgra), "{name}, {limit}");
            let cut = folder.file(name, &bytes[..bytes.len() / 2]);
            assert!(all(&cut, limit).is_none(), "{name} cut off, {limit}");
        }
    }
}

/// The same, for a camera that was held upright.
#[test]
fn a_file_too_long_for_memory_is_turned_as_a_shorter_one() {
    use picture::{of_file, Limits};
    let _runtime = Runtime::enter().unwrap();
    let folder = Folder::new();
    let (width, height) = (64, 48);
    let rgb = [90; 64 * 48 * 3];
    // Exif, big-endian: orientation 6.
    let mut tiff = b"MM\0\x2a\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0\x06\0\0".to_vec();
    tiff.extend([0; 4]);
    let png = |tiff: &[u8]| {
        let mut file = Vec::new();
        let mut encoder = codecs::png::PngEncoder::new(&mut file);
        encoder.set_exif_metadata(tiff.to_vec()).unwrap();
        encoder
            .write_image(&rgb, width, height, ExtendedColorType::Rgb8)
            .unwrap();
        file
    };
    let mut jpeg = Vec::new();
    let mut encoder = codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 95);
    encoder.set_exif_metadata(tiff.clone()).unwrap();
    encoder
        .write_image(&rgb, width, height, ExtendedColorType::Rgb8)
        .unwrap();
    let before = png(&tiff);
    // The same chunk behind the pixels, and in both places.
    let at = before.windows(4).position(|w| w == b"eXIf").unwrap() - 4;
    let chunk = before[at..at + 12 + tiff.len()].to_vec();
    let mut twice = before.clone();
    twice.splice(before.len() - 12..before.len() - 12, chunk.clone());
    let mut behind = twice.clone();
    behind.drain(at..at + chunk.len());
    let mut damaged = before.clone();
    damaged[at + 8 + 19] ^= 1;
    for (name, bytes, turn) in [
        ("before", &before, 6),
        ("behind", &behind, 6),
        ("twice", &twice, 1),
        ("damaged", &damaged, 1),
        ("jpeg", &jpeg, 6),
    ] {
        let path = folder.file(name, bytes);
        let long = bytes.len() as u64 - 1;
        for (whole, file) in [(0, 1 << 30), (1 << 20, long)] {
            let limits = Limits { whole, file };
            let picture = of_file(open(&file::Drive, &path).unwrap(), &limits);
            let picture = picture.unwrap_or_else(|| panic!("{name}, {file}"));
            assert_eq!(picture.size(), (width, height), "{name}, {file}");
            assert_eq!(picture.turn.value(), turn, "{name}, {file}");
            assert!(picture.whole().is_some(), "{name}, {file}");
        }
    }
}

/// The engine is told to stop in the middle of a picture, and reads the next.
#[test]
#[ignore = "needs text recognition in Windows"]
fn the_real_engine_can_be_stopped() {
    let folder = Folder::new();
    // Stripes, which keep it busy for more than the limit.
    let (width, height) = (2500, 12_000);
    let stripes = |i: u32| {
        if (i % width / 3 + i / width / 4).is_multiple_of(3) {
            0
        } else {
            255
        }
    };
    let grey = (0..width * height).flat_map(|i| [stripes(i), stripes(i), stripes(i), 255]);
    let busy = folder.file("busy.bmp", &bmp(width, height, &grey.collect::<Vec<_>>()));
    let small = folder.file("small.bmp", &bmp(300, 100, &[255; 300 * 100 * 4]));
    let language = system::Windows.languages().unwrap()[0].tag.clone();
    let (from, mut input) = io::pipe().unwrap();
    let (mut output, mut to) = io::pipe().unwrap();
    let limit = Duration::from_secs(2);
    let reader = thread::spawn(move || serve(from, &mut to, Arc::new(system::Windows), limit));
    send(&mut input, &ToReader::Start { version: VERSION }).unwrap();
    assert!(receive::<FromReader>(&mut output).is_ok());
    for id in 0..6 {
        let path = if id % 2 == 0 { &busy } else { &small };
        let (source, language) = (file(path), language.clone());
        let ask = ToReader::Read {
            id,
            source,
            language,
        };
        let start = Instant::now();
        send(&mut input, &ask).unwrap();
        let failed = receive::<FromReader>(&mut output).unwrap() == FromReader::Failed { id };
        println!("{id}: failed {failed}, {:?}", start.elapsed());
        assert_eq!(failed, id % 2 == 0);
    }
    drop(input);
    reader.join().unwrap();
}

/// REQ-1520. Only where Windows can make a film and has thumbnails of films.
#[test]
#[ignore = "needs the media features of a desktop Windows"]
fn a_film_shows_one_of_its_pictures_and_no_icon() {
    use crate::record::encode::{Film, Writer};
    use ft_shot_core::record::{Rate, SECOND};
    let _runtime = Runtime::enter().unwrap();
    let folder = Folder::new();
    let path = folder.0.join("a.mp4");
    let film = Film {
        width: 320,
        height: 240,
        rate: Rate::Thirty,
        sound: false,
    };
    let writer = Writer::create(&path, film, false).unwrap();
    // A light grey, without any colour.
    let nv12 = [vec![180; 320 * 240], vec![128; 320 * 120]].concat();
    for n in 0..30 {
        writer.write(&nv12, n * SECOND / 30, SECOND / 30).unwrap();
    }
    writer.finish().1.unwrap();
    for (within, size) in [((96, 96), (96, 72)), ((1000, 1000), (320, 240))] {
        let thumb = system::Windows.thumb(&file(&path), within.0, within.1);
        let thumb = thumb.unwrap();
        println!("{within:?}: {} x {}", thumb.width, thumb.height);
        assert_eq!((thumb.width, thumb.height), size);
        let middle = thumb.bgra.len() / 2 + thumb.width as usize * 2;
        let middle = &thumb.bgra[middle / 4 * 4..][..4];
        assert!(
            middle[..3].iter().all(|c| (170..215).contains(c)),
            "{middle:?}"
        );
    }
    for name in ["broken.mp4", "broken.mkv", "broken.webm", "broken.mov"] {
        let path = folder.file(name, b"no film at all");
        assert!(system::Windows.thumb(&file(&path), 96, 96).is_none());
    }
    let stops = Stops::default();
    assert!(system::Windows
        .read(&file(&path), "en-US", &stops)
        .is_none());
}

/// SAFE-1501, 1502, 1505: nothing here could.
#[test]
fn nothing_here_knows_the_clipboard_the_network_or_how_to_write_a_file() {
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/src/reader/");
    for file in fs::read_dir(folder).unwrap() {
        let path = file.unwrap().path();
        if path.ends_with("tests.rs") {
            continue;
        }
        let source = fs::read_to_string(&path).unwrap();
        for name in [
            "Clipboard",
            "std::net",
            "fs::write",
            "println",
            "derive(Debug",
        ] {
            assert!(!source.contains(name), "{name} in {path:?}");
        }
    }
}
